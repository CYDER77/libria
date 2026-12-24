//! What a reply is asked for with: the body of a request to
//! `/v1/chat/completions`.

use libria_domain::{GenerationParams, Message, Role, Temperature, TopP};
use serde::Serialize;

/// The part of a request that makes what the model reads, which the server
/// also takes alone, to lay it out without writing a reply.
#[derive(Debug, Serialize)]
pub(crate) struct Prompt<'conversation> {
    messages: Vec<ChatMessage<'conversation>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    chat_template_kwargs: Option<TemplateOptions>,
    #[serde(flatten)]
    continuation: Option<Continuation>,
}

/// What the chat template is told.
#[derive(Debug, Serialize)]
struct TemplateOptions {
    enable_thinking: bool,
}

#[derive(Debug, Serialize)]
struct ChatMessage<'conversation> {
    role: &'static str,
    content: &'conversation str,
    /// What the model thought before it answered.
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_content: Option<&'conversation str>,
}

/// Has the model go on with the last message instead of writing a new one.
#[derive(Debug, Serialize)]
struct Continuation {
    /// Always false: the server refuses the two together.
    add_generation_prompt: bool,
    continue_final_message: ContinuedPart,
}

/// Where the last message was cut.
#[derive(Debug, Serialize)]
#[serde(untagged)]
enum ContinuedPart {
    /// In its answer. Always true.
    Answer(bool),
    /// In the part of this name.
    Named(&'static str),
}

impl<'conversation> Prompt<'conversation> {
    /// What the model reads to write the reply that follows `messages`, or
    /// to go on with the last one if it is a reply. Earlier replies come
    /// with their reasoning if `with_reasoning`; `thinking` is for a chat
    /// template that reads it, and `None` for the others.
    pub(crate) fn new(
        messages: &'conversation [Message],
        with_reasoning: bool,
        thinking: Option<bool>,
    ) -> Self {
        let continued = messages
            .last()
            .filter(|last| last.role() == Role::Assistant);
        let last = messages.len().saturating_sub(1);
        let messages = messages.iter().enumerate().map(|(index, message)| {
            let goes_on = continued.is_some() && index == last;
            chat_message(message, with_reasoning || goes_on)
        });
        Self {
            messages: messages.collect(),
            chat_template_kwargs: thinking
                .map(|enable_thinking| TemplateOptions { enable_thinking }),
            continuation: continued.map(continuation),
        }
    }
}

fn chat_message(message: &Message, with_reasoning: bool) -> ChatMessage<'_> {
    ChatMessage {
        role: match message.role() {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
        },
        content: message.text(),
        reasoning_content: message.reasoning().filter(|_| with_reasoning),
    }
}

fn continuation(reply: &Message) -> Continuation {
    Continuation {
        add_generation_prompt: false,
        continue_final_message: if reply.text().is_empty() {
            ContinuedPart::Named("reasoning_content")
        } else {
            ContinuedPart::Answer(true)
        },
    }
}

/// What the server adds to a reasoning it ends before the model does, for
/// want of budget or because the user asked. Without it, a model may go on
/// thinking in its answer, end mark included (Qwen3.8-27B in 1 bit: 2
/// replies of 12, none of 8 with it), or answer at random. In English, the
/// language most models reason in; Qwen advises such a sentence.
const END_OF_REASONING: &str = "\n\nConsidering the limited time given by the user, I have to \
    answer directly now, from what I have thought so far.\n";

/// How the server ends the reasoning before the model does.
#[derive(Debug, Serialize)]
struct ReasoningEnd {
    /// Lets it be ended while the reply is written.
    reasoning_control: bool,
    /// The most tokens the model may think for: its reasoning counts in the
    /// length of the reply, which could leave no room for an answer.
    reasoning_budget_tokens: u32,
    reasoning_budget_message: &'static str,
}

/// The request, with only what LibrIA has a value for: the server fills in
/// what is left out with what the model's file recommends.
#[derive(Debug, Serialize)]
struct ChatRequest<'conversation> {
    #[serde(flatten)]
    prompt: Prompt<'conversation>,
    stream: bool,
    max_tokens: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_p: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    seed: Option<u32>,
    #[serde(flatten)]
    reasoning_end: Option<ReasoningEnd>,
}

/// The body that asks for the reply that follows `prompt`, streamed. If
/// `ends_reasoning`, its reasoning can be ended, and is once it takes half
/// the longest reply: the other half is for the answer.
pub(crate) fn chat_request(
    prompt: Prompt<'_>,
    params: GenerationParams,
    ends_reasoning: bool,
) -> serde_json::Result<String> {
    serde_json::to_string(&ChatRequest {
        prompt,
        stream: true,
        max_tokens: params.max_tokens.value(),
        temperature: params.temperature.map(Temperature::value),
        top_p: params.top_p.map(TopP::value),
        seed: params.seed.value(),
        reasoning_end: ends_reasoning.then(|| ReasoningEnd {
            reasoning_control: true,
            reasoning_budget_tokens: params.max_tokens.value() / 2,
            reasoning_budget_message: END_OF_REASONING,
        }),
    })
}

#[cfg(test)]
mod tests {
    use libria_domain::{MaxTokens, Seed};
    use serde_json::{Value, json};

    use super::*;

    fn message(role: Role, text: &str) -> Message {
        Message::new(role, text).unwrap()
    }

    fn body(messages: &[Message], params: GenerationParams) -> Value {
        let prompt = Prompt::new(messages, true, None);
        serde_json::from_str(&chat_request(prompt, params, false).unwrap()).unwrap()
    }

    #[test]
    fn sampling_no_one_chose_is_not_sent_so_that_the_model_s_applies() {
        let hello = [message(Role::User, "Hello")];

        assert_eq!(
            body(&hello, GenerationParams::default()),
            json!({
                "messages": [{"role": "user", "content": "Hello"}],
                "stream": true,
                "max_tokens": MaxTokens::DEFAULT,
            })
        );
    }

    #[test]
    fn the_settings_the_user_chose_are_sent() {
        let params = GenerationParams {
            temperature: Some(Temperature::new(0.2).unwrap()),
            top_p: Some(TopP::new(0.9).unwrap()),
            max_tokens: MaxTokens::new(16).unwrap(),
            seed: Seed::fixed(42).unwrap(),
            ..GenerationParams::default()
        };

        let body = body(&[message(Role::User, "Hello")], params);

        // Written as chosen: 0.2 as a 64-bit number would be 0.20000000298.
        assert_eq!(body["temperature"].to_string(), "0.2");
        assert_eq!(body["top_p"].to_string(), "0.9");
        assert_eq!(body["max_tokens"], 16);
        assert_eq!(body["seed"], 42);
    }

    #[test]
    fn the_messages_keep_their_order_and_their_author() {
        let messages = [
            message(Role::System, "Be brief."),
            message(Role::User, "Capital of France?"),
            message(Role::Assistant, "Paris."),
            message(Role::User, "And of Spain?"),
        ];

        let body = body(&messages, GenerationParams::default());

        assert_eq!(
            body["messages"],
            json!([
                {"role": "system", "content": "Be brief."},
                {"role": "user", "content": "Capital of France?"},
                {"role": "assistant", "content": "Paris."},
                {"role": "user", "content": "And of Spain?"},
            ])
        );
    }
}
