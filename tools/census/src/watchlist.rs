use libria_domain::RepositoryId;
use serde::Deserialize;

use crate::error::CensusError;

/// A repository the census always judges, besides the most downloaded
/// ones, and why it is watched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Watched {
    /// The repository.
    pub repository: RepositoryId,
    /// Why it is on the list, for the report.
    pub why: Option<String>,
}

/// The watch list as written in its file.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WatchlistFile {
    #[serde(default)]
    repository: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: String,
    why: Option<String>,
}

/// The repositories of the watch list `text`, the TOML of
/// `compat/watchlist.toml`: one `[[repository]]` table each, with its `id`
/// and, if wanted, `why`.
pub(crate) fn parse(text: &str) -> Result<Vec<Watched>, CensusError> {
    let file: WatchlistFile =
        toml::from_str(text).map_err(|error| CensusError::Watchlist(error.to_string()))?;
    file.repository
        .into_iter()
        .map(|entry| {
            let repository = RepositoryId::new(&entry.id)
                .map_err(|error| CensusError::Watchlist(format!("{:?}: {error}", entry.id)))?;
            Ok(Watched {
                repository,
                why: entry.why,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_repository_comes_with_why_it_is_watched() {
        let text = r#"
            # Models met in practice.
            [[repository]]
            id = "unsloth/Qwen3.8-27B-GGUF"
            why = "A reasoning model."

            [[repository]]
            id = "Qwen/Qwen2.5-0.5B-Instruct"
        "#;

        let watched = parse(text).unwrap();

        assert_eq!(
            watched,
            [
                Watched {
                    repository: RepositoryId::new("unsloth/Qwen3.8-27B-GGUF").unwrap(),
                    why: Some("A reasoning model.".to_owned()),
                },
                Watched {
                    repository: RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct").unwrap(),
                    why: None,
                },
            ]
        );
    }

    #[test]
    fn an_empty_list_watches_nothing() {
        assert!(parse("").unwrap().is_empty());
    }

    #[test]
    fn a_list_that_cannot_be_read_is_refused() {
        let wrong = [
            "[[repository]]\nid = \"not an id\"",
            "[[repository]]\nwhy = \"no id\"",
            "[[repository]]\nid = \"a/b\"\nformat = \"gguf\"",
            "[[repository",
        ];

        for text in wrong {
            assert!(
                matches!(parse(text), Err(CensusError::Watchlist(_))),
                "{text}"
            );
        }
    }
}
