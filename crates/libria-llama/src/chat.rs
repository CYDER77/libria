use libria_application::ports::InferenceError;
use libria_domain::{Message, Role};
use llama_cpp_2::model::{LlamaChatMessage, LlamaChatTemplate, LlamaModel};

use crate::errors::IntoPortError;

/// The chat template embedded in the model file: the layout, specific to
/// each model, in which it was trained to read a conversation.
///
/// Returns [`InferenceError::MissingChatTemplate`] when the file has none,
/// and [`InferenceError::UnsupportedChatTemplate`] when llama.cpp cannot
/// apply it.
pub(crate) fn chat_template(model: &LlamaModel) -> Result<LlamaChatTemplate, InferenceError> {
    let template = model
        .chat_template(None)
        .map_err(IntoPortError::into_port_error)?;
    // llama.cpp only tells whether it can apply a template by trying, so
    // try once on a sample: a model it cannot chat with is refused when it
    // is loaded rather than at the first message.
    let sample = [llama_message(Role::User, "Hello")?];
    model
        .apply_chat_template(&template, &sample, true)
        .map_err(IntoPortError::into_port_error)?;
    Ok(template)
}

/// The prompt the model reads for `messages`: laid out by the model's own
/// chat template and ending where the assistant's reply begins.
pub(crate) fn format_prompt(
    model: &LlamaModel,
    template: &LlamaChatTemplate,
    messages: &[Message],
) -> Result<String, InferenceError> {
    let chat = messages
        .iter()
        .map(|message| llama_message(message.role(), message.text()))
        .collect::<Result<Vec<_>, _>>()?;
    model
        .apply_chat_template(template, &chat, true)
        .map_err(IntoPortError::into_port_error)
}

/// One message as llama.cpp's chat template engine takes it.
fn llama_message(role: Role, text: &str) -> Result<LlamaChatMessage, InferenceError> {
    LlamaChatMessage::new(role_name(role).to_owned(), text.to_owned())
        .map_err(IntoPortError::into_port_error)
}

/// The role names that chat templates expect. Every template uses these
/// same names (it is the layout around them that differs), so naming them
/// here does not tie the code to any model.
fn role_name(role: Role) -> &'static str {
    match role {
        Role::System => "system",
        Role::User => "user",
        Role::Assistant => "assistant",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_get_the_names_chat_templates_expect() {
        assert_eq!(role_name(Role::System), "system");
        assert_eq!(role_name(Role::User), "user");
        assert_eq!(role_name(Role::Assistant), "assistant");
    }

    #[test]
    fn a_message_with_a_nul_character_cannot_be_handed_to_llama_cpp() {
        assert!(matches!(
            llama_message(Role::User, "a\0b"),
            Err(InferenceError::EngineFailure(_))
        ));
    }

    #[test]
    fn an_ordinary_message_can_be_handed_to_llama_cpp() {
        assert!(llama_message(Role::User, "Bonjour 👋").is_ok());
    }
}
