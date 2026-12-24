use libria_domain::{
    AccessRefusal, EngineAbilities, Judgement, ModelFormat, Reason, RepositoryId, Verdict,
};

/// The list a repository was judged for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum List {
    /// The most downloaded GGUF repositories, as Discover lists them.
    TopGguf,
    /// The most downloaded safetensors repositories, as Discover lists
    /// them.
    TopSafetensors,
    /// The watch list.
    Watchlist,
}

impl List {
    /// How the list is named in the table.
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::TopGguf => "top_gguf",
            Self::TopSafetensors => "top_safetensors",
            Self::Watchlist => "watchlist",
        }
    }
}

/// What became of the header of a repository's best file, which a deep
/// census reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HeaderRead {
    /// It was not asked for: the census is not a deep one, the model has no
    /// such header (safetensors), or what the hub says already refuses it
    /// for its files or its access.
    NotAsked,
    /// It is longer than the app reads: the verdict is still the one the
    /// hub's facts give.
    TooLong,
    /// It was read, and the verdict comes from it.
    Read {
        /// The verdict the hub's facts gave alone.
        hub_verdict: Verdict,
    },
}

/// One repository judged in one format.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    /// The list it was judged for.
    pub list: List,
    /// Its place in that list, from 1.
    pub rank: usize,
    /// The repository.
    pub repository: RepositoryId,
    /// How many times its files were downloaded, as the hub counts.
    pub downloads: u64,
    /// The format it was judged in.
    pub format: ModelFormat,
    /// Its architecture in that format, as the facts gave it.
    pub architecture: Option<String>,
    /// Whether it is gated.
    pub gated: bool,
    /// The judgement of its best model in that format, or `None` when it
    /// holds no file of that format.
    pub best: Option<Judgement>,
    /// What became of the header of its best model's file.
    pub header: HeaderRead,
    /// Why it is watched, for a repository of the watch list.
    pub why: Option<String>,
}

impl Row {
    /// The repository's verdict: its best model's. A repository listed in a
    /// format with no file of it lacks the model's files, unless it is
    /// gated: the hub hides the checksums of a gated repository's large
    /// files from whoever has not been granted access, and the catalogue
    /// leaves out a file without its checksum, so its models' files only
    /// seem missing. The census has no token, like a user who gave none.
    pub(crate) fn verdict(&self) -> Verdict {
        match &self.best {
            Some(best) => best.verdict.clone(),
            None if self.gated => Verdict::Unusable(Reason::AccessRefused(AccessRefusal::NoToken)),
            None => Verdict::Unusable(Reason::MissingFiles(None)),
        }
    }
}

/// A repository whose facts could not be read, and why.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unread {
    /// The list it was to be judged for.
    pub list: List,
    /// The repository.
    pub repository: RepositoryId,
    /// What went wrong.
    pub error: String,
}

/// A census: what was judged, against what, and when.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Census {
    /// The day it ran, as "YYYY-MM-DD".
    pub date: String,
    /// The commit of the code that judged, and whether it had changes not
    /// committed.
    pub commit: String,
    /// What each engine runs.
    pub engines: Vec<EngineAbilities>,
    /// The memory models were judged against, in bytes.
    pub memory_bytes: u64,
    /// Whether that memory is the machine's own, or one asked for.
    pub memory_is_the_machine_s: bool,
    /// How many of the most downloaded repositories of each format were
    /// asked for.
    pub top: usize,
    /// Whether the header of each GGUF repository's best file was read,
    /// besides what the hub says.
    pub deep: bool,
    /// Each repository judged, in each format.
    pub rows: Vec<Row>,
    /// The repositories whose facts could not be read.
    pub unread: Vec<Unread>,
}

impl Census {
    /// The name of its report and of its table, without their extension:
    /// its day, and "deep" for a deep one, so that the two censuses of a
    /// day can be compared.
    pub(crate) fn file_name(&self) -> String {
        let deep = if self.deep { "-deep" } else { "" };
        format!("census-{}{deep}", self.date)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row_without_model(gated: bool) -> Row {
        Row {
            list: List::TopSafetensors,
            rank: 1,
            repository: RepositoryId::new("meta-llama/Llama-3.1-8B-Instruct").unwrap(),
            downloads: 1,
            format: ModelFormat::Safetensors,
            architecture: Some("llama".to_owned()),
            gated,
            best: None,
            header: HeaderRead::NotAsked,
            why: None,
        }
    }

    #[test]
    fn a_repository_without_a_model_file_lacks_the_model_s_files() {
        assert_eq!(
            row_without_model(false).verdict(),
            Verdict::Unusable(Reason::MissingFiles(None))
        );
    }

    #[test]
    fn a_gated_repository_without_a_model_file_is_gated() {
        assert_eq!(
            row_without_model(true).verdict(),
            Verdict::Unusable(Reason::AccessRefused(AccessRefusal::NoToken))
        );
    }
}
