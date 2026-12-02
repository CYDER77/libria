//! The contract of [`ModelCatalog`]: what any implementation must do,
//! whatever catalogue it reads. Each function is one rule; it takes a
//! catalogue holding the content the rule needs, made by the
//! implementation's own builder, and fails loudly when the rule is broken.
//! Run them all with [`model_catalog_contract!`].
//!
//! The content is what the catalogue lists through the port: models a
//! file can be loaded from, and those files. How a real catalogue hides
//! the others is its own business, tested in its own crate.
//!
//! [`model_catalog_contract!`]: crate::model_catalog_contract

// This module is test code that ships in the library, behind the
// `test-support` feature, so that other crates can run it. Clippy only
// treats `#[test]` functions as tests; here too, failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::num::NonZeroUsize;

use libria_domain::{ModelFile, RemoteModel, RepositoryId, Sha256};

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

/// One repository of a catalogue under contract, and the files a model
/// can be loaded from, in the order the catalogue lists them.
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
            the_files_of_a_repository_come_with_their_size_and_checksum,
            a_file_in_a_folder_is_listed_with_its_path,
            the_files_of_a_gated_repository_are_listed,
            listing_the_files_of_an_unknown_repository_is_not_found,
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

/// A public repository under the Apache licence, with one file.
fn repository(id: &str) -> CatalogRepository {
    CatalogRepository {
        model: RemoteModel {
            repository: repository_id(id),
            licence: Some("apache-2.0".to_owned()),
            downloads: 1_000,
            gated: false,
        },
        files: vec![file("model-Q4_K_M.gguf", 4_000, 0xab)],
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

    let page = catalog.search("", &first_page(10)).unwrap();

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

    let page = catalog.search("qwen2.5-3b", &first_page(10)).unwrap();

    assert_eq!(ids(&page), ["Qwen/Qwen2.5-3B-Instruct-GGUF"]);
}

/// A search that matches no repository gives an empty page, and no cursor
/// to a next one.
pub fn a_search_matching_nothing_gives_an_empty_last_page<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let catalog = new_catalog(six_repositories());

    let page = catalog.search("mixtral", &first_page(10)).unwrap();

    assert_eq!(page.items, []);
    assert_eq!(page.next, None);
}

/// A page never holds more repositories than asked, and gives a cursor
/// when more follow.
pub fn a_page_holds_at_most_the_requested_number_of_repositories<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let catalog = new_catalog(six_repositories());

    let page = catalog.search("", &first_page(2)).unwrap();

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
        let page = catalog.search("qwen", &request).unwrap();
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
    gated.model.gated = true;
    let mut unlicensed = repository("someone/Unlicensed-GGUF");
    unlicensed.model.licence = None;
    unlicensed.model.downloads = 0;
    let content = CatalogContent {
        repositories: vec![open, gated, unlicensed],
    };
    let catalog = new_catalog(content.clone());

    let page = catalog.search("", &first_page(10)).unwrap();

    assert_eq!(page.items, models(&content));
}

/// Listing a repository's files gives each one's name, size and SHA-256
/// (its quantization comes from the name), in the catalogue's order.
pub fn the_files_of_a_repository_come_with_their_size_and_checksum<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let mut qwen = repository("Qwen/Qwen2.5-0.5B-Instruct-GGUF");
    qwen.files = vec![
        file("qwen2.5-0.5b-instruct-q4_k_m.gguf", 491_400_032, 0x4a),
        file("qwen2.5-0.5b-instruct-q8_0.gguf", 675_710_816, 0x8b),
    ];
    let catalog = new_catalog(CatalogContent {
        repositories: vec![qwen.clone(), repository("unsloth/Qwen3-8B-GGUF")],
    });

    let files = catalog.list_files(&qwen.model.repository).unwrap();

    assert_eq!(files, qwen.files);
}

/// A file inside a folder of its repository is listed with its whole path,
/// as split models often are.
pub fn a_file_in_a_folder_is_listed_with_its_path<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let mut split = repository("unsloth/Qwen3-235B-A22B-GGUF");
    split.files = vec![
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
    ];
    let catalog = new_catalog(CatalogContent {
        repositories: vec![split.clone()],
    });

    let files = catalog.list_files(&split.model.repository).unwrap();

    assert_eq!(files, split.files);
}

/// A gated repository lists its files like any other: only downloading
/// them needs the publisher's approval.
pub fn the_files_of_a_gated_repository_are_listed<C: ModelCatalog>(
    new_catalog: &impl Fn(CatalogContent) -> C,
) {
    let mut gated = repository("meta-llama/Llama-3.2-1B-Instruct-GGUF");
    gated.model.gated = true;
    let catalog = new_catalog(CatalogContent {
        repositories: vec![gated.clone()],
    });

    let files = catalog.list_files(&gated.model.repository).unwrap();

    assert_eq!(files, gated.files);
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
