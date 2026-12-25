//! The contract of [`ModelCatalog`]: what any implementation must do,
//! whatever catalogue it reads. Each function is one rule; it takes a
//! catalogue holding the content the rule needs, made by the
//! implementation's own builder, and fails loudly when the rule is broken.
//! Run them all with [`model_catalog_contract!`].
//!
//! The content is what the catalogue lists through the port: repositories
//! holding a model in a format LibrIA loads, with the formats they offer,
//! and their files. How a real catalogue hides the others is its own
//! business, tested in its own crate.
//!
//! [`model_catalog_contract!`]: crate::model_catalog_contract

// This module is test code that ships in the library, behind the
// `test-support` feature, so that other crates can run it. Clippy only
// treats `#[test]` functions as tests; here too, failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::num::NonZeroUsize;

use libria_domain::{
    AccessRefusal, CatalogTemplate, ChatTemplate, FormatFacts, GitBlobSha1, ModelFile, ModelFormat,
    ModelPackage, RemoteFile, RemoteModel, RemotePackage, RepositoryFacts, RepositoryId, Sha256,
};

use crate::ports::{CatalogError, ModelCatalog, Page, PageRequest};

/// What a catalogue under contract holds: repositories, in the
/// catalogue's order, each with its files.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CatalogContent {
    /// The repositories, in the order a search lists them.
    pub repositories: Vec<CatalogRepository>,
}

/// One repository of a catalogue under contract, and its files, in the
/// order the catalogue lists them.
///
/// The fields are public because it is plain data: no rule links them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogRepository {
    /// The repository, as a search gives it.
    pub model: RemoteModel,
    /// Its files, as listing them gives them.
    pub files: Vec<ModelFile>,
}

/// Writes one `#[test]` per rule of the [`ModelCatalog`] contract, each
/// run on a catalogue made by `$new_catalog`: a function or closure that
/// takes a [`CatalogContent`] and gives a catalogue holding it. Invoke it
/// in a test module of the crate that implements the port:
///
/// ```ignore
/// mod contract {
///     libria_application::model_catalog_contract!(MyCatalog::holding);
/// }
/// ```
// The rules are listed by name and each one calls the function of the same
// name in this module: every new rule must be added to this list.
#[macro_export]
macro_rules! model_catalog_contract {
    ($new_catalog:expr) => {
        $crate::model_catalog_contract!(@rules $new_catalog;
            an_empty_search_lists_every_repository_in_order,
            a_search_lists_the_repositories_whose_name_contains_the_text_ignoring_case,
            a_search_matching_nothing_gives_an_empty_last_page,
            a_page_holds_at_most_the_requested_number_of_repositories,
            following_the_cursors_gives_every_repository_once_in_order,
            a_result_carries_its_licence_downloads_and_gated_status,
            a_result_carries_its_formats_and_architectures,
            a_search_for_one_format_lists_only_the_repositories_offering_it,
            a_search_for_any_format_lists_each_repository_once_in_order,
            following_the_cursors_of_any_format_gives_every_repository_once_in_order,
            the_files_of_a_repository_come_with_their_size_and_checksum,
            a_small_file_kept_in_git_comes_with_its_git_blob_id,
            a_file_in_a_folder_is_listed_with_its_path,
            a_repository_that_is_not_gated_is_open_to_the_user,
            a_gated_repository_is_refused_for_want_of_a_token,
            the_access_to_an_unknown_repository_is_not_found,
            listing_a_gated_repository_the_user_may_not_read_is_not_an_error,
            listing_the_files_of_an_unknown_repository_is_not_found,
            a_result_names_its_files_and_gives_what_is_known_of_its_models,
            the_facts_of_a_repository_are_those_its_search_gives,
            the_facts_of_an_unknown_repository_are_not_found,
            the_gguf_versions_of_a_model_are_those_said_to_be_made_from_it_in_order,
            a_model_without_a_gguf_version_has_none,
            the_header_of_a_file_of_an_unknown_repository_is_not_found,
            the_memory_of_a_model_of_an_unknown_repository_is_not_found,
        );
    };
    (@rules $new_catalog:expr; $($rule:ident),+ $(,)?) => {
        $(
            #[test]
            fn $rule() {
                $crate::contract::model_catalog::$rule(&($new_catalog));
            }
        )+
    };
}

fn repository_id(id: &str) -> RepositoryId {
    RepositoryId::new(id).unwrap()
}

fn sha256(byte: u8) -> Sha256 {
    Sha256::from_hex(&format!("{byte:02x}").repeat(32)).unwrap()
}

fn file(name: &str, size_bytes: u64, checksum_byte: u8) -> ModelFile {
    ModelFile::new(name, size_bytes, sha256(checksum_byte)).unwrap()
}

/// The same repository, holding `files`, which its search result names.
fn holding(mut repository: CatalogRepository, files: Vec<ModelFile>) -> CatalogRepository {
    repository.model.file_names = files.iter().map(|file| file.name().to_owned()).collect();
    repository.files = files;
    repository
}

/// What a catalogue says of a chat model of `architecture`.
fn chat_model(architecture: &str) -> FormatFacts {
    FormatFacts {
        architecture: Some(architecture.to_owned()),
        chat_template: CatalogTemplate::Present(
            ChatTemplate::new("{% for message in messages %}{{ message.content }}{% endfor %}")
                .with_special_tokens(Some("<s>"), Some("</s>")),
        ),
        ..FormatFacts::default()
    }
}

/// The same, as a catalogue reads it in a GGUF file of 4,000 bytes, which
/// it tells.
fn chat_model_in_gguf(architecture: &str) -> FormatFacts {
    FormatFacts {
        described_bytes: Some(4_000),
        ..chat_model(architecture)
    }
}

/// A public repository under the Apache licence, with one GGUF file of
/// the `qwen2` architecture.
fn repository(id: &str) -> CatalogRepository {
    let empty = CatalogRepository {
        model: RemoteModel {
            repository: repository_id(id),
            licence: Some("apache-2.0".to_owned()),
            downloads: 1_000,
            formats: vec![ModelFormat::Gguf],
            file_names: Vec::new(),
            facts: RepositoryFacts {
                gguf: chat_model_in_gguf("qwen2"),
                ..RepositoryFacts::default()
            },
        },
        files: Vec::new(),
    };
    holding(empty, vec![file("model-Q4_K_M.gguf", 4_000, 0xab)])
}

/// A public repository of a safetensors model of the `qwen2`
/// architecture, downloaded `downloads` times.
fn safetensors_repository(id: &str, downloads: u64) -> CatalogRepository {
    let mut repository = repository(id);
    repository.model.downloads = downloads;
    repository.model.formats = vec![ModelFormat::Safetensors];
    repository.model.facts = RepositoryFacts {
        safetensors: chat_model("qwen2"),
        ..RepositoryFacts::default()
    };
    holding(repository, vec![file("model.safetensors", 9_000, 0x5e)])
}

/// A GGUF repository downloaded `downloads` times.
fn gguf_repository(id: &str, downloads: u64) -> CatalogRepository {
    let mut repository = repository(id);
    repository.model.downloads = downloads;
    repository
}

/// Repositories of either format or both, the most downloaded first, as
/// catalogues list them: GGUF, safetensors, both, safetensors, GGUF.
fn mixed_repositories() -> CatalogContent {
    let mut both = safetensors_repository("Qwen/Qwen2.5-7B-Instruct", 800);
    both.model.formats = vec![ModelFormat::Gguf, ModelFormat::Safetensors];
    both.model.facts.gguf = chat_model_in_gguf("qwen2");
    let mut files = both.files.clone();
    files.push(file("qwen2.5-7b-instruct-q4_k_m.gguf", 4_000, 0x4b));
    let both = holding(both, files);
    let mut llama = gguf_repository("bartowski/Llama-3.2-3B-Instruct-GGUF", 600);
    llama.model.facts.gguf = chat_model_in_gguf("llama");
    CatalogContent {
        repositories: vec![
            gguf_repository("Qwen/Qwen2.5-0.5B-Instruct-GGUF", 1_000),
            safetensors_repository("Qwen/Qwen2.5-0.5B-Instruct", 900),
            both,
            safetensors_repository("Qwen/Qwen2.5-1.5B-Instruct", 700),
            llama,
        ],
    }
}

/// Five Qwen repositories and one Llama, in this order.
fn six_repositories() -> CatalogContent {
    CatalogContent {
        repositories: [
            "Qwen/Qwen2.5-0.5B-Instruct-GGUF",
            "Qwen/Qwen2.5-1.5B-Instruct-GGUF",
            "bartowski/Llama-3.2-3B-Instruct-GGUF",
            "Qwen/Qwen2.5-3B-Instruct-GGUF",
            "Qwen/Qwen2.5-7B-Instruct-GGUF",
            "unsloth/Qwen3-8B-GGUF",
        ]
        .into_iter()
        .map(repository)
        .collect(),
    }
}

fn models(content: &CatalogContent) -> Vec<RemoteModel> {
    content
        .repositories
        .iter()
        .map(|repository| repository.model.clone())
        .collect()
}

fn first_page(size: usize) -> PageRequest {
    PageRequest {
        size: NonZeroUsize::new(size).unwrap(),
        after: None,
    }
}

fn ids(page: &Page<RemoteModel>) -> Vec<&str> {
    page.items
        .iter()
        .map(|model| model.repository.as_str())
        .collect()
}

/// A search for nothing in particular lists every repository, in the
/// catalogue's order, on one page when it is large enough.
pub fn an_empty_search_lists_every_repository_in_order<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let content = six_repositories();
    let catalog = new_catalog(content.clone());

    let page = catalog.search("", None, &first_page(10)).unwrap();

    assert_eq!(page.items, models(&content));
    assert_eq!(page.next, None);
}

/// A search lists the repositories whose name contains the text, whatever
/// its case, and only those.
pub fn a_search_lists_the_repositories_whose_name_contains_the_text_ignoring_case<
    C: ModelCatalog,
>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let catalog = new_catalog(six_repositories());

    let page = catalog.search("qwen2.5-3b", None, &first_page(10)).unwrap();

    assert_eq!(ids(&page), ["Qwen/Qwen2.5-3B-Instruct-GGUF"]);
}

/// A search that matches no repository gives an empty page, and no cursor
/// to a next one.
pub fn a_search_matching_nothing_gives_an_empty_last_page<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let catalog = new_catalog(six_repositories());

    let page = catalog.search("mixtral", None, &first_page(10)).unwrap();

    assert_eq!(page.items, []);
    assert_eq!(page.next, None);
}

/// A page never holds more repositories than asked, and gives a cursor
/// when more follow.
pub fn a_page_holds_at_most_the_requested_number_of_repositories<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let catalog = new_catalog(six_repositories());

    let page = catalog.search("", None, &first_page(2)).unwrap();

    assert!(page.items.len() <= 2, "{} items", page.items.len());
    assert!(page.next.is_some());
}

/// Following the cursors from the first page gives every matching
/// repository once, in the catalogue's order, then a page without cursor.
pub fn following_the_cursors_gives_every_repository_once_in_order<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let catalog = new_catalog(six_repositories());
    let mut request = first_page(2);
    let mut listed = Vec::new();

    // More pages than six repositories can need, so a cursor that never
    // ends fails rather than loops.
    for _ in 0..10 {
        let page = catalog.search("qwen", None, &request).unwrap();
        listed.extend(ids(&page).into_iter().map(str::to_owned));
        match page.next {
            Some(cursor) => request.after = Some(cursor),
            None => break,
        }
    }

    assert_eq!(
        listed,
        [
            "Qwen/Qwen2.5-0.5B-Instruct-GGUF",
            "Qwen/Qwen2.5-1.5B-Instruct-GGUF",
            "Qwen/Qwen2.5-3B-Instruct-GGUF",
            "Qwen/Qwen2.5-7B-Instruct-GGUF",
            "unsloth/Qwen3-8B-GGUF",
        ]
    );
}

/// Each result says its licence (or that it has none), how many times it
/// was downloaded, and whether it is gated.
pub fn a_result_carries_its_licence_downloads_and_gated_status<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let open = repository("Qwen/Qwen2.5-0.5B-Instruct-GGUF");
    let mut gated = repository("meta-llama/Llama-3.2-1B-Instruct-GGUF");
    gated.model.licence = Some("llama3.2".to_owned());
    gated.model.downloads = 250_000;
    gated.model.facts.gated = true;
    let mut unlicensed = repository("someone/Unlicensed-GGUF");
    unlicensed.model.licence = None;
    unlicensed.model.downloads = 0;
    let content = CatalogContent {
        repositories: vec![open, gated, unlicensed],
    };
    let catalog = new_catalog(content.clone());

    let page = catalog.search("", None, &first_page(10)).unwrap();

    assert_eq!(page.items, models(&content));
}

/// Each result says which formats it offers, and the architecture of its
/// model in each of them: the one its GGUF files name, the one its
/// configuration names for its safetensors model.
pub fn a_result_carries_its_formats_and_architectures<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let content = mixed_repositories();
    let catalog = new_catalog(content.clone());

    let page = catalog.search("", None, &first_page(10)).unwrap();

    assert_eq!(page.items, models(&content));
}

/// A search for one format lists the repositories that offer it, those
/// offering both included, and no other, in the catalogue's order.
pub fn a_search_for_one_format_lists_only_the_repositories_offering_it<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let catalog = new_catalog(mixed_repositories());

    let gguf = catalog
        .search("", Some(ModelFormat::Gguf), &first_page(10))
        .unwrap();
    let safetensors = catalog
        .search("", Some(ModelFormat::Safetensors), &first_page(10))
        .unwrap();

    assert_eq!(
        ids(&gguf),
        [
            "Qwen/Qwen2.5-0.5B-Instruct-GGUF",
            "Qwen/Qwen2.5-7B-Instruct",
            "bartowski/Llama-3.2-3B-Instruct-GGUF",
        ]
    );
    assert_eq!(
        ids(&safetensors),
        [
            "Qwen/Qwen2.5-0.5B-Instruct",
            "Qwen/Qwen2.5-7B-Instruct",
            "Qwen/Qwen2.5-1.5B-Instruct",
        ]
    );
}

/// A search for any format lists every repository once, one offering
/// both formats included, in the catalogue's order.
pub fn a_search_for_any_format_lists_each_repository_once_in_order<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let content = mixed_repositories();
    let catalog = new_catalog(content.clone());

    let page = catalog.search("qwen", None, &first_page(10)).unwrap();

    assert_eq!(
        ids(&page),
        [
            "Qwen/Qwen2.5-0.5B-Instruct-GGUF",
            "Qwen/Qwen2.5-0.5B-Instruct",
            "Qwen/Qwen2.5-7B-Instruct",
            "Qwen/Qwen2.5-1.5B-Instruct",
        ]
    );
}

/// Following the cursors of a search for any format, a page at a time,
/// gives every repository once, in the catalogue's order.
pub fn following_the_cursors_of_any_format_gives_every_repository_once_in_order<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let content = mixed_repositories();
    let catalog = new_catalog(content.clone());
    let mut request = first_page(2);
    let mut listed = Vec::new();

    for _ in 0..10 {
        let page = catalog.search("", None, &request).unwrap();
        listed.extend(ids(&page).into_iter().map(str::to_owned));
        match page.next {
            Some(cursor) => request.after = Some(cursor),
            None => break,
        }
    }

    let expected: Vec<String> = models(&content)
        .iter()
        .map(|model| model.repository.as_str().to_owned())
        .collect();
    assert_eq!(listed, expected);
}

/// Listing a repository's files gives each one's name, size and SHA-256
/// (its quantization comes from the name), in the catalogue's order.
pub fn the_files_of_a_repository_come_with_their_size_and_checksum<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let qwen = holding(
        repository("Qwen/Qwen2.5-0.5B-Instruct-GGUF"),
        vec![
            file("qwen2.5-0.5b-instruct-q4_k_m.gguf", 491_400_032, 0x4a),
            file("qwen2.5-0.5b-instruct-q8_0.gguf", 675_710_816, 0x8b),
        ],
    );
    let catalog = new_catalog(CatalogContent {
        repositories: vec![qwen.clone(), repository("unsloth/Qwen3-8B-GGUF")],
    });

    let files = catalog.list_files(&qwen.model.repository).unwrap();

    assert_eq!(files, qwen.files);
}

/// A small file the catalogue keeps in Git rather than with Git LFS, such
/// as a safetensors model's configuration, is listed with its Git blob id
/// as its checksum, beside the weights and their SHA-256.
pub fn a_small_file_kept_in_git_comes_with_its_git_blob_id<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let blob = GitBlobSha1::from_hex("0dbb161213629a23f0fc00ef286e6b1e366d180f").unwrap();
    let qwen = holding(
        safetensors_repository("Qwen/Qwen2.5-0.5B-Instruct", 900),
        vec![
            ModelFile::new("config.json", 659, blob).unwrap(),
            file("model.safetensors", 988_097_824, 0xfd),
        ],
    );
    let catalog = new_catalog(CatalogContent {
        repositories: vec![qwen.clone()],
    });

    let files = catalog.list_files(&qwen.model.repository).unwrap();

    assert_eq!(files, qwen.files);
}

/// A file inside a folder of its repository is listed with its whole path,
/// as split models often are.
pub fn a_file_in_a_folder_is_listed_with_its_path<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let split = holding(
        repository("unsloth/Qwen3-235B-A22B-GGUF"),
        vec![
            file(
                "Q5_K_M/Qwen3-235B-A22B-Q5_K_M-00001-of-00002.gguf",
                49_000,
                0x01,
            ),
            file(
                "Q5_K_M/Qwen3-235B-A22B-Q5_K_M-00002-of-00002.gguf",
                12_000,
                0x02,
            ),
        ],
    );
    let catalog = new_catalog(CatalogContent {
        repositories: vec![split.clone()],
    });

    let files = catalog.list_files(&split.model.repository).unwrap();

    assert_eq!(files, split.files);
}

/// A gated repository, in a catalogue that knows no account of the user's.
fn gated_repository() -> CatalogRepository {
    let mut gated = repository("meta-llama/Llama-3.2-1B-Instruct-GGUF");
    gated.model.facts.gated = true;
    gated
}

/// Anyone may download the files of a repository that is not gated.
pub fn a_repository_that_is_not_gated_is_open_to_the_user<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let catalog = new_catalog(six_repositories());

    for repository in six_repositories().repositories {
        assert_eq!(catalog.check_access(&repository.model.repository), Ok(()));
    }
}

/// Without a token, no account can be let into a gated repository: the user
/// learns that a token is what they lack.
pub fn a_gated_repository_is_refused_for_want_of_a_token<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let gated = gated_repository();
    let catalog = new_catalog(CatalogContent {
        repositories: vec![gated.clone()],
    });

    assert_eq!(
        catalog.check_access(&gated.model.repository),
        Err(CatalogError::AccessRefused(AccessRefusal::NoToken))
    );
}

/// Asking about a repository the catalogue does not have is
/// [`CatalogError::RepositoryNotFound`], not a refusal.
pub fn the_access_to_an_unknown_repository_is_not_found<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let catalog = new_catalog(six_repositories());

    assert_eq!(
        catalog.check_access(&repository_id("nobody/Nothing-GGUF")),
        Err(CatalogError::RepositoryNotFound)
    );
}

/// Listing the files of a gated repository works for who may not download
/// them: the catalogue may leave out those whose checksum it hides.
pub fn listing_a_gated_repository_the_user_may_not_read_is_not_an_error<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let gated = gated_repository();
    let catalog = new_catalog(CatalogContent {
        repositories: vec![gated.clone()],
    });

    let files = catalog.list_files(&gated.model.repository).unwrap();

    assert!(files.iter().all(|file| gated.files.contains(file)));
}

/// Listing the files of a repository the catalogue does not have is
/// [`CatalogError::RepositoryNotFound`].
pub fn listing_the_files_of_an_unknown_repository_is_not_found<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let catalog = new_catalog(six_repositories());

    let result = catalog.list_files(&repository_id("nobody/No-Such-Model-GGUF"));

    assert_eq!(result, Err(CatalogError::RepositoryNotFound));
}

/// Repositories of which the catalogue knows more or less: everything, a
/// model without a chat template, or nothing but its files; and safetensors
/// models, one compressed by a method of its own, one of plain numbers.
fn repositories_known_differently() -> CatalogContent {
    let mut silent = repository("someone/Not-Read-GGUF");
    silent.model.facts.gguf = FormatFacts::default();
    let mut base = repository("someone/Base-Model-GGUF");
    base.model.facts.gguf.chat_template = CatalogTemplate::Absent;
    let mut compressed = safetensors_repository("Qwen/Qwen2.5-7B-Instruct-AWQ", 700);
    compressed.model.facts.quantized_from = Some(repository_id("Qwen/Qwen2.5-7B-Instruct"));
    compressed.model.facts.safetensors = FormatFacts {
        tensor_types: Some(vec!["F16".to_owned(), "I32".to_owned()]),
        quantization_method: Some("awq".to_owned()),
        ..chat_model("qwen2")
    };
    let mut wide = safetensors_repository("someone/Stored-In-F32", 600);
    wide.model.facts.safetensors = FormatFacts {
        network_class: Some("Qwen2ForCausalLM".to_owned()),
        tensor_types: Some(vec!["F32".to_owned()]),
        weight_count: Some(494_032_768),
        ..chat_model("qwen2")
    };
    CatalogContent {
        repositories: vec![
            repository("Qwen/Qwen2.5-7B-Instruct-GGUF"),
            silent,
            base,
            compressed,
            wide,
        ],
    }
}

/// Each result names the files of its repository and says what the
/// catalogue knows of its models, so that they can be judged without any
/// other request.
pub fn a_result_names_its_files_and_gives_what_is_known_of_its_models<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let content = repositories_known_differently();
    let catalog = new_catalog(content.clone());

    let page = catalog.search("", None, &first_page(10)).unwrap();

    assert_eq!(page.items, models(&content));
}

/// Asked about one repository, the catalogue says the same as in a search.
pub fn the_facts_of_a_repository_are_those_its_search_gives<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let content = repositories_known_differently();
    let catalog = new_catalog(content.clone());

    for model in models(&content) {
        assert_eq!(catalog.facts(&model.repository), Ok(model.facts));
    }
}

/// Asking for the facts of a repository the catalogue does not have is
/// [`CatalogError::RepositoryNotFound`].
pub fn the_facts_of_an_unknown_repository_are_not_found<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let catalog = new_catalog(six_repositories());

    let result = catalog.facts(&repository_id("nobody/No-Such-Model-GGUF"));

    assert_eq!(result, Err(CatalogError::RepositoryNotFound));
}

/// Qwen2.5 7B, two GGUF versions of it, one compressed in safetensors, and a
/// GGUF version of another model, the most downloaded first.
fn versions_of_one_model() -> CatalogContent {
    let made_from = |mut version: CatalogRepository, id: &str| {
        version.model.facts.quantized_from = Some(repository_id(id));
        version
    };
    let original = "Qwen/Qwen2.5-7B-Instruct";
    CatalogContent {
        repositories: vec![
            made_from(
                gguf_repository("Qwen/Qwen2.5-7B-Instruct-GGUF", 900),
                original,
            ),
            made_from(
                gguf_repository("bartowski/Llama-3.2-3B-Instruct-GGUF", 800),
                "meta-llama/Llama-3.2-3B-Instruct",
            ),
            safetensors_repository(original, 700),
            made_from(
                safetensors_repository("Qwen/Qwen2.5-7B-Instruct-AWQ", 600),
                original,
            ),
            made_from(
                gguf_repository("bartowski/Qwen2.5-7B-Instruct-GGUF", 500),
                original,
            ),
        ],
    }
}

/// The GGUF versions of a model are the repositories of GGUF files whose
/// publishers say they hold a compressed version of it, as a search gives
/// them, in the catalogue's order, no more than asked.
pub fn the_gguf_versions_of_a_model_are_those_said_to_be_made_from_it_in_order<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let content = versions_of_one_model();
    let catalog = new_catalog(content.clone());
    let original = repository_id("Qwen/Qwen2.5-7B-Instruct");
    let first_versions = |most: usize| {
        catalog
            .gguf_versions(&original, NonZeroUsize::new(most).unwrap())
            .unwrap()
    };

    let all = models(&content);
    assert_eq!(first_versions(5), [all[0].clone(), all[4].clone()]);
    assert_eq!(first_versions(1), [all[0].clone()]);
}

/// A model no one says to have made a GGUF version of has none, and neither
/// has one the catalogue does not know: it is no error.
pub fn a_model_without_a_gguf_version_has_none<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let catalog = new_catalog(versions_of_one_model());

    for id in ["Qwen/Qwen2.5-7B-Instruct-AWQ", "nobody/No-Such-Model"] {
        let versions = catalog.gguf_versions(&repository_id(id), NonZeroUsize::MIN);

        assert_eq!(versions, Ok(Vec::new()), "{id}");
    }
}

/// So is asking what a conversation takes in a model of such a repository.
pub fn the_memory_of_a_model_of_an_unknown_repository_is_not_found<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let catalog = new_catalog(six_repositories());
    let files = [file("model-Q4_K_M.gguf", 4_000, 0xab)];

    for package in ModelPackage::in_repository(&files) {
        let result = catalog.conversation_memory(&RemotePackage {
            repository: repository_id("nobody/No-Such-Model-GGUF"),
            package,
        });

        assert_eq!(result, Err(CatalogError::RepositoryNotFound));
    }
}

/// So is reading the header of a file of such a repository.
pub fn the_header_of_a_file_of_an_unknown_repository_is_not_found<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let catalog = new_catalog(six_repositories());

    let result = catalog.read_header(&RemoteFile {
        repository: repository_id("nobody/No-Such-Model-GGUF"),
        file: file("model-Q4_K_M.gguf", 4_000, 0xab),
    });

    assert_eq!(result, Err(CatalogError::RepositoryNotFound));
}
