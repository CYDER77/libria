/// A domain rule that was broken. Each variant names one rule, so callers
/// can react to it and the UI can pick a translated message for it.
///
/// The `#[error]` texts are for logs and developers only. User-visible
/// text goes through the i18n layer, keyed on the variant.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DomainError {
    /// A message text was empty or only whitespace.
    #[error("message text is empty or only whitespace")]
    EmptyText,
    /// The conversation was asked for a new turn while the model was still
    /// writing its reply.
    #[error("a reply is in progress")]
    ReplyInProgress,
    /// A reply was completed or interrupted, but none had been started.
    #[error("no reply is in progress")]
    NoReplyInProgress,
    /// A message other than an assistant reply was marked as interrupted:
    /// only the model can be stopped before finishing.
    #[error("only an assistant reply can be interrupted")]
    InterruptedNonAssistantMessage,
    /// A message other than an assistant reply was given a reasoning: only
    /// the model's is kept.
    #[error("only an assistant reply can have a reasoning")]
    ReasoningInNonAssistantMessage,
    /// The last message was asked to go on, but it is not a reply cut by
    /// its length.
    #[error("the last message is not a reply that can go on")]
    NoReplyToContinue,
    /// Another reply was asked for, but the last message has an answer
    /// already, or there is no message.
    #[error("no message waits for an answer")]
    NoReplyToRetry,
    /// A system message was found among the user and assistant messages;
    /// the system prompt has a place of its own.
    #[error("a system message is among the conversation's messages")]
    MisplacedSystemMessage,
    /// A temperature was outside 0.0 to 2.0, or was NaN.
    #[error("temperature must be between 0.0 and 2.0")]
    InvalidTemperature,
    /// A top_p was zero or below, above one, or NaN.
    #[error("top_p must be above 0.0 and at most 1.0")]
    InvalidTopP,
    /// A max_tokens was zero.
    #[error("max_tokens must be at least 1")]
    InvalidMaxTokens,
    /// A fixed seed used the value reserved to mean "random".
    #[error("seed {} is reserved to mean a random seed", u32::MAX)]
    ReservedSeed,
    /// A text given as the token of a catalogue account cannot be one. The
    /// text is not repeated: it may hold part of a real one.
    #[error("this text cannot be an access token")]
    InvalidToken,
    /// A model display name was empty or only whitespace.
    #[error("model display name is empty or only whitespace")]
    EmptyModelName,
    /// A model file path was empty.
    #[error("model file path is empty")]
    EmptyModelPath,
    /// A conversation title was empty or only whitespace.
    #[error("conversation title is empty or only whitespace")]
    EmptyTitle,
    /// A conversation title was longer than the limit.
    #[error(
        "conversation title is longer than {} characters",
        crate::Title::MAX_CHARS
    )]
    TitleTooLong,
    /// A catalogue repository id was not of the form "owner/name".
    #[error("repository id must be of the form \"owner/name\"")]
    InvalidRepositoryId,
    /// A model file name was empty or only whitespace.
    #[error("model file name is empty or only whitespace")]
    EmptyFileName,
    /// A checksum was not written as hexadecimal digits of its length: 64
    /// for a SHA-256, 40 for a Git blob id.
    #[error("checksum is not written as hexadecimal digits of its length")]
    InvalidChecksum,
    /// A model package had no file, a GGUF one files that are not the parts
    /// of one model, or a safetensors one a file outside its folder.
    #[error("a model package holds no file, several GGUF models, or a file outside its folder")]
    InvalidPackage,
    /// A download's progress counted more bytes than the file has.
    #[error("downloaded bytes exceed the file's size")]
    ProgressBeyondTotal,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_domain_error_is_a_standard_error_with_a_message() {
        let error: &dyn std::error::Error = &DomainError::EmptyText;

        assert_eq!(
            error.to_string(),
            "message text is empty or only whitespace"
        );
    }
}
