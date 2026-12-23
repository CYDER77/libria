//! What the command line asks for.

use crate::error::EngineToolError;

/// How the tool is used, shown when the command line is not understood.
const USAGE: &str =
    "usage: libria-engine fetch [variant [platform]] | build <variant> | capabilities";

/// One thing to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Install the pinned engine from its archives.
    Fetch {
        /// The variant, or the platform's default one.
        variant: Option<String>,
        /// The platform, or this machine's.
        platform: Option<String>,
    },
    /// Build the pinned llama.cpp from source for this machine.
    Build {
        /// The variant.
        variant: String,
    },
    /// Write what the pinned llama.cpp can run.
    Capabilities,
}

impl Command {
    /// Reads the arguments that follow the program's name.
    pub fn parse(arguments: &[String]) -> Result<Self, EngineToolError> {
        let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
        let fetch = |variant: Option<&str>, platform: Option<&str>| Self::Fetch {
            variant: variant.map(str::to_owned),
            platform: platform.map(str::to_owned),
        };
        match words.as_slice() {
            ["fetch"] => Ok(fetch(None, None)),
            ["fetch", variant] => Ok(fetch(Some(variant), None)),
            ["fetch", variant, platform] => Ok(fetch(Some(variant), Some(platform))),
            ["build", variant] => Ok(Self::Build {
                variant: (*variant).to_owned(),
            }),
            ["capabilities"] => Ok(Self::Capabilities),
            _ => Err(EngineToolError::Usage(USAGE.to_owned())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Command, EngineToolError> {
        let arguments: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
        Command::parse(&arguments)
    }

    #[test]
    fn fetch_takes_a_variant_and_a_platform_both_optional() {
        let fetch = |variant: Option<&str>, platform: Option<&str>| Command::Fetch {
            variant: variant.map(str::to_owned),
            platform: platform.map(str::to_owned),
        };

        assert_eq!(parse("fetch").unwrap(), fetch(None, None));
        assert_eq!(parse("fetch cpu").unwrap(), fetch(Some("cpu"), None));
        assert_eq!(
            parse("fetch cpu windows-x86_64").unwrap(),
            fetch(Some("cpu"), Some("windows-x86_64"))
        );
    }

    #[test]
    fn build_needs_a_variant() {
        let cuda = Command::Build {
            variant: "cuda".to_owned(),
        };

        assert_eq!(parse("build cuda").unwrap(), cuda);
        assert!(parse("build").is_err());
    }

    #[test]
    fn capabilities_takes_nothing() {
        assert_eq!(parse("capabilities").unwrap(), Command::Capabilities);
        assert!(parse("capabilities now").is_err());
    }

    #[test]
    fn anything_else_is_answered_with_the_usage() {
        for line in ["", "update", "fetch a b c"] {
            assert_eq!(parse(line).unwrap_err().to_string(), USAGE, "{line:?}");
        }
    }
}
