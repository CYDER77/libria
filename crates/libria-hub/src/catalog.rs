use std::time::Duration;

use futures::TryStreamExt;
use hf_hub::repository::ModelInfo;
use libria_application::ports::{CatalogError, ModelCatalog, Page, PageCursor, PageRequest};
use libria_domain::{GitBlobSha1, ModelFile, ModelFormat, RemoteModel, RepositoryId, Sha256};
use reqwest::header::{HeaderMap, LINK, RETRY_AFTER};
use serde::Deserialize;

use crate::client::HubClient;
use crate::failure::{Failure, describe};

/// The model catalogue of the Hugging Face hub: the repositories the hub
/// tags "gguf", those it tags "safetensors" and files under text
/// generation, and their files.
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

    /// The models of the hub's search for `format`, from its first result
    /// to the one at `limit`, most downloaded first.
    fn fetch_models(
        &self,
        text: &str,
        format: ModelFormat,
        limit: usize,
    ) -> Result<Vec<ModelInfo>, Failure> {
        let search = (!text.is_empty()).then(|| text.to_owned());
        // The hub tags "gguf" every repository holding a GGUF file, and
        // "safetensors" every one holding a safetensors file, which many
        // models other than text generation ones do.
        let (tag, pipeline_tag) = match format {
            ModelFormat::Gguf => (GGUF_TAG, None),
            ModelFormat::Safetensors => (SAFETENSORS_TAG, Some(TEXT_GENERATION)),
        };
        self.client.block_on(async {
            self.client
                .hub()
                .list_models()
                .maybe_search(search)
                .filter(tag)
                .maybe_pipeline_tag(pipeline_tag)
                .sort("downloads")
                // Without it the hub does not say which repositories are
                // gated.
                .full(true)
                // The configuration names the architecture.
                .fetch_config(true)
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
    ///
    /// The hub cannot search for one tag or another, so a search in any
    /// format asks it once per format and merges the two lists, most
    /// downloaded first; its cursor holds a position in each.
    fn search(
        &self,
        text: &str,
        format: Option<ModelFormat>,
        page: &PageRequest,
    ) -> Result<Page<RemoteModel>, CatalogError> {
        match format {
            Some(format) => self.search_one_format(text, format, page),
            None => self.search_any_format(text, page),
        }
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
    fn search_one_format(
        &self,
        text: &str,
        format: ModelFormat,
        page: &PageRequest,
    ) -> Result<Page<RemoteModel>, CatalogError> {
        let skipped = match &page.after {
            Some(cursor) => position_in(cursor)?,
            None => 0,
        };
        let end = skipped.saturating_add(page.size.get());
        // One more than the page, to know whether another page follows.
        let found = self.fetch_models(text, format, end.saturating_add(1))?;
        let next = (found.len() > end).then(|| PageCursor::new(end.to_string()));
        let items = found
            .into_iter()
            .take(end)
            .skip(skipped)
            .filter_map(remote_model)
            .collect();
        Ok(Page { items, next })
    }

    fn search_any_format(
        &self,
        text: &str,
        page: &PageRequest,
    ) -> Result<Page<RemoteModel>, CatalogError> {
        let (gguf_at, safetensors_at) = match &page.after {
            Some(cursor) => positions_in(cursor)?,
            None => (0, 0),
        };
        let size = page.size.get();
        // One more than the page, to know whether another page follows; and
        // for safetensors, room for repositories it skips, as the GGUF list
        // gives them.
        let gguf_limit = gguf_at.saturating_add(size).saturating_add(1);
        let safetensors_limit = safetensors_at
            .saturating_add(size.saturating_mul(2))
            .saturating_add(1);
        let gguf = self.fetch_models(text, ModelFormat::Gguf, gguf_limit)?;
        let safetensors = self.fetch_models(text, ModelFormat::Safetensors, safetensors_limit)?;
        let mut gguf = Listing::new(&gguf, gguf_at, gguf_limit);
        let mut safetensors = Listing::new(&safetensors, safetensors_at, safetensors_limit);
        let merged = merge(&mut gguf, &mut safetensors, size);
        let next = (gguf.may_hold_more() || safetensors.may_hold_more())
            .then(|| PageCursor::new(format!("{},{}", gguf.at, safetensors.at)));
        let items = merged
            .into_iter()
            .cloned()
            .filter_map(remote_model)
            .collect();
        Ok(Page { items, next })
    }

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
    /// The Git object id: for a file stored in Git itself, its blob id;
    /// for one stored with Git LFS, that of the pointer Git keeps for it.
    oid: Option<String>,
    /// The file's size, in bytes.
    #[serde(default)]
    size: u64,
    /// Set for files stored with Git LFS, as model weights are.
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

/// The file an entry of the listing stands for, with its checksum: the
/// SHA-256 the hub publishes for a file stored with Git LFS, the Git blob
/// id of one stored in Git itself. A folder is no file; a file whose
/// checksum the hub does not give right is left out.
fn model_file(entry: TreeEntry) -> Option<ModelFile> {
    if entry.kind != "file" {
        return None;
    }
    let file = match (entry.lfs, entry.oid) {
        (Some(lfs), _) => Sha256::from_hex(&lfs.oid)
            .and_then(|sha256| ModelFile::new(&entry.path, lfs.size, sha256)),
        (None, Some(oid)) => GitBlobSha1::from_hex(&oid)
            .and_then(|blob| ModelFile::new(&entry.path, entry.size, blob)),
        (None, None) => {
            tracing::warn!(path = %entry.path, "file left out: the hub gives no checksum for it");
            return None;
        }
    };
    match file {
        Ok(file) => Some(file),
        Err(error) => {
            tracing::warn!(path = %entry.path, %error, "file left out");
            None
        }
    }
}

/// The tag the hub gives every repository holding a GGUF file.
const GGUF_TAG: &str = "gguf";

/// The tag the hub gives every repository holding a safetensors file.
const SAFETENSORS_TAG: &str = "safetensors";

/// The task of the models LibrIA chats with, as the hub names it.
const TEXT_GENERATION: &str = "text-generation";

/// The results of one search of the hub, read from position `at` on.
struct Listing<'a> {
    models: &'a [ModelInfo],
    at: usize,
    /// Whether the hub gave every result there is: fewer than asked.
    whole: bool,
}

impl<'a> Listing<'a> {
    /// The `models` the hub gave when asked for at most `limit`, read from
    /// position `at` on.
    fn new(models: &'a [ModelInfo], at: usize, limit: usize) -> Self {
        Self {
            models,
            at,
            whole: models.len() < limit,
        }
    }

    /// The result at the reading position, if the hub gave it.
    fn current(&self) -> Option<&'a ModelInfo> {
        self.models.get(self.at)
    }

    /// Moves the reading position past the results that `skip` says the
    /// other list gives.
    fn skip_while(&mut self, skip: impl Fn(&ModelInfo) -> bool) {
        while self.current().is_some_and(&skip) {
            self.at += 1;
        }
    }

    /// Whether results may follow the reading position: the hub gave more,
    /// or was not asked for them all.
    fn may_hold_more(&self) -> bool {
        self.at < self.models.len() || !self.whole
    }
}

/// Merges the GGUF and safetensors results, most downloaded first, the
/// GGUF one first when downloaded as many times, into at most `size`
/// results, moving the two reading positions past those it gives. A
/// repository offering both formats is in both lists: it is given from the
/// GGUF one, and skipped in the other. The merge stops early when the
/// results of a list the hub did not give whole run out, since one it did
/// not give could come next: the next page asks for more.
fn merge<'a>(
    gguf: &mut Listing<'a>,
    safetensors: &mut Listing<'a>,
    size: usize,
) -> Vec<&'a ModelInfo> {
    let in_gguf_list = |model: &ModelInfo| has_tag(model, GGUF_TAG);
    let mut merged = Vec::with_capacity(size);
    while merged.len() < size {
        safetensors.skip_while(in_gguf_list);
        let take_gguf = match (gguf.current(), safetensors.current()) {
            (Some(first), Some(second)) => downloads(first) >= downloads(second),
            (Some(_), None) if safetensors.whole => true,
            (None, Some(_)) if gguf.whole => false,
            _ => break,
        };
        let listing = if take_gguf {
            &mut *gguf
        } else {
            &mut *safetensors
        };
        if let Some(model) = listing.current() {
            merged.push(model);
            listing.at += 1;
        }
    }
    // So that no empty page follows the last results.
    safetensors.skip_while(in_gguf_list);
    merged
}

fn downloads(model: &ModelInfo) -> u64 {
    model.downloads.unwrap_or(0)
}

/// Whether the hub gives `model` the tag `tag`.
fn has_tag(model: &ModelInfo, tag: &str) -> bool {
    model
        .tags
        .as_ref()
        .is_some_and(|tags| tags.iter().any(|t| t == tag))
}

/// The positions in each list a cursor of a search in any format stands
/// for: "GGUF position,safetensors position".
fn positions_in(cursor: &PageCursor) -> Result<(usize, usize), CatalogError> {
    let unknown = || CatalogError::Unavailable(format!("unknown cursor {:?}", cursor.as_str()));
    let (gguf, safetensors) = cursor.as_str().split_once(',').ok_or_else(unknown)?;
    Ok((
        gguf.parse().map_err(|_| unknown())?,
        safetensors.parse().map_err(|_| unknown())?,
    ))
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
    let formats = formats_of(&info);
    let architecture = architecture_in(info.config.as_ref());
    let tags = info.tags.unwrap_or_default();
    Some(RemoteModel {
        repository,
        licence: licence_in(&tags),
        downloads: info.downloads.unwrap_or(0),
        gated: is_gated(info.gated.as_ref()),
        formats,
        architecture,
    })
}

/// The formats a repository offers, as its search finds it: GGUF when the
/// hub tags it "gguf", safetensors when it tags it "safetensors" and files
/// it under text generation.
fn formats_of(info: &ModelInfo) -> Vec<ModelFormat> {
    let mut formats = Vec::new();
    if has_tag(info, GGUF_TAG) {
        formats.push(ModelFormat::Gguf);
    }
    if has_tag(info, SAFETENSORS_TAG) && info.pipeline_tag.as_deref() == Some(TEXT_GENERATION) {
        formats.push(ModelFormat::Safetensors);
    }
    formats
}

/// The architecture a repository's configuration names (`model_type`), if
/// the hub gave it.
fn architecture_in(config: Option<&serde_json::Value>) -> Option<String> {
    config?.get("model_type")?.as_str().map(str::to_owned)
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
    fn the_architecture_is_the_model_type_of_the_configuration() {
        let config = json!({ "model_type": "qwen2", "architectures": ["Qwen2ForCausalLM"] });

        assert_eq!(architecture_in(Some(&config)).as_deref(), Some("qwen2"));
        assert_eq!(architecture_in(Some(&json!({}))), None);
        assert_eq!(architecture_in(None), None);
    }

    /// A search result, with `tags`, downloaded `downloads` times.
    fn info(id: &str, downloads: u64, tags: &[&str]) -> ModelInfo {
        serde_json::from_value(json!({
            "id": id,
            "downloads": downloads,
            "tags": tags,
            "pipeline_tag": "text-generation",
        }))
        .unwrap()
    }

    fn ids(models: &[&ModelInfo]) -> Vec<String> {
        models.iter().map(|model| model.id.clone()).collect()
    }

    #[test]
    fn a_repository_offers_safetensors_only_for_text_generation() {
        let mut chat = info("a/chat", 1, &["safetensors", "gguf"]);
        let mut vision = info("a/vision", 1, &["safetensors"]);
        vision.pipeline_tag = Some("image-classification".to_owned());

        assert_eq!(
            formats_of(&chat),
            [ModelFormat::Gguf, ModelFormat::Safetensors]
        );
        assert_eq!(formats_of(&vision), []);
        chat.tags = None;
        assert_eq!(formats_of(&chat), []);
    }

    #[test]
    fn the_merge_gives_the_most_downloaded_first_and_each_repository_once() {
        let gguf = [
            info("a/1", 50, &["gguf"]),
            info("a/both", 30, &["gguf", "safetensors"]),
            info("a/4", 10, &["gguf"]),
        ];
        let safetensors = [
            info("b/2", 40, &["safetensors"]),
            info("a/both", 30, &["gguf", "safetensors"]),
            info("b/3", 20, &["safetensors"]),
        ];
        let mut first = Listing::new(&gguf, 0, 10);
        let mut second = Listing::new(&safetensors, 0, 10);

        let merged = merge(&mut first, &mut second, 10);

        assert_eq!(ids(&merged), ["a/1", "b/2", "a/both", "b/3", "a/4"]);
        assert!(!first.may_hold_more() && !second.may_hold_more());
    }

    #[test]
    fn the_merge_stops_at_the_page_size_and_its_positions_resume_it() {
        let gguf = [info("a/1", 50, &["gguf"]), info("a/3", 30, &["gguf"])];
        let safetensors = [info("b/2", 40, &["safetensors"])];
        let mut first = Listing::new(&gguf, 0, 10);
        let mut second = Listing::new(&safetensors, 0, 10);

        let page = merge(&mut first, &mut second, 2);
        let mut first = Listing::new(&gguf, first.at, 10);
        let mut second = Listing::new(&safetensors, second.at, 10);
        let rest = merge(&mut first, &mut second, 2);

        assert_eq!(ids(&page), ["a/1", "b/2"]);
        assert_eq!(ids(&rest), ["a/3"]);
    }

    #[test]
    fn the_merge_stops_where_a_list_not_given_whole_runs_out() {
        // Asked for 2, the hub gave 2 safetensors results: a third could be
        // downloaded more than the next GGUF one.
        let gguf = [info("a/1", 50, &["gguf"]), info("a/4", 10, &["gguf"])];
        let safetensors = [
            info("b/2", 40, &["safetensors"]),
            info("b/3", 20, &["safetensors"]),
        ];
        let mut first = Listing::new(&gguf, 0, 10);
        let mut second = Listing::new(&safetensors, 0, 2);

        let merged = merge(&mut first, &mut second, 10);

        assert_eq!(ids(&merged), ["a/1", "b/2", "b/3"]);
        assert!(second.may_hold_more());
        assert_eq!((first.at, second.at), (1, 2));
    }

    #[test]
    fn a_cursor_of_a_search_in_any_format_holds_two_positions() {
        assert_eq!(positions_in(&PageCursor::new("12,30")), Ok((12, 30)));
        for wrong in ["12", "12,", "a,b", "1,2,3"] {
            assert!(positions_in(&PageCursor::new(wrong)).is_err(), "{wrong}");
        }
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
