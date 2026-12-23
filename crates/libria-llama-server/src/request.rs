//! What a reply is asked for with: the body of a request to
//! `/v1/chat/completions`.

use libria_domain::{GenerationParams, Message, Role, Temperature, TopP};
use serde::Serialize;

use crate::reasoning;

/// The request, with only what LibrIA has a value for: the server fills in
/// what is left out with what the model's file recommends.
#[derive(Debug, Serialize)]
struct ChatRequest<'conversation> {
    messages: Vec<ChatMessage<'conversation>>,
    stream: bool,
    max_tokens: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_p: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    seed: Option<u32>,
}

#[derive(Debug, Serialize)]
struct ChatMessage<'conversation> {
    role: &'static str,
    content: &'conversation str,
    /// What the model thought before it answered: its chat template decides
    /// whether it is to read it again.
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_content: Option<&'conversation str>,
}

/// The body that asks for the reply that follows `messages`, streamed.
pub(crate) fn chat_request(
    messages: &[Message],
    params: GenerationParams,
) -> serde_json::Result<String> {
    serde_json::to_string(&ChatRequest {
        messages: messages.iter().map(chat_message).collect(),
        stream: true,
        max_tokens: params.max_tokens.value(),
        temperature: params.temperature.map(Temperature::value),
        top_p: params.top_p.map(TopP::value),
        seed: params.seed.value(),
    })
}

fn chat_message(message: &Message) -> ChatMessage<'_> {
    let (role, (reasoning_content, content)) = match message.role() {
        Role::System => ("system", (None, message.text())),
        Role::User => ("user", (None, message.text())),
        Role::Assistant => ("assistant", reasoning::split(message.text())),
    };
    ChatMessage {
        role,
        content,
        reasoning_content,
    }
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
        serde_json::from_str(&chat_request(messages, params).unwrap()).unwrap()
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

    #[test]
    fn the_reasoning_of_earlier_replies_goes_back_apart_from_the_answer() {
        let messages = [
            message(Role::User, "Capital of France?"),
            message(Role::Assistant, "<think>\nEasy.\n</think>\n\nParis."),
            // A user may write the tags: their text is never cut.
            message(Role::User, "<think>\nWhat is this tag?"),
        ];

        let body = body(&messages, GenerationParams::default());

        assert_eq!(
            body["messages"],
            json!([
                {"role": "user", "content": "Capital of France?"},
                {"role": "assistant", "content": "Paris.", "reasoning_content": "Easy."},
                {"role": "user", "content": "<think>\nWhat is this tag?"},
            ])
        );
    }
}
