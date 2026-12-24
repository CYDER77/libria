//! What a reply is asked for with: the body of a request to
//! `/v1/chat/completions`.

use libria_domain::{GenerationParams, Message, Role, Temperature, TopP};
use serde::Serialize;

use crate::template::ReasoningEnd;

/// The part of a request that makes what the model reads, which the server
/// also takes alone, to lay it out without writing a reply.
#[derive(Debug, Serialize)]
pub(crate) struct Prompt<'conversation> {
    messages: Vec<ChatMessage<'conversation>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    chat_template_kwargs: Option<TemplateOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_effort: Option<&'static str>,
    #[serde(flatten)]
    continuation: Option<Continuation>,
}

/// What the model is told of its thinking: only what its chat template reads.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ThinkingOrders {
    /// Whether to think.
    pub(crate) enabled: Option<bool>,
    /// How hard, as its template names it.
    pub(crate) effort: Option<&'static str>,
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
    /// with their reasoning if `with_reasoning`.
    pub(crate) fn new(
        messages: &'conversation [Message],
        with_reasoning: bool,
        thinking: ThinkingOrders,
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
                .enabled
                .map(|enable_thinking| TemplateOptions { enable_thinking }),
            reasoning_effort: thinking.effort,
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
/// replies of 12, none of 8 with it), or answer at random. A shorter one lets
/// it do so too. In English, the language most models reason in; Qwen advises
/// such a sentence.
///
/// The model writes it at its own speed, some 25 tokens before the answer. So
/// one whose marks say that the answer is for the user, Muse, goes without:
/// it answered well 15 times out of 15.
const END_OF_REASONING: &str = "\n\nConsidering the limited time given by the user, I have to \
    answer directly now, from what I have thought so far.\n";

/// How the server ends the reasoning before the model does.
#[derive(Debug, Serialize)]
struct EarlyEnd {
    /// Lets it be ended while the reply is written.
    reasoning_control: bool,
    /// The most tokens the model may think for.
    reasoning_budget_tokens: u32,
    /// Always sent, even empty: without it, the pinned build ends no reasoning
    /// whose marks it was told.
    reasoning_budget_message: &'static str,
    /// The marks around the reasoning, when the server does not know them.
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_budget_start_tag: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_budget_end_tags: Option<[&'static str; 1]>,
}

impl EarlyEnd {
    /// The end of a reasoning that takes `most_tokens`, or that the user asks
    /// for sooner; `None` when the server must not end it.
    fn new(end: ReasoningEnd, most_tokens: u32) -> Option<Self> {
        let marks = match end {
            ReasoningEnd::Never => return None,
            ReasoningEnd::KnownMarks => None,
            ReasoningEnd::MarksToTell(marks) => Some(marks),
        };
        Some(Self {
            reasoning_control: true,
            reasoning_budget_tokens: most_tokens,
            reasoning_budget_message: if marks.is_some() {
                ""
            } else {
                END_OF_REASONING
            },
            reasoning_budget_start_tag: marks.map(|marks| marks.start),
            reasoning_budget_end_tags: marks.map(|marks| [marks.end]),
        })
    }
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
    reasoning_end: Option<EarlyEnd>,
}

/// The body that asks for the reply that follows `prompt`, streamed. `end`
/// is how its reasoning can be ended, which it is once it has taken all the
/// user allows.
pub(crate) fn chat_request(
    prompt: Prompt<'_>,
    params: GenerationParams,
    end: ReasoningEnd,
) -> serde_json::Result<String> {
    serde_json::to_string(&ChatRequest {
        prompt,
        stream: true,
        max_tokens: params.max_tokens.value(),
        temperature: params.temperature.map(Temperature::value),
        top_p: params.top_p.map(TopP::value),
        seed: params.seed.value(),
        reasoning_end: EarlyEnd::new(end, params.thinking.limit.tokens(params.max_tokens)),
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
        let prompt = Prompt::new(messages, true, ThinkingOrders::default());
        serde_json::from_str(&chat_request(prompt, params, ReasoningEnd::Never).unwrap()).unwrap()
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
