//! The census's [`Answers`] from the Hugging Face hub: the lists and the
//! files through libria-hub's catalogue, as Discover reads them, the rest
//! asked of the hub's API directly, every answer kept in the cache.

use std::num::NonZeroUsize;
use std::time::Duration;

use libria_application::ApplicationError;
use libria_application::ports::{CatalogError, ModelCatalog, PageRequest};
use libria_application::use_cases::search_models;
use libria_domain::{
    Checksum, FileHeader, GitBlobSha1, ModelFile, ModelFormat, RemoteFile, RepositoryId, Sha256,
};
use libria_hub::{HubCatalog, HubClient, HubOptions, RepositoryDetails};
use reqwest::StatusCode;
use reqwest::blocking::{Client, Response};
use reqwest::header::RETRY_AFTER;
use serde::{Deserialize, Serialize};

use crate::cache::Cache;
use crate::error::CensusError;
use crate::kept_header;
use crate::survey::{Answers, Details, Listed};

/// The hub's address.
const ENDPOINT: &str = "https://huggingface.co";

/// What the census says it is in every request it makes itself: nothing
/// about who runs it.
const USER_AGENT: &str = concat!("libria-census/", env!("CARGO_PKG_VERSION"));

/// What the census asks of a repository besides what the catalogue reads.
const DOWNLOADS: &str = "downloads";

/// How many times a request is tried before the census gives up on it.
const TRIES: u32 = 6;

/// The hub, its answers kept in a cache.
pub(crate) struct Hub {
    catalog: HubCatalog,
    http: Client,
    cache: Cache,
}

impl Hub {
    /// The hub at huggingface.co, its answers kept in `cache`. Nothing is
    /// asked yet.
    pub(crate) fn new(cache: Cache) -> Result<Self, CensusError> {
        let client = HubClient::new(&HubOptions::default())
            .map_err(|error| CensusError::Hub(error.to_string()))?;
        let http = Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|error| CensusError::Hub(error.to_string()))?;
        Ok(Self {
            catalog: HubCatalog::new(client),
            http,
            cache,
        })
    }

    /// Discover's search in `format`, for its first `count` repositories,
    /// page after page.
    fn search(&self, format: ModelFormat, count: usize) -> Result<Vec<Listed>, CensusError> {
        let mut listed = Vec::new();
        let mut after = None;
        while let Some(size) = NonZeroUsize::new(count.saturating_sub(listed.len())) {
            let request = PageRequest {
                size,
                after: after.take(),
            };
            let page = retrying(|| {
                search_models(&self.catalog, "", Some(format), &request).map_err(catalog_error)
            })?;
            listed.extend(page.items.into_iter().map(|model| Listed {
                repository: model.repository,
                downloads: model.downloads,
            }));
            match page.next {
                Some(next) => after = Some(next),
                None => break,
            }
        }
        listed.truncate(count);
        Ok(listed)
    }

    /// The text at `url`, or `None` when the hub has none there or does
    /// not give it. A request refused for a while (too many requests, a
    /// server error, no answer) is tried again later.
    fn text_at(&self, url: &str) -> Result<Option<String>, CensusError> {
        let mut attempt = 1;
        loop {
            let failure = match self.http.get(url).send() {
                Ok(response) if response.status().is_success() => {
                    return response
                        .text()
                        .map(Some)
                        .map_err(|error| CensusError::Hub(format!("{url}: {error}")));
                }
                Ok(response) if gives_nothing(response.status()) => return Ok(None),
                Ok(response) if passing(response.status()) => Failure {
                    wait: wait_asked(&response),
                    message: response.status().to_string(),
                },
                Ok(response) => {
                    return Err(CensusError::Hub(format!("{url}: {}", response.status())));
                }
                Err(error) => Failure {
                    wait: None,
                    message: error.to_string(),
                },
            };
            if attempt == TRIES {
                return Err(CensusError::Hub(format!("{url}: {}", failure.message)));
            }
            wait(
                attempt,
                failure.wait,
                &format!("{url}: {}", failure.message),
            );
            attempt += 1;
        }
    }
}

/// A request that may pass if tried again.
struct Failure {
    /// How long the hub asked to wait, when it said.
    wait: Option<Duration>,
    message: String,
}

impl Answers for Hub {
    fn most_downloaded(
        &self,
        format: ModelFormat,
        count: usize,
    ) -> Result<Vec<Listed>, CensusError> {
        let name = format!("top-{}-{count}.json", format_code(format));
        let text = self.cache.get(&["lists", &name], || {
            let listed: Vec<KeptListed> = self
                .search(format, count)?
                .into_iter()
                .map(|listed| KeptListed {
                    id: listed.repository.as_str().to_owned(),
                    downloads: listed.downloads,
                })
                .collect();
            to_json(&listed).map(Some)
        })?;
        let kept: Vec<KeptListed> = from_json(text.as_deref(), &name)?;
        kept.into_iter()
            .map(|listed| {
                Ok(Listed {
                    repository: RepositoryId::new(&listed.id)
                        .map_err(|error| CensusError::Hub(format!("{}: {error}", listed.id)))?,
                    downloads: listed.downloads,
                })
            })
            .collect()
    }

    fn files(&self, repository: &RepositoryId) -> Result<Vec<ModelFile>, CensusError> {
        let folder = folder_of(repository);
        let text = self.cache.get(&[&folder, "files.json"], || {
            let files = retrying(|| self.catalog.list_files(repository))?;
            encode_files(&files).map(Some)
        })?;
        decode_files(text.as_deref().unwrap_or("[]"))
    }

    fn details(&self, repository: &RepositoryId) -> Result<Details, CensusError> {
        let folder = folder_of(repository);
        let text = self.cache.get(&[&folder, "details.json"], || {
            let expand: Vec<String> = RepositoryDetails::FIELDS
                .iter()
                .chain([&DOWNLOADS])
                .map(|field| format!("expand={field}"))
                .collect();
            let url = format!(
                "{ENDPOINT}/api/models/{}?{}",
                repository.as_str(),
                expand.join("&")
            );
            self.text_at(&url)?
                .ok_or_else(|| CensusError::Hub(format!("{} not found", repository.as_str())))
                .map(Some)
        })?;
        from_json(text.as_deref(), "details.json")
    }

    fn header(&self, file: &RemoteFile) -> Result<Option<FileHeader>, CensusError> {
        let folder = folder_of(&file.repository);
        let text = self.cache.get(&[&folder, &header_name(&file.file)], || {
            retrying(|| self.catalog.read_header(file))?
                .map(|header| kept_header::encode(&header))
                .transpose()
        })?;
        text.as_deref().map(kept_header::decode).transpose()
    }
}

/// A repository of a list, as kept.
#[derive(Serialize, Deserialize)]
struct KeptListed {
    id: String,
    downloads: u64,
}

/// A file of a repository, as kept: its checksum is a SHA-256 or a Git
/// blob id.
#[derive(Debug, Serialize, Deserialize)]
struct KeptFile {
    name: String,
    size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    git: Option<String>,
}

/// `files` as JSON, to keep.
fn encode_files(files: &[ModelFile]) -> Result<String, CensusError> {
    let kept: Vec<KeptFile> = files
        .iter()
        .map(|file| {
            let (sha256, git) = match file.checksum() {
                Checksum::Sha256(sha256) => (Some(sha256.as_hex().to_owned()), None),
                Checksum::GitBlobSha1(blob) => (None, Some(blob.as_hex().to_owned())),
            };
            KeptFile {
                name: file.name().to_owned(),
                size: file.size_bytes(),
                sha256,
                git,
            }
        })
        .collect();
    to_json(&kept)
}

/// The files kept as `text`.
fn decode_files(text: &str) -> Result<Vec<ModelFile>, CensusError> {
    let kept: Vec<KeptFile> = from_json(Some(text), "files.json")?;
    kept.into_iter()
        .map(|file| {
            let made = match (&file.sha256, &file.git) {
                (Some(sha256), _) => Sha256::from_hex(sha256)
                    .and_then(|sha256| ModelFile::new(&file.name, file.size, sha256)),
                (None, Some(git)) => GitBlobSha1::from_hex(git)
                    .and_then(|blob| ModelFile::new(&file.name, file.size, blob)),
                (None, None) => {
                    return Err(CensusError::Hub(format!("{} has no checksum", file.name)));
                }
            };
            made.map_err(|error| CensusError::Hub(format!("{}: {error}", file.name)))
        })
        .collect()
}

/// The cache folder of `repository`'s answers: one name, "owner--name",
/// as Hugging Face's own cache names it.
fn folder_of(repository: &RepositoryId) -> String {
    format!("{}--{}", repository.owner(), repository.name())
}

/// The name the header of `file` is kept under, in its repository's folder:
/// that of its content, so that a file changed since is asked for again.
fn header_name(file: &ModelFile) -> String {
    let content = match file.checksum() {
        Checksum::Sha256(sha256) => sha256.as_hex(),
        Checksum::GitBlobSha1(blob) => blob.as_hex(),
    };
    format!("header-{content}.json")
}

/// How a format is named in a file name.
fn format_code(format: ModelFormat) -> &'static str {
    match format {
        ModelFormat::Gguf => "gguf",
        ModelFormat::Safetensors => "safetensors",
    }
}

fn to_json(value: &impl Serialize) -> Result<String, CensusError> {
    serde_json::to_string(value).map_err(|error| CensusError::Hub(error.to_string()))
}

fn from_json<T: for<'de> Deserialize<'de>>(
    text: Option<&str>,
    what: &str,
) -> Result<T, CensusError> {
    let text = text.ok_or_else(|| CensusError::Hub(format!("{what} is kept empty")))?;
    serde_json::from_str(text).map_err(|error| CensusError::Hub(format!("{what}: {error}")))
}

/// Whether the hub answers `status` when it has nothing to give there: not
/// found, or kept for an account.
fn gives_nothing(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::NOT_FOUND | StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
    )
}

/// Whether the hub answers `status` for a while only: too many requests,
/// or a server error.
fn passing(status: StatusCode) -> bool {
    status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error()
}

/// How long the hub asked to wait before the next request, when it said.
fn wait_asked(response: &Response) -> Option<Duration> {
    response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse().ok())
        .map(Duration::from_secs)
}

/// How long to wait after failed attempt number `attempt`: what the hub
/// asked, or five seconds doubled at each attempt, two minutes at most.
fn wait_after(attempt: u32, asked: Option<Duration>) -> Duration {
    asked.unwrap_or_else(|| {
        let doubled = 5_u64.saturating_mul(1 << attempt.saturating_sub(1).min(10));
        Duration::from_secs(doubled.min(120))
    })
}

/// Waits before trying again what failed for `why`.
fn wait(attempt: u32, asked: Option<Duration>, why: &str) {
    let pause = wait_after(attempt, asked);
    tracing::warn!("{why}; trying again in {} s", pause.as_secs());
    std::thread::sleep(pause);
}

/// The answer of `ask`, a call to the catalogue, tried again later when
/// the catalogue refuses it for a while.
fn retrying<T>(mut ask: impl FnMut() -> Result<T, CatalogError>) -> Result<T, CensusError> {
    let mut attempt = 1;
    loop {
        let error = match ask() {
            Ok(answer) => return Ok(answer),
            Err(error) => error,
        };
        let asked = match &error {
            CatalogError::RateLimited { retry_after } => *retry_after,
            CatalogError::Offline | CatalogError::TimedOut => None,
            _ => return Err(CensusError::Hub(error.to_string())),
        };
        if attempt == TRIES {
            return Err(CensusError::Hub(error.to_string()));
        }
        wait(attempt, asked, &error.to_string());
        attempt += 1;
    }
}

/// The catalogue's error a use case met.
fn catalog_error(error: ApplicationError) -> CatalogError {
    match error {
        ApplicationError::Catalog(error) => error,
        other => CatalogError::Unavailable(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_kept_come_back_as_they_were() {
        let files = vec![
            ModelFile::new(
                "Q4_K_M/model-Q4_K_M.gguf",
                4_000_000_000,
                Sha256::from_hex(&"ab".repeat(32)).unwrap(),
            )
            .unwrap(),
            ModelFile::new(
                "config.json",
                659,
                GitBlobSha1::from_hex(&"cd".repeat(20)).unwrap(),
            )
            .unwrap(),
        ];

        let kept = encode_files(&files).unwrap();

        assert_eq!(decode_files(&kept).unwrap(), files);
    }

    #[test]
    fn a_file_kept_without_a_checksum_is_refused() {
        assert!(decode_files(r#"[{"name":"model.gguf","size":1}]"#).is_err());
    }

    #[test]
    fn a_header_is_kept_under_the_checksum_of_its_file() {
        let file = |digit: &str| {
            let sha256 = Sha256::from_hex(&digit.repeat(32)).unwrap();
            ModelFile::new("Q4_K_M/model-Q4_K_M.gguf", 4_000_000_000, sha256).unwrap()
        };

        assert_eq!(
            header_name(&file("ab")),
            format!("header-{}.json", "ab".repeat(32))
        );
        assert_ne!(header_name(&file("ab")), header_name(&file("cd")));
    }

    #[test]
    fn a_repository_s_answers_are_kept_in_a_folder_of_one_name() {
        let repository = RepositoryId::new("unsloth/Qwen3.8-27B-GGUF").unwrap();

        assert_eq!(folder_of(&repository), "unsloth--Qwen3.8-27B-GGUF");
    }

    #[test]
    fn the_wait_is_what_the_hub_asked_or_doubles_up_to_two_minutes() {
        assert_eq!(
            wait_after(1, Some(Duration::from_secs(42))),
            Duration::from_secs(42)
        );
        assert_eq!(wait_after(1, None), Duration::from_secs(5));
        assert_eq!(wait_after(2, None), Duration::from_secs(10));
        assert_eq!(wait_after(5, None), Duration::from_secs(80));
        assert_eq!(wait_after(6, None), Duration::from_secs(120));
        assert_eq!(wait_after(60, None), Duration::from_secs(120));
    }

    #[test]
    fn only_passing_failures_are_tried_again() {
        assert!(passing(StatusCode::TOO_MANY_REQUESTS));
        assert!(passing(StatusCode::BAD_GATEWAY));
        assert!(!passing(StatusCode::NOT_FOUND));
        assert!(gives_nothing(StatusCode::NOT_FOUND));
        assert!(gives_nothing(StatusCode::UNAUTHORIZED));
        assert!(!gives_nothing(StatusCode::TOO_MANY_REQUESTS));
    }

    #[test]
    fn a_rate_limit_is_waited_out_and_another_error_is_not() {
        let mut calls = 0;
        let answer = retrying(|| {
            calls += 1;
            if calls == 1 {
                Err(CatalogError::RateLimited {
                    retry_after: Some(Duration::ZERO),
                })
            } else {
                Ok(calls)
            }
        });
        let refused: Result<(), CensusError> = retrying(|| Err(CatalogError::RepositoryNotFound));

        assert_eq!(answer.unwrap(), 2);
        assert!(matches!(refused, Err(CensusError::Hub(_))));
    }
}
