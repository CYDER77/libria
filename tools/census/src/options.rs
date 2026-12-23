use std::path::PathBuf;

use crate::cache::CacheMode;
use crate::error::CensusError;

/// What the census was asked to do, from its command line.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Options {
    /// How many of the most downloaded repositories of each format to judge.
    pub top: usize,
    /// The memory to judge models against, in bytes, or `None` for the
    /// whole memory of the machine the census runs on.
    pub memory_bytes: Option<u64>,
    /// Whether to read the header of each GGUF repository's best file, a
    /// few megabytes each, besides what the hub says.
    pub deep: bool,
    /// Whether the hub's answers kept on disk are used, and whether the
    /// network may be.
    pub mode: CacheMode,
    /// The watch list, whose repositories are judged besides the most
    /// downloaded ones.
    pub watchlist: PathBuf,
    /// Where the hub's answers are kept.
    pub cache: PathBuf,
    /// The folder the report and the table are written to.
    pub output: PathBuf,
}

/// How to call the census, for the message of a wrong command line.
pub(crate) const USAGE: &str = "usage: libria-census [--top N] [--memory-gib N] [--deep] \
[--offline | --refresh] [--watchlist FILE] [--cache FOLDER] [--output FOLDER]";

impl Default for Options {
    /// The 200 most downloaded repositories of each format, the machine's
    /// memory, the hub's answers kept on disk, and the paths of the
    /// repository, from its root.
    fn default() -> Self {
        Self {
            top: 200,
            memory_bytes: None,
            deep: false,
            mode: CacheMode::UseKept,
            watchlist: PathBuf::from("compat/watchlist.toml"),
            cache: PathBuf::from("compat/cache"),
            output: PathBuf::from("docs/compat"),
        }
    }
}

impl Options {
    /// The options `arguments` give, the program's name left out, the
    /// others at their default; [`CensusError::Usage`] when they cannot be
    /// read.
    pub(crate) fn parse(arguments: impl IntoIterator<Item = String>) -> Result<Self, CensusError> {
        let mut options = Self::default();
        let mut modes = 0;
        let mut arguments = arguments.into_iter();
        while let Some(option) = arguments.next() {
            let mut value = || {
                arguments
                    .next()
                    .ok_or_else(|| CensusError::Usage(format!("{option} needs a value")))
            };
            match option.as_str() {
                "--top" => options.top = positive(&option, &value()?)?,
                "--memory-gib" => {
                    let gibibytes = u64::try_from(positive(&option, &value()?)?)
                        .map_err(|_| CensusError::Usage(format!("{option} is too large")))?;
                    options.memory_bytes = Some(gibibytes.saturating_mul(GIB));
                }
                "--deep" => options.deep = true,
                "--offline" | "--refresh" => {
                    modes += 1;
                    options.mode = if option == "--offline" {
                        CacheMode::Offline
                    } else {
                        CacheMode::Refresh
                    };
                }
                "--watchlist" => options.watchlist = PathBuf::from(value()?),
                "--cache" => options.cache = PathBuf::from(value()?),
                "--output" => options.output = PathBuf::from(value()?),
                other => return Err(CensusError::Usage(format!("unknown option {other}"))),
            }
        }
        if modes > 1 {
            return Err(CensusError::Usage(
                "--offline and --refresh exclude each other".to_owned(),
            ));
        }
        Ok(options)
    }
}

/// A gibibyte, in bytes.
const GIB: u64 = 1024 * 1024 * 1024;

/// The whole number above zero that `text`, the value of `option`, writes.
fn positive(option: &str, text: &str) -> Result<usize, CensusError> {
    match text.parse::<usize>() {
        Ok(number) if number > 0 => Ok(number),
        _ => Err(CensusError::Usage(format!(
            "{option} takes a whole number above zero, not {text:?}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(arguments: &[&str]) -> Result<Options, CensusError> {
        Options::parse(arguments.iter().map(|argument| (*argument).to_owned()))
    }

    #[test]
    fn no_argument_gives_the_defaults() {
        assert_eq!(parse(&[]).unwrap(), Options::default());
        assert_eq!(Options::default().top, 200);
        assert!(!Options::default().deep);
    }

    #[test]
    fn every_option_can_be_set() {
        let options = parse(&[
            "--top",
            "50",
            "--memory-gib",
            "16",
            "--deep",
            "--refresh",
            "--watchlist",
            "list.toml",
            "--cache",
            "/tmp/cache",
            "--output",
            "out",
        ])
        .unwrap();

        assert_eq!(
            options,
            Options {
                top: 50,
                memory_bytes: Some(16 * 1024 * 1024 * 1024),
                deep: true,
                mode: CacheMode::Refresh,
                watchlist: PathBuf::from("list.toml"),
                cache: PathBuf::from("/tmp/cache"),
                output: PathBuf::from("out"),
            }
        );
        assert_eq!(parse(&["--offline"]).unwrap().mode, CacheMode::Offline);
    }

    #[test]
    fn a_wrong_command_line_is_refused_with_the_usage() {
        let wrong: [&[&str]; 6] = [
            &["--top"],
            &["--top", "many"],
            &["--top", "0"],
            &["--memory-gib", "-1"],
            &["--offline", "--refresh"],
            &["--verbose"],
        ];

        for arguments in wrong {
            assert!(
                matches!(parse(arguments), Err(CensusError::Usage(_))),
                "{arguments:?}"
            );
        }
    }
}
