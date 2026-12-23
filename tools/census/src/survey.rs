//! The census's round: each repository of the lists, its facts asked of
//! the hub, judged by the engine of each format.

use libria_application::ports::{EngineDescription, SystemMemory};
use libria_application::use_cases::judge_repository;
use libria_domain::{Judgement, ModelFile, ModelFormat, RepositoryId};
use serde_json::Value;

use crate::census::{List, Row, Unread};
use crate::error::CensusError;
use crate::facts::{TemplateFile, downloads, gguf_facts, is_gated, safetensors_facts};
use crate::watchlist::Watched;

/// What the census asks the hub. The real hub keeps its answers on disk
/// (hub.rs); the tests give their own.
pub(crate) trait Answers {
    /// The `count` most downloaded repositories in `format`, as Discover
    /// lists them, most downloaded first.
    fn most_downloaded(
        &self,
        format: ModelFormat,
        count: usize,
    ) -> Result<Vec<Listed>, CensusError>;

    /// The files of `repository`.
    fn files(&self, repository: &RepositoryId) -> Result<Vec<ModelFile>, CensusError>;

    /// The details of `repository`: its GGUF summary, its configuration,
    /// its tensor types, whether it is gated, its downloads.
    fn details(&self, repository: &RepositoryId) -> Result<Value, CensusError>;

    /// The text of the file at `path` in `repository`, or `None` when the
    /// hub does not give it.
    fn file_text(
        &self,
        repository: &RepositoryId,
        path: &str,
    ) -> Result<Option<String>, CensusError>;
}

/// A repository as a list of the most downloaded gives it.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    /// The repository.
    pub repository: RepositoryId,
    /// How many times its files were downloaded, as the hub counts.
    pub downloads: u64,
}

/// What judges the models: the engine of each format, and the memory.
pub(crate) struct Judges<'a> {
    /// The engine of GGUF models.
    pub gguf: &'a dyn EngineDescription,
    /// The engine of safetensors models.
    pub safetensors: &'a dyn EngineDescription,
    /// The memory models are judged against.
    pub memory: &'a dyn SystemMemory,
}

/// The template file of a safetensors model, at the repository's root.
const TEMPLATE_FILE: &str = "chat_template.jinja";

/// Judges the `top` most downloaded repositories of each format, then
/// those of `watchlist` in each format they hold, and gives each one's
/// row, and the repositories whose facts could not be read. Only a list
/// of the most downloaded that cannot be read stops the census.
pub(crate) fn survey(
    answers: &dyn Answers,
    judges: &Judges<'_>,
    top: usize,
    watchlist: &[Watched],
) -> Result<(Vec<Row>, Vec<Unread>), CensusError> {
    let mut rows = Vec::new();
    let mut unread = Vec::new();
    for (list, format) in [
        (List::TopGguf, ModelFormat::Gguf),
        (List::TopSafetensors, ModelFormat::Safetensors),
    ] {
        let listed = answers.most_downloaded(format, top)?;
        for (place, entry) in listed.iter().enumerate() {
            let placing = Placing {
                list,
                rank: place + 1,
                downloads: Some(entry.downloads),
                why: None,
            };
            tracing::info!(
                "{} {}/{}: {}",
                list.code(),
                placing.rank,
                listed.len(),
                entry.repository.as_str()
            );
            match judge_in_formats(answers, judges, &entry.repository, &placing, &[format]) {
                Ok(judged) => rows.extend(judged),
                Err(error) => unread.push(unread_of(&placing, &entry.repository, &error)),
            }
        }
    }
    for (place, watched) in watchlist.iter().enumerate() {
        let placing = Placing {
            list: List::Watchlist,
            rank: place + 1,
            downloads: None,
            why: watched.why.clone(),
        };
        tracing::info!("watchlist: {}", watched.repository.as_str());
        let formats = [ModelFormat::Gguf, ModelFormat::Safetensors];
        match judge_in_formats(answers, judges, &watched.repository, &placing, &formats) {
            Ok(judged) if judged.is_empty() => unread.push(unread_of(
                &placing,
                &watched.repository,
                &"it holds no GGUF nor safetensors model file",
            )),
            Ok(judged) => rows.extend(judged),
            Err(error) => unread.push(unread_of(&placing, &watched.repository, &error)),
        }
    }
    Ok((rows, unread))
}

/// Where a repository comes in the census.
struct Placing {
    list: List,
    rank: usize,
    /// Its downloads as its list gave them, or `None` to read them from
    /// its details.
    downloads: Option<u64>,
    why: Option<String>,
}

/// The row of `repository` in each of `formats` it holds a file of.
fn judge_in_formats(
    answers: &dyn Answers,
    judges: &Judges<'_>,
    repository: &RepositoryId,
    placing: &Placing,
    formats: &[ModelFormat],
) -> Result<Vec<Row>, CensusError> {
    let files = answers.files(repository)?;
    let details = answers.details(repository)?;
    let held: Vec<ModelFormat> = libria_domain::Candidate::in_repository(&files)
        .iter()
        .map(libria_domain::Candidate::format)
        .collect();
    let mut rows = Vec::new();
    for &format in formats {
        // A repository of a list is judged in its format even without a
        // file of it: its row then says the files are missing.
        if formats.len() > 1 && !held.contains(&format) {
            continue;
        }
        let (architecture, best) = judge_in(answers, judges, repository, &files, &details, format)?;
        rows.push(Row {
            list: placing.list,
            rank: placing.rank,
            repository: repository.clone(),
            downloads: placing.downloads.unwrap_or_else(|| downloads(&details)),
            format,
            architecture,
            gated: is_gated(&details),
            best,
            why: placing.why.clone(),
        });
    }
    Ok(rows)
}

/// The architecture the facts give `repository` in `format`, and the
/// judgement of its best model in that format.
fn judge_in(
    answers: &dyn Answers,
    judges: &Judges<'_>,
    repository: &RepositoryId,
    files: &[ModelFile],
    details: &Value,
    format: ModelFormat,
) -> Result<(Option<String>, Option<Judgement>), CensusError> {
    let (engine, facts) = match format {
        ModelFormat::Gguf => (judges.gguf, gguf_facts(details, files)),
        ModelFormat::Safetensors => {
            let template_file = template_file(answers, repository, files, details)?;
            (
                judges.safetensors,
                safetensors_facts(details, template_file),
            )
        }
    };
    let judgements = judge_repository(engine, judges.memory, files, &facts);
    Ok((facts.architecture, Judgement::best(&judgements).cloned()))
}

/// What becomes of a safetensors repository's own template file: the hub
/// gives a gated repository's files to an account only, so it is not
/// asked for one.
fn template_file(
    answers: &dyn Answers,
    repository: &RepositoryId,
    files: &[ModelFile],
    details: &Value,
) -> Result<TemplateFile, CensusError> {
    if !files.iter().any(|file| file.name() == TEMPLATE_FILE) {
        return Ok(TemplateFile::NotThere);
    }
    if is_gated(details) {
        return Ok(TemplateFile::Unreadable);
    }
    Ok(match answers.file_text(repository, TEMPLATE_FILE)? {
        Some(text) => TemplateFile::Read(text),
        None => TemplateFile::Unreadable,
    })
}

/// The repository at `placing` that `error` kept from being judged.
fn unread_of(
    placing: &Placing,
    repository: &RepositoryId,
    error: &dyn std::fmt::Display,
) -> Unread {
    tracing::warn!("{} left out: {error}", repository.as_str());
    Unread {
        list: placing.list,
        repository: repository.clone(),
        error: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use libria_application::fakes::{FakeEngineDescription, FakeSystemMemory};
    use libria_domain::{EngineAbilities, MissingFact, Reason, Sha256, Verdict};
    use serde_json::json;

    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;
    const CHATML: &str =
        "{% for message in messages %}<|im_start|>{{ message.content }}{% endfor %}";

    /// A hub that knows the repositories a test gives it, and tells which
    /// files were asked.
    #[derive(Default)]
    struct FakeHub {
        lists: HashMap<&'static str, Vec<Listed>>,
        files: HashMap<String, Vec<ModelFile>>,
        details: HashMap<String, Value>,
        texts: HashMap<(String, String), String>,
        texts_asked: RefCell<Vec<String>>,
    }

    impl FakeHub {
        fn with(mut self, id: &str, files: Vec<ModelFile>, details: Value) -> Self {
            self.files.insert(id.to_owned(), files);
            self.details.insert(id.to_owned(), details);
            self
        }

        fn listing(mut self, format: ModelFormat, ids: &[&str]) -> Self {
            let listed = ids
                .iter()
                .enumerate()
                .map(|(place, id)| Listed {
                    repository: RepositoryId::new(id).unwrap(),
                    downloads: 1_000 - u64::try_from(place).unwrap(),
                })
                .collect();
            self.lists.insert(key(format), listed);
            self
        }

        fn with_text(mut self, id: &str, path: &str, text: &str) -> Self {
            self.texts
                .insert((id.to_owned(), path.to_owned()), text.to_owned());
            self
        }
    }

    fn key(format: ModelFormat) -> &'static str {
        match format {
            ModelFormat::Gguf => "gguf",
            ModelFormat::Safetensors => "safetensors",
        }
    }

    fn not_found(repository: &RepositoryId) -> CensusError {
        CensusError::Hub(format!("{} not found", repository.as_str()))
    }

    impl Answers for FakeHub {
        fn most_downloaded(
            &self,
            format: ModelFormat,
            count: usize,
        ) -> Result<Vec<Listed>, CensusError> {
            let listed = self
                .lists
                .get(key(format))
                .ok_or_else(|| CensusError::Hub("no list".to_owned()))?;
            Ok(listed.iter().take(count).cloned().collect())
        }

        fn files(&self, repository: &RepositoryId) -> Result<Vec<ModelFile>, CensusError> {
            self.files
                .get(repository.as_str())
                .cloned()
                .ok_or_else(|| not_found(repository))
        }

        fn details(&self, repository: &RepositoryId) -> Result<Value, CensusError> {
            self.details
                .get(repository.as_str())
                .cloned()
                .ok_or_else(|| not_found(repository))
        }

        fn file_text(
            &self,
            repository: &RepositoryId,
            path: &str,
        ) -> Result<Option<String>, CensusError> {
            self.texts_asked
                .borrow_mut()
                .push(format!("{}/{path}", repository.as_str()));
            Ok(self
                .texts
                .get(&(repository.as_str().to_owned(), path.to_owned()))
                .cloned())
        }
    }

    fn file(name: &str, size_bytes: u64) -> ModelFile {
        ModelFile::new(
            name,
            size_bytes,
            Sha256::from_hex(&"ab".repeat(32)).unwrap(),
        )
        .unwrap()
    }

    fn engine(format: ModelFormat, architectures: &[&str]) -> FakeEngineDescription {
        FakeEngineDescription::new(EngineAbilities {
            tensor_type_numbers: Vec::new(),
            format,
            engine: "fake".to_owned(),
            chat_architectures: architectures
                .iter()
                .map(|name| (*name).to_owned())
                .collect(),
            not_chat_architectures: Vec::new(),
            tensor_types: vec!["BF16".to_owned()],
            quantization_methods: Vec::new(),
        })
    }

    fn gguf_repository(architecture: &str) -> (Vec<ModelFile>, Value) {
        (
            vec![
                file("model-Q4_K_M.gguf", 4 * GIB),
                file("mmproj-F16.gguf", GIB),
            ],
            json!({
                "downloads": 5,
                "gated": false,
                "gguf": {
                    "architecture": architecture,
                    "chat_template": CHATML,
                    "totalFileSize": 4 * GIB,
                }
            }),
        )
    }

    fn safetensors_files(with_template_file: bool) -> Vec<ModelFile> {
        let mut files = vec![
            file("config.json", 600),
            file("model.safetensors", GIB),
            file("tokenizer.json", 7_000_000),
            file("tokenizer_config.json", 7_000),
        ];
        if with_template_file {
            files.push(file(TEMPLATE_FILE, 2_000));
        }
        files
    }

    fn safetensors_details(gated: bool, template: Option<&str>) -> Value {
        json!({
            "downloads": 7,
            "gated": if gated { json!("auto") } else { json!(false) },
            "config": {
                "model_type": "qwen2",
                "tokenizer_config": { "eos_token": "<|im_end|>", "chat_template": template }
            },
            "safetensors": { "parameters": { "BF16": 494_032_768 } }
        })
    }

    fn run(hub: &FakeHub, top: usize, watchlist: &[Watched]) -> (Vec<Row>, Vec<Unread>) {
        let gguf = engine(ModelFormat::Gguf, &["qwen2", "llama"]);
        let safetensors = engine(ModelFormat::Safetensors, &["qwen2"]);
        let memory = FakeSystemMemory::with_available(16 * GIB);
        let judges = Judges {
            gguf: &gguf,
            safetensors: &safetensors,
            memory: &memory,
        };
        survey(hub, &judges, top, watchlist).unwrap()
    }

    fn summary(rows: &[Row]) -> Vec<(List, usize, &str, ModelFormat, Verdict)> {
        rows.iter()
            .map(|row| {
                (
                    row.list,
                    row.rank,
                    row.repository.as_str(),
                    row.format,
                    row.verdict(),
                )
            })
            .collect()
    }

    #[test]
    fn each_list_of_the_most_downloaded_is_judged_in_its_format_in_order() {
        let (qwen_files, qwen) = gguf_repository("qwen2");
        let (lfm_files, lfm) = gguf_repository("lfm3");
        let hub = FakeHub::default()
            .with("Qwen/Qwen-GGUF", qwen_files, qwen)
            .with("Liquid/Lfm3-GGUF", lfm_files, lfm)
            .with(
                "Qwen/Qwen2.5",
                safetensors_files(false),
                safetensors_details(false, Some(CHATML)),
            )
            .listing(
                ModelFormat::Gguf,
                &["Qwen/Qwen-GGUF", "Liquid/Lfm3-GGUF", "Not/Asked"],
            )
            .listing(ModelFormat::Safetensors, &["Qwen/Qwen2.5"]);

        let (rows, unread) = run(&hub, 2, &[]);

        assert_eq!(
            summary(&rows),
            [
                (
                    List::TopGguf,
                    1,
                    "Qwen/Qwen-GGUF",
                    ModelFormat::Gguf,
                    Verdict::Usable
                ),
                (
                    List::TopGguf,
                    2,
                    "Liquid/Lfm3-GGUF",
                    ModelFormat::Gguf,
                    Verdict::Unusable(Reason::UnknownArchitecture("lfm3".to_owned()))
                ),
                (
                    List::TopSafetensors,
                    1,
                    "Qwen/Qwen2.5",
                    ModelFormat::Safetensors,
                    Verdict::Usable
                ),
            ]
        );
        assert!(unread.is_empty());
        let first = &rows[0];
        assert_eq!(first.downloads, 1_000);
        assert_eq!(first.architecture.as_deref(), Some("qwen2"));
        assert_eq!(
            first.best.as_ref().map(|best| best.candidate.name()),
            Some("model-Q4_K_M.gguf")
        );
    }

    #[test]
    fn a_repository_whose_facts_cannot_be_read_is_left_out_and_named() {
        let (files, details) = gguf_repository("qwen2");
        let hub = FakeHub::default()
            .with("Qwen/Qwen-GGUF", files, details)
            .listing(ModelFormat::Gguf, &["Gone/Model-GGUF", "Qwen/Qwen-GGUF"])
            .listing(ModelFormat::Safetensors, &[]);

        let (rows, unread) = run(&hub, 200, &[]);

        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].rank, 2);
        assert_eq!(unread.len(), 1);
        assert_eq!(unread[0].repository.as_str(), "Gone/Model-GGUF");
        assert_eq!(unread[0].list, List::TopGguf);
        assert!(unread[0].error.contains("not found"));
    }

    #[test]
    fn a_list_of_the_most_downloaded_that_cannot_be_read_stops_the_census() {
        let gguf = engine(ModelFormat::Gguf, &["qwen2"]);
        let memory = FakeSystemMemory::unknown();
        let judges = Judges {
            gguf: &gguf,
            safetensors: &gguf,
            memory: &memory,
        };

        assert!(survey(&FakeHub::default(), &judges, 10, &[]).is_err());
    }

    #[test]
    fn a_watched_repository_is_judged_in_each_format_it_holds() {
        let (gguf_files, mut details) = gguf_repository("qwen2");
        details["config"] = safetensors_details(false, Some(CHATML))["config"].clone();
        details["safetensors"] = json!({ "parameters": { "BF16": 1 } });
        let mut files = safetensors_files(false);
        files.extend(gguf_files);
        let hub = FakeHub::default()
            .with("Qwen/Both", files, details)
            .with("Someone/Empty", vec![file("README.md", 1)], json!({}))
            .listing(ModelFormat::Gguf, &[])
            .listing(ModelFormat::Safetensors, &[]);
        let watchlist = [
            Watched {
                repository: RepositoryId::new("Qwen/Both").unwrap(),
                why: Some("Both formats.".to_owned()),
            },
            Watched {
                repository: RepositoryId::new("Someone/Empty").unwrap(),
                why: None,
            },
        ];

        let (rows, unread) = run(&hub, 200, &watchlist);

        assert_eq!(
            summary(&rows),
            [
                (
                    List::Watchlist,
                    1,
                    "Qwen/Both",
                    ModelFormat::Gguf,
                    Verdict::Usable
                ),
                (
                    List::Watchlist,
                    1,
                    "Qwen/Both",
                    ModelFormat::Safetensors,
                    Verdict::Usable
                ),
            ]
        );
        assert_eq!(rows[1].why.as_deref(), Some("Both formats."));
        assert_eq!(rows[1].downloads, 5);
        assert_eq!(unread.len(), 1);
        assert_eq!(unread[0].repository.as_str(), "Someone/Empty");
        assert_eq!(unread[0].list, List::Watchlist);
    }

    #[test]
    fn a_template_file_is_read_unless_the_repository_is_gated() {
        let hub = FakeHub::default()
            .with(
                "Open/Model",
                safetensors_files(true),
                safetensors_details(false, None),
            )
            .with(
                "Gated/Model",
                safetensors_files(true),
                safetensors_details(true, None),
            )
            .with_text("Open/Model", TEMPLATE_FILE, CHATML)
            .listing(ModelFormat::Gguf, &[])
            .listing(ModelFormat::Safetensors, &["Open/Model", "Gated/Model"]);

        let (rows, _) = run(&hub, 200, &[]);

        assert_eq!(rows[0].verdict(), Verdict::Usable);
        assert_eq!(rows[1].verdict(), Verdict::Unusable(Reason::Gated));
        assert_eq!(
            *hub.texts_asked.borrow(),
            [format!("Open/Model/{TEMPLATE_FILE}")]
        );
    }

    #[test]
    fn a_template_file_the_hub_does_not_give_is_not_known() {
        let hub = FakeHub::default()
            .with(
                "Open/Model",
                safetensors_files(true),
                safetensors_details(false, Some(CHATML)),
            )
            .listing(ModelFormat::Gguf, &[])
            .listing(ModelFormat::Safetensors, &["Open/Model"]);

        let (rows, _) = run(&hub, 200, &[]);

        assert_eq!(
            rows[0].verdict(),
            Verdict::NotJudged(vec![MissingFact::ChatTemplate])
        );
    }
}
