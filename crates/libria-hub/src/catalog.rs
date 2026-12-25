use std::num::NonZeroUsize;

use libria_application::ports::{CatalogError, ModelCatalog, Page, PageCursor, PageRequest};
use libria_domain::{
    AccessToken, ConversationMemory, FileHeader, GitBlobSha1, ModelFile, ModelFormat, RemoteFile,
    RemoteModel, RemotePackage, RepositoryFacts, RepositoryId, Sha256,
};
use reqwest::StatusCode;
use reqwest::header::{HeaderMap, LINK};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::client::HubClient;
use crate::config;
use crate::facts::RepositoryDetails;
use crate::failure::Failure;
use crate::header::{Start, read_start};

/// The model catalogue of the Hugging Face hub: the repositories the hub
/// tags "gguf" and files under a task that writes text, or under none;
/// those it tags "safetensors" and files under text generation; and their
/// files.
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

    /// The address of the first page of the hub's search for `text` in
    /// `format`, most downloaded first, `limit` results a page.
    fn search_url(
        &self,
        text: &str,
        format: ModelFormat,
        limit: usize,
    ) -> Result<reqwest::Url, Failure> {
        // The hub tags "gguf" every repository holding a GGUF file, and
        // "safetensors" every one holding a safetensors file, which many
        // models other than text generation ones do.
        let mut wanted = match format {
            ModelFormat::Gguf => vec![("filter", GGUF_TAG)],
            ModelFormat::Safetensors => vec![
                ("filter", SAFETENSORS_TAG),
                ("pipeline_tag", TEXT_GENERATION),
            ],
        };
        if !text.is_empty() {
            wanted.push(("search", text));
        }
        self.listing_url(&wanted, limit)
    }

    /// The address of the first page of the hub's list of the repositories
    /// that meet every condition of `wanted`, most downloaded first, `limit`
    /// results a page, each with the fields this catalogue reads.
    fn listing_url(&self, wanted: &[(&str, &str)], limit: usize) -> Result<reqwest::Url, Failure> {
        let mut url = hub_url(self.client.endpoint(), &["api", "models"])?;
        url.query_pairs_mut()
            .extend_pairs(wanted)
            .append_pair("sort", "downloads")
            .append_pair("limit", &limit.min(MOST_RESULTS_PER_PAGE).to_string())
            .extend_pairs(
                SEARCH_FIELDS
                    .iter()
                    .chain(&RepositoryDetails::FIELDS)
                    .map(|field| ("expand", field)),
            );
        Ok(url)
    }

    /// Reads the hub's next page of `listing`'s search into it.
    fn fetch_next(&self, listing: &mut Listing) -> Result<(), Failure> {
        let Some(url) = listing.next.take() else {
            return Ok(());
        };
        let (models, next) = self
            .client
            .block_on(self.fetch_page::<HubModel>(&url, None))?;
        // An empty page ends the search even if the hub links another, so
        // that a hub that misbehaves cannot keep it going.
        if !models.is_empty() {
            listing.next = next;
        }
        listing.models.extend(models);
        Ok(())
    }

    /// The entries of the page at `url` of one of the hub's listings, and
    /// the address of the next page when there is one.
    async fn fetch_page<T: DeserializeOwned>(
        &self,
        url: &reqwest::Url,
        token: Option<&AccessToken>,
    ) -> Result<(Vec<T>, Option<reqwest::Url>), Failure> {
        let response = self.client.get(url, None, token).await?;
        let next = next_page(response.headers(), url)?;
        let entries = response
            .json()
            .await
            .map_err(|error| Failure::from_http(&error))?;
        Ok((entries, next))
    }

    /// Every file and folder of `repository`, following the hub's pages.
    async fn fetch_tree(
        &self,
        repository: &RepositoryId,
        token: Option<AccessToken>,
    ) -> Result<Vec<TreeEntry>, Failure> {
        let mut url = Some(tree_url(self.client.endpoint(), repository)?);
        let mut entries = Vec::new();
        while let Some(current) = url {
            let (page, next) = self.fetch_page(&current, token.as_ref()).await?;
            entries.extend(page);
            url = next;
        }
        Ok(entries)
    }

    /// What the hub says of `repository`, and the names of its files.
    async fn fetch_details(&self, repository: &RepositoryId) -> Result<HubModel, Failure> {
        let mut segments = vec!["api", "models"];
        segments.extend(repository.as_str().split('/'));
        let mut url = hub_url(self.client.endpoint(), &segments)?;
        for field in ["siblings"].iter().chain(&RepositoryDetails::FIELDS) {
            url.query_pairs_mut().append_pair("expand", field);
        }
        self.client
            .get(&url, None, None)
            .await?
            .json()
            .await
            .map_err(|error| Failure::from_http(&error))
    }

    /// Adds to `prefix`, the first bytes of the file at `url`, those up to
    /// its byte `end`, excluded. A server that ignores the range asked sends
    /// the file from its start: it is not read further than `end` either.
    async fn fetch_up_to(
        &self,
        url: &reqwest::Url,
        prefix: &mut Vec<u8>,
        end: u64,
        token: Option<&AccessToken>,
    ) -> Result<(), Failure> {
        let range = format!("bytes={}-{}", prefix.len(), end.saturating_sub(1));
        let mut response = self.client.get(url, Some(&range), token).await?;
        if response.status() != StatusCode::PARTIAL_CONTENT {
            prefix.clear();
        }
        while (prefix.len() as u64) < end {
            let piece = response
                .chunk()
                .await
                .map_err(|error| Failure::from_http(&error))?;
            match piece {
                Some(piece) => prefix.extend_from_slice(&piece),
                None => {
                    return Err(Failure::Network(format!(
                        "the hub stopped after {} of the {end} bytes asked",
                        prefix.len()
                    )));
                }
            }
        }
        Ok(())
    }

    /// The header of the file at `url`, of `file_bytes` bytes, or `None`
    /// when it goes on past [`MOST_HEADER_BYTES`].
    async fn fetch_header(
        &self,
        url: &reqwest::Url,
        file_bytes: u64,
        token: Option<AccessToken>,
    ) -> Result<Option<FileHeader>, Failure> {
        let mut prefix = Vec::new();
        let mut end = FIRST_HEADER_BYTES.min(file_bytes);
        loop {
            self.fetch_up_to(url, &mut prefix, end, token.as_ref())
                .await?;
            match read_start(&prefix, file_bytes) {
                Start::Header(header) => return Ok(Some(*header)),
                Start::Longer(needed) if needed > MOST_HEADER_BYTES => return Ok(None),
                Start::Longer(needed) => {
                    // Something follows what is known to be needed: the next
                    // value, or the tensors.
                    end = needed
                        .saturating_add(FIRST_HEADER_BYTES)
                        .max(end.saturating_mul(2))
                        .min(MOST_HEADER_BYTES)
                        .min(file_bytes);
                }
            }
        }
    }
}

/// How much of a file is read at first to find its header: enough for most
/// models without a large vocabulary.
const FIRST_HEADER_BYTES: u64 = 1024 * 1024;

/// The most read of a file to find its header. The longest seen on the hub
/// on 2026-12-23 took 15.8 MB (Gemma 4); most chat models' take 5 to 13.
const MOST_HEADER_BYTES: u64 = 32 * 1024 * 1024;

/// How much of a GGUF file is read to find the sizes of its model, which
/// come before its vocabulary: within 10 kB in the files looked at, the
/// lists of the languages and datasets it names included.
const SIZES_BYTES: u64 = 64 * 1024;

/// The most read of a safetensors model's configuration, which takes a
/// kilobyte or two.
const MOST_CONFIG_BYTES: u64 = 1024 * 1024;

impl ModelCatalog for HubCatalog {
    /// The search is asked of the hub directly, with the same HTTP client
    /// `hf-hub` uses: `hf-hub` 1.0.0 cannot ask for the architecture of a
    /// repository's GGUF files (the hub's `expand` parameter), nor give a
    /// page of the hub at a time.
    ///
    /// A cursor here is a position in the hub's results, those left out
    /// counted: a page of this catalogue does not end where one of the
    /// hub's does, since some results are left out and a search in any
    /// format merges two lists. So each page asks the hub again from its
    /// first result, and follows the hub's pages until it is full. A
    /// workaround: later pages cost more, and a repository can be given
    /// twice, or skipped, when the hub's order changes between two pages.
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
    ///
    /// The hub lists a gated repository to anyone, but masks its SHA-256s
    /// for whoever may not read it: it is then asked again with the token.
    fn list_files(&self, repository: &RepositoryId) -> Result<Vec<ModelFile>, CatalogError> {
        let mut entries = self.client.block_on(self.fetch_tree(repository, None))?;
        if entries.iter().any(hides_its_checksum)
            && let Some(token) = self.client.token()
        {
            entries = self
                .client
                .block_on(self.fetch_tree(repository, Some(token)))?;
        }
        Ok(entries.into_iter().filter_map(model_file).collect())
    }

    /// Asked of the hub directly too, as the search is: the same fields,
    /// for one repository.
    fn facts(&self, repository: &RepositoryId) -> Result<RepositoryFacts, CatalogError> {
        let model = self.client.block_on(self.fetch_details(repository))?;
        Ok(model.details.facts(&model.file_names()))
    }

    /// The hub gives a derived model a tag naming the one it comes from, and
    /// how: its search finds it by that tag, as it does by "gguf". The pages
    /// of its site write the same `?other=…`, which its API ignores: it then
    /// lists every model.
    fn gguf_versions(
        &self,
        repository: &RepositoryId,
        most: NonZeroUsize,
    ) -> Result<Vec<RemoteModel>, CatalogError> {
        let made_from = format!("{QUANTIZED_FROM_TAG}{}", repository.as_str());
        let wanted = [("filter", GGUF_TAG), ("filter", made_from.as_str())];
        // One more than asked, as for a search: the list is then settled
        // without reading another page.
        let first = self.listing_url(&wanted, most.get().saturating_add(1))?;
        let mut listing = Listing::new(first, 0, writes_no_text);
        let found = merge(
            &mut listing,
            &mut Listing::empty(),
            most.get(),
            &mut |listing| self.fetch_next(listing),
        )?;
        Ok(found.into_iter().filter_map(remote_model).collect())
    }

    /// Asked of the address the hub's own Python client uses (`auth_check`).
    /// The hub's API reference does not list it, but it answers for every
    /// repository, without naming a file.
    fn check_access(&self, repository: &RepositoryId) -> Result<(), CatalogError> {
        let mut segments = vec!["api", "models"];
        segments.extend(repository.as_str().split('/'));
        segments.push("auth-check");
        let url = hub_url(self.client.endpoint(), &segments)?;
        self.client.ask(|token| {
            let url = &url;
            async move { self.client.get(url, None, token.as_ref()).await }
        })?;
        Ok(())
    }

    /// Asks for the first [`SIZES_BYTES`] bytes of a GGUF file, or for the
    /// configuration of a safetensors model.
    fn conversation_memory(
        &self,
        package: &RemotePackage,
    ) -> Result<ConversationMemory, CatalogError> {
        let format = package.package.format();
        let (name, most_bytes) = match format {
            ModelFormat::Gguf => (package.package.name(), SIZES_BYTES),
            ModelFormat::Safetensors => (config::FILE, MOST_CONFIG_BYTES),
        };
        let Some(file) = package.files().find(|file| file.file.name() == name) else {
            return Ok(ConversationMemory::default());
        };
        let url = file_url(self.client.endpoint(), &file)?;
        let end = file.file.size_bytes().min(most_bytes);
        let start = self.client.ask(|token| {
            let url = &url;
            async move {
                let mut start = Vec::new();
                self.fetch_up_to(url, &mut start, end, token.as_ref())
                    .await?;
                Ok(start)
            }
        })?;
        Ok(match format {
            ModelFormat::Gguf => libria_gguf::read_conversation(&start),
            ModelFormat::Safetensors => config::conversation_memory(&start),
        })
    }

    /// Reads the first mebibyte of the file, then twice as much, and so on
    /// until the header ends, asking each time only for the bytes missing
    /// (HTTP range requests). Gives up past [`MOST_HEADER_BYTES`], as soon
    /// as the bytes read tell the header is longer.
    fn read_header(&self, file: &RemoteFile) -> Result<Option<FileHeader>, CatalogError> {
        let url = file_url(self.client.endpoint(), file)?;
        let header = self
            .client
            .ask(|token| self.fetch_header(&url, file.file.size_bytes(), token))?;
        Ok(header)
    }
}

impl HubCatalog {
    fn search_one_format(
        &self,
        text: &str,
        format: ModelFormat,
        page: &PageRequest,
    ) -> Result<Page<RemoteModel>, CatalogError> {
        let at = match &page.after {
            Some(cursor) => position_in(cursor)?,
            None => 0,
        };
        let size = page.size.get();
        let left_out = match format {
            ModelFormat::Gguf => writes_no_text,
            // The hub gave only those filed under text generation.
            ModelFormat::Safetensors => nothing,
        };
        // One more than the page, to know whether another page follows.
        let first = self.search_url(text, format, at.saturating_add(size).saturating_add(1))?;
        let mut listing = Listing::new(first, at, left_out);
        let found = merge(&mut listing, &mut Listing::empty(), size, &mut |listing| {
            self.fetch_next(listing)
        })?;
        let next = listing
            .current()
            .is_some()
            .then(|| PageCursor::new(listing.at.to_string()));
        let items = found.into_iter().filter_map(remote_model).collect();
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
        let mut gguf = Listing::new(
            self.search_url(text, ModelFormat::Gguf, gguf_limit)?,
            gguf_at,
            writes_no_text,
        );
        // A repository offering both formats is in both lists: it is given
        // from the GGUF one.
        let mut safetensors = Listing::new(
            self.search_url(text, ModelFormat::Safetensors, safetensors_limit)?,
            safetensors_at,
            in_gguf_list,
        );
        let merged = merge(&mut gguf, &mut safetensors, size, &mut |listing| {
            self.fetch_next(listing)
        })?;
        let next = (gguf.current().is_some() || safetensors.current().is_some())
            .then(|| PageCursor::new(format!("{},{}", gguf.at, safetensors.at)));
        let items = merged.into_iter().filter_map(remote_model).collect();
        Ok(Page { items, next })
    }
}

/// The address of `segments` on the hub at `endpoint`.
pub(crate) fn hub_url(endpoint: &str, segments: &[&str]) -> Result<reqwest::Url, Failure> {
    let mut url = reqwest::Url::parse(endpoint).map_err(|error| Failure::Hub(error.to_string()))?;
    url.path_segments_mut()
        .map_err(|()| Failure::Hub(format!("{endpoint} cannot take a path")))?
        .extend(segments);
    Ok(url)
}

/// The address listing every file of `repository`, in its folders too.
fn tree_url(endpoint: &str, repository: &RepositoryId) -> Result<reqwest::Url, Failure> {
    let mut segments = vec!["api", "models"];
    segments.extend(repository.as_str().split('/'));
    segments.extend(["tree", "main"]);
    let mut url = hub_url(endpoint, &segments)?;
    url.query_pairs_mut().append_pair("recursive", "true");
    Ok(url)
}

/// The address `file` is downloaded from.
fn file_url(endpoint: &str, file: &RemoteFile) -> Result<reqwest::Url, Failure> {
    let mut segments: Vec<&str> = file.repository.as_str().split('/').collect();
    segments.extend(["resolve", "main"]);
    segments.extend(file.file.name().split('/'));
    hub_url(endpoint, &segments)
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

/// Whether the hub masked the checksum of `entry` with asterisks, as it does
/// for a gated repository's files.
fn hides_its_checksum(entry: &TreeEntry) -> bool {
    entry
        .lfs
        .as_ref()
        .is_some_and(|lfs| lfs.oid.starts_with('*'))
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

/// What the tag of a repository holding a compressed version of a model
/// starts with, before that model's id.
const QUANTIZED_FROM_TAG: &str = "base_model:quantized:";

/// The tag the hub gives every repository holding a safetensors file.
const SAFETENSORS_TAG: &str = "safetensors";

/// The task of the models LibrIA chats with, as the hub names it.
const TEXT_GENERATION: &str = "text-generation";

/// The tasks of the GGUF repositories a search keeps, besides those the
/// hub files under none, as it does many good chat models: writing text
/// from text, or from images and text, which chat models that also see
/// images are filed under.
const TEXT_TASKS: &[&str] = &[TEXT_GENERATION, "image-text-to-text"];

/// The fields of each repository a search asks the hub for, and reads,
/// besides those that tell its models' facts ([`RepositoryDetails::FIELDS`]).
const SEARCH_FIELDS: &[&str] = &[
    "downloads",
    "tags",
    "pipeline_tag",
    // The names of its files.
    "siblings",
];

/// The most results the hub gives in one page.
const MOST_RESULTS_PER_PAGE: usize = 1000;

/// A repository as the hub gives it: the fields this catalogue asks for
/// ([`SEARCH_FIELDS`] and [`RepositoryDetails::FIELDS`]).
#[derive(Debug, Clone, Deserialize)]
struct HubModel {
    id: String,
    downloads: Option<u64>,
    tags: Option<Vec<String>>,
    /// The task the hub files it under, if any.
    pipeline_tag: Option<String>,
    siblings: Option<Vec<Sibling>>,
    #[serde(flatten)]
    details: RepositoryDetails,
}

/// A file of a repository, as the hub names it beside the others.
#[derive(Debug, Clone, Deserialize)]
struct Sibling {
    /// Its path in the repository.
    rfilename: String,
}

impl HubModel {
    /// The names of its files; none when the hub did not give them.
    fn file_names(&self) -> Vec<String> {
        self.siblings
            .iter()
            .flatten()
            .map(|file| file.rfilename.clone())
            .collect()
    }
}

/// One search of the hub, read from position `at` on: the results the hub
/// gave so far, from its first, and the address of its next page when it
/// has more.
struct Listing {
    models: Vec<HubModel>,
    next: Option<reqwest::Url>,
    at: usize,
    /// The results the hub gives that this search leaves out.
    left_out: fn(&HubModel) -> bool,
}

impl Listing {
    /// A search not read yet, whose first page is at `first`, to be read
    /// from position `at` on, leaving out the results `left_out` says.
    fn new(first: reqwest::Url, at: usize, left_out: fn(&HubModel) -> bool) -> Self {
        Self {
            models: Vec::new(),
            next: Some(first),
            at,
            left_out,
        }
    }

    /// A search with no result: the other list of a search in one format.
    fn empty() -> Self {
        Self {
            models: Vec::new(),
            next: None,
            at: 0,
            left_out: nothing,
        }
    }

    /// The result at the reading position, if the hub gave it.
    fn current(&self) -> Option<&HubModel> {
        self.models.get(self.at)
    }

    /// Moves the reading position past the results the search leaves out.
    fn skip_left_out(&mut self) {
        while self.current().is_some_and(self.left_out) {
            self.at += 1;
        }
    }

    /// Whether the results the hub gave run out before the reading
    /// position, while it has more.
    fn needs_next_page(&self) -> bool {
        self.at >= self.models.len() && self.next.is_some()
    }
}

/// Reads the hub's next page of a listing into it.
type FetchNext<'a> = dyn FnMut(&mut Listing) -> Result<(), Failure> + 'a;

/// Merges the results of two lists, most downloaded first, the first
/// list's when downloaded as many times, into at most `size` results,
/// moving the reading positions past those it gives and those it leaves
/// out. When the results a list received run out, `fetch_next` reads its
/// next page from the hub. Each list ends on a result it keeps, or at its
/// end: so a list's current result says whether another page follows.
fn merge(
    first: &mut Listing,
    second: &mut Listing,
    size: usize,
    fetch_next: &mut FetchNext<'_>,
) -> Result<Vec<HubModel>, Failure> {
    let mut merged = Vec::with_capacity(size);
    loop {
        settle(first, fetch_next)?;
        settle(second, fetch_next)?;
        if merged.len() == size {
            return Ok(merged);
        }
        let listing = match (first.current(), second.current()) {
            (Some(one), Some(other)) if downloads(one) < downloads(other) => &mut *second,
            (Some(_), _) => &mut *first,
            (None, Some(_)) => &mut *second,
            (None, None) => return Ok(merged),
        };
        if let Some(model) = listing.current() {
            merged.push(model.clone());
            listing.at += 1;
        }
    }
}

/// Moves `listing` past the results it leaves out, reading the hub's next
/// pages with `fetch_next` until a result it keeps is at its reading
/// position, or the hub has no more.
fn settle(listing: &mut Listing, fetch_next: &mut FetchNext<'_>) -> Result<(), Failure> {
    loop {
        listing.skip_left_out();
        if !listing.needs_next_page() {
            return Ok(());
        }
        fetch_next(listing)?;
    }
}

/// Whether the hub files `model` under a task other than writing text:
/// speech, images, video, embeddings...
fn writes_no_text(model: &HubModel) -> bool {
    model
        .pipeline_tag
        .as_deref()
        .is_some_and(|task| !TEXT_TASKS.contains(&task))
}

/// Whether `model` is in the GGUF list of a search in any format.
fn in_gguf_list(model: &HubModel) -> bool {
    has_tag(model, GGUF_TAG)
}

/// Leaves out nothing.
fn nothing(_: &HubModel) -> bool {
    false
}

fn downloads(model: &HubModel) -> u64 {
    model.downloads.unwrap_or(0)
}

/// Whether the hub gives `model` the tag `tag`.
fn has_tag(model: &HubModel, tag: &str) -> bool {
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
fn remote_model(model: HubModel) -> Option<RemoteModel> {
    let repository = match RepositoryId::new(&model.id) {
        Ok(repository) => repository,
        Err(error) => {
            tracing::warn!(id = %model.id, %error, "repository left out of the search");
            return None;
        }
    };
    let file_names = model.file_names();
    Some(RemoteModel {
        repository,
        licence: licence_in(model.tags.as_deref().unwrap_or_default()),
        downloads: downloads(&model),
        formats: formats_of(&model),
        facts: model.details.facts(&file_names),
        file_names,
    })
}

/// The formats a repository offers, as its search finds it: GGUF when the
/// hub tags it "gguf", safetensors when it tags it "safetensors" and files
/// it under text generation.
fn formats_of(model: &HubModel) -> Vec<ModelFormat> {
    let mut formats = Vec::new();
    if has_tag(model, GGUF_TAG) {
        formats.push(ModelFormat::Gguf);
    }
    if has_tag(model, SAFETENSORS_TAG) && model.pipeline_tag.as_deref() == Some(TEXT_GENERATION) {
        formats.push(ModelFormat::Safetensors);
    }
    formats
}

/// The licence the hub lists among a repository's tags ("license:mit").
fn licence_in(tags: &[String]) -> Option<String> {
    tags.iter()
        .find_map(|tag| tag.strip_prefix("license:"))
        .map(str::to_owned)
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

    /// A search result, with `tags`, downloaded `downloads` times, filed
    /// under text generation.
    fn info(id: &str, downloads: u64, tags: &[&str]) -> HubModel {
        serde_json::from_value(json!({
            "id": id,
            "downloads": downloads,
            "tags": tags,
            "pipeline_tag": "text-generation",
        }))
        .unwrap()
    }

    fn filed_under(task: &str) -> HubModel {
        HubModel {
            pipeline_tag: Some(task.to_owned()),
            ..info("a/model", 1, &["gguf"])
        }
    }

    fn ids(models: &[HubModel]) -> Vec<String> {
        models.iter().map(|model| model.id.clone()).collect()
    }

    /// A listing holding every result of its search, read from the first.
    fn whole(models: &[HubModel], left_out: fn(&HubModel) -> bool) -> Listing {
        Listing {
            models: models.to_vec(),
            next: None,
            at: 0,
            left_out,
        }
    }

    /// Fails the test: every listing was given whole.
    fn no_page_to_fetch(_: &mut Listing) -> Result<(), Failure> {
        panic!("no listing has a next page")
    }

    #[test]
    fn a_search_result_is_read_with_only_its_id() {
        let model: HubModel = serde_json::from_value(json!({ "_id": "0", "id": "a/b" })).unwrap();

        assert_eq!(formats_of(&model), []);
        assert!(!writes_no_text(&model));
        assert_eq!(remote_model(model).map(|model| model.downloads), Some(0));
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
    fn a_repository_writes_text_when_filed_under_a_text_task_or_none() {
        let mut no_task = filed_under("text-generation");
        no_task.pipeline_tag = None;

        assert!(!writes_no_text(&filed_under("text-generation")));
        assert!(!writes_no_text(&filed_under("image-text-to-text")));
        assert!(!writes_no_text(&no_task));
        for task in [
            "text-to-speech",
            "automatic-speech-recognition",
            "text-to-image",
            "image-text-to-video",
            "feature-extraction",
            "any-to-any",
        ] {
            assert!(writes_no_text(&filed_under(task)), "{task}");
        }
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
        let mut first = whole(&gguf, nothing);
        let mut second = whole(&safetensors, in_gguf_list);

        let merged = merge(&mut first, &mut second, 10, &mut no_page_to_fetch).unwrap();

        assert_eq!(ids(&merged), ["a/1", "b/2", "a/both", "b/3", "a/4"]);
        assert!(first.current().is_none() && second.current().is_none());
    }

    #[test]
    fn the_merge_stops_at_the_page_size_and_its_positions_resume_it() {
        let gguf = [info("a/1", 50, &["gguf"]), info("a/3", 30, &["gguf"])];
        let safetensors = [info("b/2", 40, &["safetensors"])];
        let mut first = whole(&gguf, nothing);
        let mut second = whole(&safetensors, nothing);

        let page = merge(&mut first, &mut second, 2, &mut no_page_to_fetch).unwrap();
        let (gguf_at, safetensors_at) = (first.at, second.at);
        let mut first = Listing {
            at: gguf_at,
            ..whole(&gguf, nothing)
        };
        let mut second = Listing {
            at: safetensors_at,
            ..whole(&safetensors, nothing)
        };
        let rest = merge(&mut first, &mut second, 2, &mut no_page_to_fetch).unwrap();

        assert_eq!(ids(&page), ["a/1", "b/2"]);
        assert_eq!(ids(&rest), ["a/3"]);
    }

    #[test]
    fn the_merge_leaves_out_what_a_list_leaves_out_and_ends_on_a_result_it_keeps() {
        let gguf = [
            filed_under("text-to-speech"),
            info("a/1", 50, &["gguf"]),
            filed_under("text-to-image"),
        ];
        let mut first = whole(&gguf, writes_no_text);

        let merged = merge(&mut first, &mut Listing::empty(), 10, &mut no_page_to_fetch).unwrap();

        assert_eq!(ids(&merged), ["a/1"]);
        // The last result, left out, is behind it: no page follows.
        assert_eq!(first.at, 3);
        assert!(first.current().is_none());
    }

    #[test]
    fn the_merge_reads_the_next_page_of_a_list_whose_results_run_out() {
        // A third safetensors result could be downloaded more than the
        // next GGUF one: the merge reads the hub's next page to know.
        let gguf = [info("a/1", 50, &["gguf"]), info("a/4", 10, &["gguf"])];
        let safetensors = [
            info("b/2", 40, &["safetensors"]),
            info("b/3", 20, &["safetensors"]),
        ];
        let mut first = whole(&gguf, nothing);
        let mut second = Listing {
            next: Some(reqwest::Url::parse("https://example.com/api/models?cursor=x").unwrap()),
            ..whole(&safetensors, nothing)
        };
        let mut pages_read = 0;
        let mut fetch_next = |listing: &mut Listing| {
            pages_read += 1;
            listing.next = None;
            listing.models.push(info("b/5", 15, &["safetensors"]));
            Ok(())
        };

        let merged = merge(&mut first, &mut second, 10, &mut fetch_next).unwrap();

        assert_eq!(ids(&merged), ["a/1", "b/2", "b/3", "b/5", "a/4"]);
        assert_eq!(pages_read, 1);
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
