//! The contract of [`DownloadList`]: what any implementation must do,
//! wherever it keeps the list. Each function is one rule; it takes a
//! fresh, empty list and fails loudly when the rule is broken. Run them
//! all with [`download_list_contract!`].
//!
//! That the list outlives the app is the implementation's own test: only
//! it knows how to close and open its storage again.
//!
//! [`download_list_contract!`]: crate::download_list_contract

// This module is test code that ships in the library, behind the
// `test-support` feature, so that other crates can run it. Clippy only
// treats `#[test]` functions as tests; here too, failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use libria_domain::{
    GitBlobSha1, ModelFile, ModelFormat, ModelPackage, RemotePackage, RepositoryId, Sha256,
};

use crate::ports::{DownloadList, SavedDownload};

/// Writes one `#[test]` per rule of the [`DownloadList`] contract, each
/// run on a fresh, empty list made by `$new_list`: a function or closure
/// that takes no argument and gives a [`DownloadList`]. Invoke it in a
/// test module of the crate that implements the port:
///
/// ```ignore
/// mod contract {
///     libria_application::download_list_contract!(MyList::new);
/// }
/// ```
// The rules are listed by name and each one calls the function of the same
// name in this module: every new rule must be added to this list.
#[macro_export]
macro_rules! download_list_contract {
    ($new_list:expr) => {
        $crate::download_list_contract!(@rules $new_list;
            a_new_list_holds_no_download,
            the_downloads_kept_come_back_in_order_with_all_they_carry,
            a_model_of_several_files_comes_back_with_each_file_in_order,
            keeping_downloads_replaces_those_kept_before,
            keeping_no_download_empties_the_list,
        );
    };
    (@rules $new_list:expr; $($rule:ident),+ $(,)?) => {
        $(
            #[test]
            fn $rule() {
                $crate::contract::download_list::$rule(($new_list)());
            }
        )+
    };
}

/// A download of the GGUF file `name`, in a folder of `repository`, of
/// `size_bytes` bytes, under `licence`.
fn download(repository: &str, name: &str, size_bytes: u64, licence: Option<&str>) -> SavedDownload {
    let file = ModelFile::new(
        name,
        size_bytes,
        Sha256::from_hex(&format!("{size_bytes:064x}")).unwrap(),
    )
    .unwrap();
    SavedDownload {
        package: RemotePackage {
            repository: RepositoryId::new(repository).unwrap(),
            package: ModelPackage::new(ModelFormat::Gguf, vec![file]).unwrap(),
        },
        licence: licence.map(str::to_owned),
    }
}

/// The download of a safetensors model whose weights are in two parts, its
/// small files checked by their Git blob id.
fn safetensors() -> SavedDownload {
    let blob = |byte: u8| GitBlobSha1::from_hex(&format!("{byte:02x}").repeat(20)).unwrap();
    let sha256 = |byte: u8| Sha256::from_hex(&format!("{byte:02x}").repeat(32)).unwrap();
    let files = vec![
        ModelFile::new("model.safetensors.index.json", 27_752, blob(1)).unwrap(),
        ModelFile::new("config.json", 663, blob(2)).unwrap(),
        ModelFile::new("tokenizer.json", 7_031_645, blob(3)).unwrap(),
        ModelFile::new("tokenizer_config.json", 7_305, blob(4)).unwrap(),
        ModelFile::new("model-00001-of-00002.safetensors", 3_945_441_440, sha256(5)).unwrap(),
        ModelFile::new("model-00002-of-00002.safetensors", 3_864_726_352, sha256(6)).unwrap(),
    ];
    SavedDownload {
        package: RemotePackage {
            repository: RepositoryId::new("Qwen/Qwen2.5-7B-Instruct").unwrap(),
            package: ModelPackage::new(ModelFormat::Safetensors, files).unwrap(),
        },
        licence: Some("apache-2.0".to_owned()),
    }
}

fn qwen() -> SavedDownload {
    download(
        "Qwen/Qwen2.5-0.5B-Instruct-GGUF",
        "qwen2.5-0.5b-instruct-q4_k_m.gguf",
        491_400_032,
        Some("apache-2.0"),
    )
}

/// A file in a folder of its repository, the size of a large model, from
/// a repository that declares no licence.
fn large() -> SavedDownload {
    download(
        "someone/Large-GGUF",
        "Q8_0/large-q8_0.gguf",
        70_000_000_000,
        None,
    )
}

fn llama() -> SavedDownload {
    download(
        "bartowski/Llama-3.2-1B-Instruct-GGUF",
        "Llama-3.2-1B-Instruct-Q4_K_M.gguf",
        807_694_464,
        Some("llama3.2"),
    )
}

/// Nothing is kept before anything is given.
pub fn a_new_list_holds_no_download(list: impl DownloadList) {
    assert_eq!(list.load(), Ok(vec![]));
}

/// The downloads kept come back in the order given, each with its
/// repository, format, file name, size, checksum and licence, or lack of
/// one.
pub fn the_downloads_kept_come_back_in_order_with_all_they_carry(mut list: impl DownloadList) {
    let downloads = [large(), qwen(), llama()];

    list.replace(&downloads).unwrap();

    assert_eq!(list.load(), Ok(downloads.to_vec()));
}

/// A model made of several files comes back with each of them, in order,
/// each with its own size and checksum of either kind.
pub fn a_model_of_several_files_comes_back_with_each_file_in_order(mut list: impl DownloadList) {
    let downloads = [qwen(), safetensors(), llama()];

    list.replace(&downloads).unwrap();

    assert_eq!(list.load(), Ok(downloads.to_vec()));
}

/// Keeping downloads forgets those kept before, even when the same files
/// come again, in another order.
pub fn keeping_downloads_replaces_those_kept_before(mut list: impl DownloadList) {
    list.replace(&[qwen(), large()]).unwrap();

    list.replace(&[llama(), qwen()]).unwrap();

    assert_eq!(list.load(), Ok(vec![llama(), qwen()]));
}

/// Keeping no download leaves none.
pub fn keeping_no_download_empties_the_list(mut list: impl DownloadList) {
    list.replace(&[qwen(), llama()]).unwrap();

    list.replace(&[]).unwrap();

    assert_eq!(list.load(), Ok(vec![]));
}
