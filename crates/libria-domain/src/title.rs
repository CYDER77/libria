use crate::DomainError;

/// The name of a conversation, as shown in the list of conversations.
///
/// A title is never blank and never longer than [`Title::MAX_CHARS`]
/// characters. It is tidied first: outer whitespace is dropped and every
/// run of spaces, tabs or line breaks becomes a single space, so a title
/// always fits on one line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Title(String);

impl Title {
    /// The most characters a title may have. Characters are counted as
    /// Unicode scalar values (Rust's `char`), not bytes, so "é" counts once.
    pub const MAX_CHARS: usize = 80;

    /// Marks a title cut from a longer text.
    const ELLIPSIS: char = '…';

    /// A title the user chose, or [`DomainError::EmptyTitle`] when it is
    /// blank and [`DomainError::TitleTooLong`] when, once tidied, it has
    /// more than [`Title::MAX_CHARS`] characters.
    pub fn new(text: &str) -> Result<Self, DomainError> {
        let text = tidy(text);
        if text.is_empty() {
            return Err(DomainError::EmptyTitle);
        }
        if text.chars().count() > Self::MAX_CHARS {
            return Err(DomainError::TitleTooLong);
        }
        Ok(Self(text))
    }

    /// The default title of a conversation, taken from its first user
    /// message: the tidied text, cut to the limit with an ellipsis when it
    /// is longer. `None` when the message is blank.
    pub(crate) fn derived_from(message: &str) -> Option<Self> {
        let text = tidy(message);
        if text.is_empty() {
            return None;
        }
        if text.chars().count() <= Self::MAX_CHARS {
            return Some(Self(text));
        }
        // Keep room for the ellipsis, and no space right before it.
        let kept: String = text.chars().take(Self::MAX_CHARS - 1).collect();
        let mut title = kept.trim_end().to_owned();
        title.push(Self::ELLIPSIS);
        Some(Self(title))
    }

    /// The title's text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Drops outer whitespace and turns each inner run of whitespace into
/// one space.
fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_keeps_its_text() {
        assert_eq!(Title::new("Trip to Lyon").unwrap().as_str(), "Trip to Lyon");
    }

    #[test]
    fn a_title_loses_outer_whitespace_and_inner_runs_become_one_space() {
        let title = Title::new("  Trip \n\n to\tLyon  ").unwrap();

        assert_eq!(title.as_str(), "Trip to Lyon");
    }

    #[test]
    fn a_blank_title_is_rejected() {
        for text in ["", " \n\t "] {
            assert_eq!(Title::new(text), Err(DomainError::EmptyTitle));
        }
    }

    #[test]
    fn a_title_of_the_maximum_length_is_accepted() {
        let text = "a".repeat(Title::MAX_CHARS);

        assert_eq!(Title::new(&text).unwrap().as_str(), text);
    }

    #[test]
    fn a_title_longer_than_the_maximum_is_rejected() {
        let text = "a".repeat(Title::MAX_CHARS + 1);

        assert_eq!(Title::new(&text), Err(DomainError::TitleTooLong));
    }

    #[test]
    fn the_length_is_counted_in_characters_not_bytes() {
        // Each "é" takes two bytes in UTF-8.
        let text = "é".repeat(Title::MAX_CHARS);

        assert_eq!(Title::new(&text).unwrap().as_str(), text);
    }

    #[test]
    fn the_limit_applies_after_whitespace_is_tidied() {
        let text = format!("  {}  ", "a".repeat(Title::MAX_CHARS));

        assert!(Title::new(&text).is_ok());
    }

    #[test]
    fn a_title_derived_from_a_short_message_is_the_tidied_message() {
        let title = Title::derived_from("  What is\na GGUF file?  ").unwrap();

        assert_eq!(title.as_str(), "What is a GGUF file?");
    }

    #[test]
    fn a_title_derived_from_a_long_message_is_cut_to_the_limit_and_ends_with_an_ellipsis() {
        let message = "word ".repeat(40);

        let title = Title::derived_from(&message).unwrap();

        assert_eq!(title.as_str().chars().count(), Title::MAX_CHARS);
        assert!(title.as_str().ends_with('…'), "title: {:?}", title.as_str());
        assert!(message.starts_with(title.as_str().trim_end_matches('…')));
    }

    #[test]
    fn a_cut_title_does_not_end_with_a_space_before_the_ellipsis() {
        // Cut after 79 characters, the text would end with a space.
        let message = format!("{} {}", "a".repeat(78), "b".repeat(10));

        let title = Title::derived_from(&message).unwrap();

        assert_eq!(title.as_str(), format!("{}…", "a".repeat(78)));
    }

    #[test]
    fn a_message_of_exactly_the_limit_is_not_cut() {
        let message = "a".repeat(Title::MAX_CHARS);

        assert_eq!(Title::derived_from(&message).unwrap().as_str(), message);
    }

    #[test]
    fn no_title_is_derived_from_a_blank_message() {
        assert_eq!(Title::derived_from(" \n "), None);
    }
}
