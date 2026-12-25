//! The census's round: each repository of the lists, its facts asked of
//! the hub, judged by the engine of each format.

use libria_application::ports::{EngineDescription, SystemMemory};
use libria_application::use_cases::{FileJudge, judge_repository};
use libria_domain::{
    Access, Candidate, ConversationMemory, FileHeader, Judgement, ModelFile, ModelFormat,
    ModelPackage, RemoteFile, RemotePackage, RepositoryFacts, RepositoryId,
};
use libria_hub::RepositoryDetails;
use serde::Deserialize;

use crate::census::{HeaderRead, List, Row, Unread};
use crate::error::CensusError;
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

    /// The details of `repository`.
    fn details(&self, repository: &RepositoryId) -> Result<Details, CensusError>;

    /// The header of `file`, a GGUF file, a few megabytes read at its
    /// start; `None` when it is longer than the app reads.
    fn header(&self, file: &RemoteFile) -> Result<Option<FileHeader>, CensusError>;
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

/// What the hub says of a repository when asked for it by name.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Details {
    /// How many times its files were downloaded, as the hub counts.
    #[serde(default)]
    pub downloads: u64,
    /// What it says of its models, as the catalogue reads it.
    #[serde(flatten)]
    pub models: RepositoryDetails,
}

/// How far a census goes.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Extent {
    /// How many of the most downloaded repositories of each format to
    /// judge.
    pub top: usize,
    /// Whether to read the header of each GGUF repository's best file.
    pub deep: bool,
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

/// Judges the `extent.top` most downloaded repositories of each format, then
/// those of `watchlist` in each format they hold, and gives each one's
/// row, and the repositories whose facts could not be read. Only a list
/// of the most downloaded that cannot be read stops the census.
pub(crate) fn survey(
    answers: &dyn Answers,
    judges: &Judges<'_>,
    extent: Extent,
    watchlist: &[Watched],
) -> Result<(Vec<Row>, Vec<Unread>), CensusError> {
    let mut rows = Vec::new();
    let mut unread = Vec::new();
    for (list, format) in [
        (List::TopGguf, ModelFormat::Gguf),
        (List::TopSafetensors, ModelFormat::Safetensors),
    ] {
        let listed = answers.most_downloaded(format, extent.top)?;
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
            match judge_in_formats(
                answers,
                judges,
                extent.deep,
                &entry.repository,
                &placing,
                &[format],
            ) {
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
        match judge_in_formats(
            answers,
            judges,
            extent.deep,
            &watched.repository,
            &placing,
            &formats,
        ) {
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

/// The row of `repository` in each of `formats` it holds a file of, its
/// best GGUF file judged by its header when the census is `deep`.
fn judge_in_formats(
    answers: &dyn Answers,
    judges: &Judges<'_>,
    deep: bool,
    repository: &RepositoryId,
    placing: &Placing,
    formats: &[ModelFormat],
) -> Result<Vec<Row>, CensusError> {
    let files = answers.files(repository)?;
    let details = answers.details(repository)?;
    let names: Vec<String> = files.iter().map(|file| file.name().to_owned()).collect();
    let facts = details.models.facts(&names);
    let candidates = Candidate::in_repository(&files);
    let mut rows = Vec::new();
    for &format in formats {
        // A repository of a list is judged in its format even without a
        // file of it: its row then says the files are missing.
        let held = candidates.iter().any(|found| found.format() == format);
        if formats.len() > 1 && !held {
            continue;
        }
        let mut found = judge_in(judges, &files, &candidates, &facts, format);
        if deep && !facts.gated {
            found = read_deeper(answers, judges, repository, &files, found)?;
        }
        rows.push(Row {
            list: placing.list,
            rank: placing.rank,
            repository: repository.clone(),
            downloads: placing.downloads.unwrap_or(details.downloads),
            format,
            architecture: found.architecture,
            gated: facts.gated,
            best: found.best,
            header: found.header,
            why: placing.why.clone(),
        });
    }
    Ok(rows)
}

/// What the census finds of a repository in one format.
struct Found {
    /// The architecture of its models, when it is known.
    architecture: Option<String>,
    /// The judgement of its best model, if it holds any.
    best: Option<Judgement>,
    /// What became of the header of that model's file.
    header: HeaderRead,
}

/// What `facts`, the hub's word alone, say of a repository in `format`,
/// among the `candidates` its `files` hold.
fn judge_in(
    judges: &Judges<'_>,
    files: &[ModelFile],
    candidates: &[Candidate],
    facts: &RepositoryFacts,
    format: ModelFormat,
) -> Found {
    let engine = match format {
        ModelFormat::Gguf => judges.gguf,
        ModelFormat::Safetensors => judges.safetensors,
    };
    let of_models = facts
        .of(format)
        .of_models_among(candidates, &engine.abilities());
    let judgements = judge_repository(
        engine,
        judges.memory,
        files,
        facts,
        // As for a user who gave no token: the census has none.
        Access::before_asking(facts.gated, false),
        // Not asked, one more request for each repository.
        ConversationMemory::default(),
    );
    Found {
        architecture: of_models.architecture,
        best: Judgement::best(&judgements).cloned(),
        header: HeaderRead::NotAsked,
    }
}

/// `found` once the header of the best model's file, of every part of a
/// split one, is read, as the app reads it before and during a download: its
/// word replaces the hub's. The same as `found` when the model has no such
/// header, or when its files alone already refuse it: a companion, a model
/// without all its files.
fn read_deeper(
    answers: &dyn Answers,
    judges: &Judges<'_>,
    repository: &RepositoryId,
    files: &[ModelFile],
    found: Found,
) -> Result<Found, CensusError> {
    let Some(best) = &found.best else {
        return Ok(found);
    };
    // The models that can be downloaded: neither companions nor models
    // without all their files are among them.
    let package = ModelPackage::in_repository(files)
        .into_iter()
        .filter(|package| package.format() == ModelFormat::Gguf)
        .find(|package| package.name() == best.candidate.name());
    let Some(package) = package else {
        return Ok(found);
    };
    let judge = FileJudge {
        engine: judges.gguf,
        memory: judges.memory,
    };
    let package = RemotePackage {
        repository: repository.clone(),
        package,
    };
    let mut architecture = None;
    let judged = judge.judge_package(&package, |file| {
        let header = answers.header(file)?;
        // The main file, read first, names it.
        if let Some(FileHeader::Read(facts)) = &header {
            architecture = architecture.take().or_else(|| facts.architecture.clone());
        }
        Ok::<_, CensusError>(header)
    })?;
    let Some(judged) = judged else {
        return Ok(Found {
            header: HeaderRead::TooLong,
            ..found
        });
    };
    Ok(Found {
        architecture,
        best: Some(Judgement {
            candidate: best.candidate.clone(),
            verdict: judged.verdict,
        }),
        header: HeaderRead::Read {
            hub_verdict: best.verdict.clone(),
        },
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

    use libria_application::fakes::{FakeEngineDescription, FakeSystemMemory, gguf_chat_header};
    use libria_domain::{
        AccessRefusal, CandidateForm, EngineAbilities, HeaderFacts, MissingFact, Reason, Sha256,
        Verdict,
    };
    use serde_json::{Value, json};

    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;
    const CHATML: &str =
        "{% for message in messages %}<|im_start|>{{ message.content }}{% endfor %}";

    /// A hub that knows the repositories a test gives it, and tells which
    /// headers were asked.
    #[derive(Default)]
    struct FakeHub {
        lists: HashMap<&'static str, Vec<Listed>>,
        files: HashMap<String, Vec<ModelFile>>,
        details: HashMap<String, Value>,
        headers: HashMap<String, Option<FileHeader>>,
        headers_asked: RefCell<Vec<String>>,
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
    }

    impl FakeHub {
        /// The hub whose repository `id` has `header` in its file `name`;
        /// `None` for one too long to read.
        fn with_header(mut self, id: &str, name: &str, header: Option<FileHeader>) -> Self {
            self.headers.insert(format!("{id}/{name}"), header);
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

        fn details(&self, repository: &RepositoryId) -> Result<Details, CensusError> {
            let details = self
                .details
                .get(repository.as_str())
                .cloned()
                .ok_or_else(|| not_found(repository))?;
            Ok(serde_json::from_value(details).unwrap())
        }

        fn header(&self, file: &RemoteFile) -> Result<Option<FileHeader>, CensusError> {
            let place = format!("{}/{}", file.repository.as_str(), file.file.name());
            self.headers_asked.borrow_mut().push(place.clone());
            self.headers
                .get(&place)
                .cloned()
                .ok_or_else(|| not_found(&file.repository))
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
            tensor_type_numbers: vec![0, 12],
            format,
            engine: "fake".to_owned(),
            chat_architectures: architectures
                .iter()
                .map(|name| (*name).to_owned())
                .collect(),
            not_chat_architectures: Vec::new(),
            network_classes: Vec::new(),
            tensor_types: vec!["BF16".to_owned(), "Q4_K".to_owned()],
            quantization_methods: Vec::new(),
            loaded_number_bytes: None,
            loaded_number_bytes_of: Vec::new(),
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
            files.push(file("chat_template.jinja", 2_000));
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
        run_to(hub, Extent { top, deep: false }, watchlist)
    }

    fn run_deep(hub: &FakeHub) -> (Vec<Row>, Vec<Unread>) {
        let extent = Extent {
            top: 200,
            deep: true,
        };
        run_to(hub, extent, &[])
    }

    fn run_to(hub: &FakeHub, extent: Extent, watchlist: &[Watched]) -> (Vec<Row>, Vec<Unread>) {
        let gguf = engine(ModelFormat::Gguf, &["qwen2", "llama"]);
        let safetensors = engine(ModelFormat::Safetensors, &["qwen2"]);
        let memory = FakeSystemMemory::with_available(16 * GIB);
        let judges = Judges {
            gguf: &gguf,
            safetensors: &safetensors,
            memory: &memory,
        };
        survey(hub, &judges, extent, watchlist).unwrap()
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

        let extent = Extent {
            top: 10,
            deep: false,
        };
        assert!(survey(&FakeHub::default(), &judges, extent, &[]).is_err());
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
    fn a_template_file_is_read_with_the_details_or_is_not_known() {
        let mut open = safetensors_details(false, None);
        open["config"]["chat_template_jinja"] = json!(CHATML);
        let hub = FakeHub::default()
            .with("Open/Model", safetensors_files(true), open)
            .with(
                "Gated/Model",
                safetensors_files(true),
                safetensors_details(true, None),
            )
            .with(
                "Odd/Model",
                safetensors_files(true),
                safetensors_details(false, Some(CHATML)),
            )
            .listing(ModelFormat::Gguf, &[])
            .listing(
                ModelFormat::Safetensors,
                &["Open/Model", "Gated/Model", "Odd/Model"],
            );

        let (rows, _) = run(&hub, 200, &[]);

        assert_eq!(rows[0].verdict(), Verdict::Usable);
        assert_eq!(
            rows[1].verdict(),
            Verdict::Unusable(Reason::AccessRefused(AccessRefusal::NoToken))
        );
        assert_eq!(
            rows[2].verdict(),
            Verdict::NotJudged(vec![MissingFact::ChatTemplate])
        );
    }

    #[test]
    fn a_repository_the_hub_counts_no_download_of_has_none() {
        let details: Details = serde_json::from_value(json!({ "gated": false })).unwrap();

        assert_eq!(details.downloads, 0);
    }
    /// A hub whose one GGUF repository says it is a "qwen2" model, and
    /// whose best file has `header`.
    fn hub_with_header(header: Option<FileHeader>) -> FakeHub {
        let (files, details) = gguf_repository("qwen2");
        FakeHub::default()
            .with("Qwen/Qwen-GGUF", files, details)
            .with_header("Qwen/Qwen-GGUF", "model-Q4_K_M.gguf", header)
            .listing(ModelFormat::Gguf, &["Qwen/Qwen-GGUF"])
            .listing(ModelFormat::Safetensors, &[])
    }

    #[test]
    fn a_deep_census_judges_the_best_file_by_its_header() {
        let hub = hub_with_header(Some(FileHeader::Read(HeaderFacts {
            architecture: Some("llama".to_owned()),
            tensor_types: vec![0, 142],
            ..gguf_chat_header()
        })));

        let (rows, unread) = run_deep(&hub);

        assert!(unread.is_empty());
        assert_eq!(
            rows[0].verdict(),
            Verdict::Unusable(Reason::UnknownTensorType("142".to_owned()))
        );
        assert_eq!(
            rows[0].header,
            HeaderRead::Read {
                hub_verdict: Verdict::Usable
            }
        );
        assert_eq!(rows[0].architecture.as_deref(), Some("llama"));
    }

    #[test]
    fn a_deep_census_reads_every_part_of_a_split_model() {
        let (_, mut details) = gguf_repository("qwen2");
        details["gguf"]["totalFileSize"] = json!(2 * GIB);
        let part = |tensor_type: u32| {
            Some(FileHeader::Read(HeaderFacts {
                form: CandidateForm::Incomplete,
                architecture: None,
                tensor_types: vec![tensor_type],
                chat_template: None,
                ..gguf_chat_header()
            }))
        };
        let names = [
            "model-00001-of-00003.gguf",
            "model-00002-of-00003.gguf",
            "model-00003-of-00003.gguf",
        ];
        let headers = [
            Some(FileHeader::Read(gguf_chat_header())),
            part(12),
            part(142),
        ];
        let files = names.map(|name| file(name, GIB)).to_vec();
        let hub = names.iter().zip(headers).fold(
            FakeHub::default()
                .with("Someone/Split-GGUF", files, details)
                .listing(ModelFormat::Gguf, &["Someone/Split-GGUF"])
                .listing(ModelFormat::Safetensors, &[]),
            |hub, (name, header)| hub.with_header("Someone/Split-GGUF", name, header),
        );

        let (rows, _) = run_deep(&hub);

        assert_eq!(
            rows[0].verdict(),
            Verdict::Unusable(Reason::UnknownTensorType("142".to_owned()))
        );
        // Its first part names it.
        assert_eq!(rows[0].architecture.as_deref(), Some("qwen2"));
        assert_eq!(hub.headers_asked.borrow().len(), 3);
    }

    #[test]
    fn a_header_judges_what_the_hub_does_not_describe() {
        let (files, mut details) = gguf_repository("qwen2");
        details["gguf"] = Value::Null;
        let hub = FakeHub::default()
            .with("Someone/Silent-GGUF", files, details)
            .with_header(
                "Someone/Silent-GGUF",
                "model-Q4_K_M.gguf",
                Some(FileHeader::Read(gguf_chat_header())),
            )
            .listing(ModelFormat::Gguf, &["Someone/Silent-GGUF"])
            .listing(ModelFormat::Safetensors, &[]);

        let (rows, _) = run_deep(&hub);

        assert_eq!(rows[0].verdict(), Verdict::Usable);
        assert_eq!(rows[0].architecture.as_deref(), Some("qwen2"));
    }

    #[test]
    fn a_header_too_long_to_read_leaves_the_hub_s_word() {
        let (rows, _) = run_deep(&hub_with_header(None));

        assert_eq!(rows[0].verdict(), Verdict::Usable);
        assert_eq!(rows[0].header, HeaderRead::TooLong);
        assert_eq!(rows[0].architecture.as_deref(), Some("qwen2"));
    }

    #[test]
    fn a_repository_whose_header_cannot_be_read_is_left_out_and_named() {
        let mut hub = hub_with_header(None);
        hub.headers.clear();

        let (rows, unread) = run_deep(&hub);

        assert!(rows.is_empty());
        assert_eq!(unread[0].repository.as_str(), "Qwen/Qwen-GGUF");
    }

    #[test]
    fn a_deep_census_reads_a_header_only_where_it_may_tell_something() {
        let (_, details) = gguf_repository("qwen2");
        let mut gated = details.clone();
        gated["gated"] = json!("auto");
        let hub = hub_with_header(Some(FileHeader::Read(gguf_chat_header())))
            .with(
                "Someone/Cut-GGUF",
                vec![
                    file("model-00001-of-00003.gguf", GIB),
                    file("model-00002-of-00003.gguf", GIB),
                ],
                details.clone(),
            )
            .with(
                "Someone/Projector-GGUF",
                vec![file("mmproj-F16.gguf", GIB)],
                details.clone(),
            )
            .with(
                "Someone/Gated-GGUF",
                vec![file("model-Q4_K_M.gguf", GIB)],
                gated,
            )
            .with(
                "Qwen/Qwen2.5",
                safetensors_files(false),
                safetensors_details(false, Some(CHATML)),
            )
            .listing(
                ModelFormat::Gguf,
                &[
                    "Qwen/Qwen-GGUF",
                    "Someone/Cut-GGUF",
                    "Someone/Projector-GGUF",
                    "Someone/Gated-GGUF",
                ],
            )
            .listing(ModelFormat::Safetensors, &["Qwen/Qwen2.5"]);

        let (rows, unread) = run_deep(&hub);

        assert_eq!((rows.len(), unread.len()), (5, 0));
        assert_eq!(
            *hub.headers_asked.borrow(),
            ["Qwen/Qwen-GGUF/model-Q4_K_M.gguf"]
        );
        assert!(
            rows[1..]
                .iter()
                .all(|row| row.header == HeaderRead::NotAsked)
        );
    }

    #[test]
    fn no_header_is_read_unless_asked_for() {
        let hub = hub_with_header(Some(FileHeader::Damaged));

        let (rows, _) = run(&hub, 200, &[]);

        assert_eq!(rows[0].verdict(), Verdict::Usable);
        assert!(hub.headers_asked.borrow().is_empty());
    }
}
