use std::time::Duration;

use futures::TryStreamExt;
use hf_hub::repository::ModelInfo;
use libria_application::ports::{CatalogError, ModelCatalog, Page, PageCursor, PageRequest};
use libria_domain::{ModelFile, RemoteModel, RepositoryId, Sha256};
use reqwest::header::{HeaderMap, LINK, RETRY_AFTER};
use serde::Deserialize;

use crate::client::HubClient;
use crate::failure::{Failure, describe};

/// The model catalogue of the Hugging Face hub: the repositories the hub
/// tags "gguf", and their GGUF files.
pub struct HubCatalog {
    client: HubClient,
}

impl HubCatalog {
    /// A catalogue that reads the hub through `client`.
    pub fn new(client: HubClient) -> Self {
        Self { client }
    }

    /// The address of `repository`'s page on the hub's site, where its
    /// publisher describes it and states its licence and terms.
    pub fn page_url(&self, repository: &RepositoryId) -> String {
        format!("{}/{}", self.client.endpoint(), repository.as_str())
    }

    /// The models of the hub's search, from its first result to the one
    /// at `limit`, most downloaded first.
    fn fetch_models(&self, text: &str, limit: usize) -> Result<Vec<ModelInfo>, Failure> {
        let search = (!text.is_empty()).then(|| text.to_owned());
        self.client.block_on(async {
            self.client
                .hub()
                .list_models()
                .maybe_search(search)
                // The hub tags "gguf" every repository holding a GGUF file.
                .filter("gguf")
                .sort("downloads")
                // Without it the hub does not say which repositories are
                // gated.
                .full(true)
                .limit(limit)
                .send()
                .map_err(|error| Failure::from_hf(&error))?
                .try_collect()
                .await
                .map_err(|error| Failure::from_hf(&error))
        })
    }
}

impl ModelCatalog for HubCatalog {
    /// `hf-hub` follows the hub's own page cursors itself and gives no way
    /// to ask for a page later, so a cursor here is the number of results
    /// already given, and each page asks the hub again from the start for
    /// that many results and the page's. A workaround: later pages cost
    /// more, and a repository can be given twice, or skipped, when the
    /// hub's order changes between two pages.
    fn search(&self, text: &str, page: &PageRequest) -> Result<Page<RemoteModel>, CatalogError> {
        let skipped = match &page.after {
            Some(cursor) => position_in(cursor)?,
            None => 0,
        };
        let end = skipped.saturating_add(page.size.get());
        // One more than the page, to know whether another page follows.
        let found = self.fetch_models(text, end.saturating_add(1))?;
        let next = (found.len() > end).then(|| PageCursor::new(end.to_string()));
        let items = found
            .into_iter()
            .take(end)
            .skip(skipped)
            .filter_map(remote_model)
            .collect();
        Ok(Page { items, next })
    }

    /// `hf-hub` 1.0.0 cannot give the SHA-256 the hub publishes for a file:
    /// its file listing reads the field under another name than the hub's,
    /// and its file metadata follows the redirect to the download server,
    /// whose checksum is another one. So the listing is asked of the hub
    /// directly, with the same HTTP client `hf-hub` uses.
    fn list_files(&self, repository: &RepositoryId) -> Result<Vec<ModelFile>, CatalogError> {
        let entries = self.client.block_on(self.fetch_tree(repository))?;
        Ok(entries.into_iter().filter_map(model_file).collect())
    }
}

impl HubCatalog {
    /// Every file and folder of `repository`, following the hub's pages.
    async fn fetch_tree(&self, repository: &RepositoryId) -> Result<Vec<TreeEntry>, Failure> {
        let mut url = tree_url(self.client.endpoint(), repository)?;
        let mut entries = Vec::new();
        loop {
            let response = self
                .client
                .http()
                .get(url.clone())
                .send()
                .await
                .map_err(|error| Failure::from_http(&error))?;
            let next = next_page(response.headers(), &url)?;
            let status = response.status();
            if !status.is_success() {
                return Err(failure_of(response).await);
            }
            let page: Vec<TreeEntry> = response
                .json()
                .await
                .map_err(|error| Failure::from_http(&error))?;
            entries.extend(page);
            match next {
                Some(next) => url = next,
                None => return Ok(entries),
            }
        }
    }
}

/// The address listing every file of `repository`, in its folders too.
fn tree_url(endpoint: &str, repository: &RepositoryId) -> Result<reqwest::Url, Failure> {
    let mut url = reqwest::Url::parse(endpoint).map_err(|error| Failure::Hub(error.to_string()))?;
    url.path_segments_mut()
        .map_err(|()| Failure::Hub(format!("{endpoint} cannot take a path")))?
        .extend(["api", "models"])
        .extend(repository.as_str().split('/'))
        .extend(["tree", "main"]);
    url.query_pairs_mut().append_pair("recursive", "true");
    Ok(url)
}

/// The address of the page after `current`, from the `Link` header the
/// hub sends when more entries follow. The header comes from the network:
/// an address on another site than `current`'s is refused, so that the
/// app never goes anywhere but the hub.
fn next_page(headers: &HeaderMap, current: &reqwest::Url) -> Result<Option<reqwest::Url>, Failure> {
    let Some(next) = link_to_next(headers) else {
        return Ok(None);
    };
    if next.origin() != current.origin() {
        return Err(Failure::Hub(format!(
            "the hub sent the next page to another site: {next}"
        )));
    }
    Ok(Some(next))
}

/// The `rel="next"` address of the `Link` header, if there is one.
fn link_to_next(headers: &HeaderMap) -> Option<reqwest::Url> {
    let link = headers.get(LINK)?.to_str().ok()?;
    link.split(',')
        .find(|part| part.contains("rel=\"next\""))
        .and_then(|part| {
            let start = part.find('<')? + 1;
            let end = part.find('>')?;
            reqwest::Url::parse(part.get(start..end)?).ok()
        })
}

/// What went wrong, from an answer that is not a success.
async fn failure_of(response: reqwest::Response) -> Failure {
    let status = response.status().as_u16();
    let headers = response.headers();
    let error_code = headers
        .get("x-error-code")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let retry_after = headers
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse().ok())
        .map(Duration::from_secs);
    let message = response
        .text()
        .await
        .unwrap_or_else(|error| describe(&error));
    Failure::from_status(status, error_code.as_deref(), retry_after, message)
}

/// One entry of the hub's file listing: a file or a folder.
#[derive(Debug, Deserialize)]
struct TreeEntry {
    #[serde(rename = "type")]
    kind: String,
    path: String,
    /// Set for files stored with Git LFS, as model files are.
    lfs: Option<LfsPointer>,
}

/// What the hub knows of a file stored with Git LFS.
#[derive(Debug, Deserialize)]
struct LfsPointer {
    /// The SHA-256 of the file's content.
    oid: String,
    /// The file's size, in bytes.
    size: u64,
}

/// The model file an entry of the listing stands for: a GGUF file whose
/// SHA-256 the hub publishes. A GGUF file stored in Git itself rather
/// than with LFS has none, so it is left out, like other files.
fn model_file(entry: TreeEntry) -> Option<ModelFile> {
    if entry.kind != "file" || !is_gguf(&entry.path) {
        return None;
    }
    let Some(lfs) = entry.lfs else {
        tracing::warn!(path = %entry.path, "GGUF file left out: the hub gives no SHA-256 for it");
        return None;
    };
    let file =
        Sha256::from_hex(&lfs.oid).and_then(|sha256| ModelFile::new(&entry.path, lfs.size, sha256));
    match file {
        Ok(file) => Some(file),
        Err(error) => {
            tracing::warn!(path = %entry.path, %error, "GGUF file left out");
            None
        }
    }
}

/// Whether `path` names a GGUF file, by its extension.
fn is_gguf(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("gguf"))
}

/// The position a cursor of this catalogue stands for.
fn position_in(cursor: &PageCursor) -> Result<usize, CatalogError> {
    cursor
        .as_str()
        .parse()
        .map_err(|_| CatalogError::Unavailable(format!("unknown cursor {:?}", cursor.as_str())))
}

/// The repository a search result stands for, or `None`, logged, when its
/// id is not "owner/name" (a few old repositories have no owner).
fn remote_model(info: ModelInfo) -> Option<RemoteModel> {
    let repository = match RepositoryId::new(&info.id) {
        Ok(repository) => repository,
        Err(error) => {
            tracing::warn!(id = %info.id, %error, "repository left out of the search");
            return None;
        }
    };
    let tags = info.tags.unwrap_or_default();
    Some(RemoteModel {
        repository,
        licence: licence_in(&tags),
        downloads: info.downloads.unwrap_or(0),
        gated: is_gated(info.gated.as_ref()),
    })
}

/// The licence the hub lists among a repository's tags ("license:mit").
fn licence_in(tags: &[String]) -> Option<String> {
    tags.iter()
        .find_map(|tag| tag.strip_prefix("license:"))
        .map(str::to_owned)
}

/// Whether the hub's `gated` field says users need approval: it is `false`,
/// or how access is granted ("auto", "manual").
fn is_gated(gated: Option<&serde_json::Value>) -> bool {
    match gated {
        Some(serde_json::Value::Bool(gated)) => *gated,
        Some(serde_json::Value::String(_)) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::HubOptions;

    #[test]
    fn a_repository_s_page_is_on_the_hub_s_site() {
        let options = HubOptions {
            endpoint: "https://huggingface.co/".to_owned(),
            ..HubOptions::default()
        };
        let catalog = HubCatalog::new(HubClient::new(&options).unwrap());
        let repository = RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct-GGUF").unwrap();

        assert_eq!(
            catalog.page_url(&repository),
            "https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF"
        );
    }

    #[test]
    fn the_licence_is_the_tag_that_names_one() {
        let tags = ["gguf", "license:apache-2.0", "region:us"].map(str::to_owned);

        assert_eq!(licence_in(&tags).as_deref(), Some("apache-2.0"));
        assert_eq!(licence_in(&["gguf".to_owned()]), None);
    }

    #[test]
    fn a_repository_is_gated_when_access_is_granted_some_way() {
        assert!(is_gated(Some(&json!("manual"))));
        assert!(is_gated(Some(&json!("auto"))));
        assert!(is_gated(Some(&json!(true))));
        assert!(!is_gated(Some(&json!(false))));
        assert!(!is_gated(None));
    }

    #[test]
    fn a_gguf_file_is_known_by_its_extension_whatever_its_case() {
        assert!(is_gguf("model-Q4_K_M.gguf"));
        assert!(is_gguf("Q5_K_M/model.GGUF"));
        assert!(!is_gguf("model.safetensors"));
        assert!(!is_gguf("gguf"));
    }

    /// The page of a listing being read, on example.com.
    fn current_page() -> reqwest::Url {
        reqwest::Url::parse("https://example.com/api/models/a/b/tree/main").unwrap()
    }

    fn link_header(value: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(LINK, value.parse().unwrap());
        headers
    }

    #[test]
    fn the_next_page_is_read_from_the_link_header() {
        let headers = link_header(
            "<https://example.com/prev>; rel=\"prev\", <https://example.com/next?cursor=x>; rel=\"next\"",
        );

        assert_eq!(
            next_page(&headers, &current_page()).map(|next| next.map(String::from)),
            Ok(Some("https://example.com/next?cursor=x".to_owned()))
        );
        assert_eq!(next_page(&HeaderMap::new(), &current_page()), Ok(None));
    }

    #[test]
    fn a_next_page_elsewhere_than_the_hub_is_refused() {
        for elsewhere in [
            "https://elsewhere.example/next",
            "http://example.com/next",
            "https://example.com:8443/next",
        ] {
            let headers = link_header(&format!("<{elsewhere}>; rel=\"next\""));

            assert!(
                matches!(next_page(&headers, &current_page()), Err(Failure::Hub(_))),
                "{elsewhere}"
            );
        }
    }
}
