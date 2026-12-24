//! The contract of [`ModelLibrary`]: what any implementation must do,
//! wherever it keeps its list and whatever disk its files are on. Each
//! function is one rule; it takes a fresh, empty library, whose disk the
//! rule can reach through [`LibraryDisk`], and fails loudly when the rule
//! is broken. Run them all with [`model_library_contract!`].
//!
//! [`model_library_contract!`]: crate::model_library_contract

// This module is test code that ships in the library, behind the
// `test-support` feature, so that other crates can run it. Clippy only
// treats `#[test]` functions as tests; here too, failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use libria_domain::{
    CandidateForm, EngineAbilities, GitBlobSha1, HeaderFacts, LocalModel, ModelFile, ModelFormat,
    ModelPackage, Reason, RemotePackage, RepositoryId, Sha256, Timestamp,
};

use crate::fakes::{gguf_abilities, gguf_chat_header};
use crate::ports::{LibraryError, ModelLibrary};

/// What a library under contract lets the rules do with the disk it looks
/// at: put a file there, take a file or a folder away behind the
/// library's back, as the user could, and see whether one is there.
pub trait LibraryDisk {
    /// Writes a file holding `content` under `name`, which may include
    /// folders, made as needed, and gives its path. Writing a name again
    /// replaces the file.
    fn write_file(&mut self, name: &str, content: &[u8]) -> PathBuf;

    /// Writes a GGUF file of `size` bytes under `name`, as
    /// [`Self::write_file`] does, whose header says `header`, and gives its
    /// path. The rules ask for enough bytes for the header.
    fn write_gguf_file(&mut self, name: &str, header: &HeaderFacts, size: usize) -> PathBuf;

    /// Deletes the file at `path` without telling the library.
    fn delete_file(&mut self, path: &Path);

    /// Deletes the folder at `path`, and everything in it, without telling
    /// the library.
    fn delete_folder(&mut self, path: &Path);

    /// Whether a file is at `path`.
    fn file_exists(&self, path: &Path) -> bool;

    /// Whether a folder is at `path`.
    fn folder_exists(&self, path: &Path) -> bool;
}

/// Writes one `#[test]` per rule of the [`ModelLibrary`] contract, each run
/// on a fresh, empty library made by `$new_library`: a function or closure
/// that takes no argument and gives a [`ModelLibrary`] that is also a
/// [`LibraryDisk`]. Invoke it in a test module of the crate that implements
/// the port:
///
/// ```ignore
/// mod contract {
///     libria_application::model_library_contract!(MyLibrary::new);
/// }
/// ```
// The rules are listed by name and each one calls the function of the same
// name in this module: every new rule must be added to this list.
#[macro_export]
macro_rules! model_library_contract {
    ($new_library:expr) => {
        $crate::model_library_contract!(@rules $new_library;
            a_new_library_holds_no_model,
            an_added_model_is_listed_with_all_it_carries,
            models_are_listed_in_the_order_they_were_added,
            adding_a_model_at_the_path_of_another_replaces_it_in_place,
            an_imported_file_enters_the_library_where_it_is_with_its_size,
            a_file_imported_twice_is_in_the_library_once,
            importing_a_file_that_does_not_exist_is_not_found_and_adds_nothing,
            importing_a_file_that_is_not_gguf_is_unsupported_and_adds_nothing,
            importing_a_gguf_file_with_a_damaged_header_is_refused_as_damaged_and_adds_nothing,
            importing_a_gguf_file_that_cannot_chat_is_refused_with_the_reason,
            importing_the_first_part_of_a_split_model_takes_all_its_parts,
            importing_a_split_model_without_a_part_or_with_a_bad_one_is_refused,
            an_imported_safetensors_folder_enters_the_library_with_the_size_of_its_files,
            importing_a_folder_that_holds_no_safetensors_model_is_unsupported,
            removing_a_downloaded_model_deletes_its_file,
            removing_a_downloaded_split_model_deletes_every_part,
            removing_a_downloaded_safetensors_model_deletes_its_files_and_its_folder,
            removing_a_downloaded_safetensors_model_keeps_the_other_files_of_its_folder,
            removing_an_imported_model_keeps_the_user_s_file,
            removing_an_imported_folder_keeps_the_user_s_files,
            removing_a_model_leaves_the_others,
            removing_a_downloaded_model_whose_file_is_gone_is_not_an_error,
            removing_a_path_that_is_not_in_the_library_is_not_found,
            reconciling_marks_a_model_whose_file_was_deleted_as_missing,
            reconciling_finds_a_file_that_came_back,
            reconciling_marks_a_safetensors_model_whose_folder_is_gone_as_missing,
        );
    };
    (@rules $new_library:expr; $($rule:ident),+ $(,)?) => {
        $(
            #[test]
            fn $rule() {
                $crate::contract::model_library::$rule(($new_library)());
            }
        )+
    };
}

fn at(millis: i64) -> Timestamp {
    Timestamp::from_unix_millis(millis)
}

/// The content of a small file that starts like GGUF: its signature and
/// its version (3), then `size - 8` bytes that are no header.
fn gguf_content(size: usize) -> Vec<u8> {
    let mut content = b"GGUF\x03\x00\x00\x00".to_vec();
    content.resize(size.max(content.len()), 0x2a);
    content
}

/// A GGUF file of the catalogue, of `size_bytes` bytes.
fn remote_file(name: &str, size_bytes: u64) -> RemotePackage {
    let file = ModelFile::new(
        name,
        size_bytes,
        Sha256::from_hex(&"ab".repeat(32)).unwrap(),
    )
    .unwrap();
    RemotePackage {
        repository: RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct-GGUF").unwrap(),
        package: ModelPackage::new(ModelFormat::Gguf, vec![file]).unwrap(),
    }
}

/// The files of a small safetensors model: each one's name and content.
const SAFETENSORS_FILES: [(&str, &[u8]); 4] = [
    (
        "model.safetensors",
        b"weights, as many bytes as a model has",
    ),
    ("config.json", b"{\"model_type\": \"qwen2\"}"),
    ("tokenizer.json", b"{\"model\": {}}"),
    ("tokenizer_config.json", b"{}"),
];

/// The size of [`SAFETENSORS_FILES`], all together.
fn safetensors_size() -> u64 {
    SAFETENSORS_FILES
        .iter()
        .map(|(_, content)| content.len() as u64)
        .sum()
}

/// The safetensors model of [`SAFETENSORS_FILES`], as the catalogue lists
/// it.
fn safetensors_package() -> RemotePackage {
    let blob = GitBlobSha1::from_hex(&"cd".repeat(20)).unwrap();
    let files = SAFETENSORS_FILES
        .iter()
        .map(|(name, content)| ModelFile::new(name, content.len() as u64, blob.clone()).unwrap())
        .collect();
    RemotePackage {
        repository: RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct").unwrap(),
        package: ModelPackage::new(ModelFormat::Safetensors, files).unwrap(),
    }
}

/// Writes the files of [`SAFETENSORS_FILES`] in the folder `folder`, and
/// gives the folder's path.
fn write_safetensors_folder(library: &mut impl LibraryDisk, folder: &str) -> PathBuf {
    let mut written = PathBuf::new();
    for (name, content) in SAFETENSORS_FILES {
        written = library.write_file(&format!("{folder}/{name}"), content);
    }
    written.parent().unwrap().to_owned()
}

/// Writes a safetensors model's files in the folder `folder`, and adds
/// the folder to the library as a model downloaded from the catalogue.
fn download_safetensors(
    library: &mut (impl ModelLibrary + LibraryDisk),
    folder: &str,
) -> LocalModel {
    let path = write_safetensors_folder(library, folder);
    let model = LocalModel::downloaded(path, safetensors_package(), None, at(1_000)).unwrap();
    library.add(&model).unwrap();
    model
}

/// A model downloaded to `path` from a file of `size_bytes` bytes, under
/// the Apache licence, added at `added_at`.
fn downloaded_at(path: &Path, size_bytes: u64, added_at: i64) -> LocalModel {
    LocalModel::downloaded(
        path,
        remote_file("qwen2.5-0.5b-instruct-q4_k_m.gguf", size_bytes),
        Some("apache-2.0".to_owned()),
        at(added_at),
    )
    .unwrap()
}

/// Writes a GGUF file of 64 bytes under `name`, and adds it to the library
/// as a model downloaded from the catalogue.
fn download(library: &mut (impl ModelLibrary + LibraryDisk), name: &str) -> LocalModel {
    let path = library.write_file(name, &gguf_content(64));
    let model = downloaded_at(&path, 64, 1_000);
    library.add(&model).unwrap();
    model
}

/// Writes a chat model's GGUF file under `name`, and imports it.
fn import(library: &mut (impl ModelLibrary + LibraryDisk), name: &str) -> LocalModel {
    let path = library.write_gguf_file(name, &gguf_chat_header(), 1_000);
    library.import(&path, at(2_000), &gguf_abilities()).unwrap()
}

fn paths(library: &impl ModelLibrary) -> Vec<PathBuf> {
    library
        .list()
        .unwrap()
        .iter()
        .map(|model| model.path().to_owned())
        .collect()
}

/// A new library is empty.
pub fn a_new_library_holds_no_model(library: impl ModelLibrary + LibraryDisk) {
    assert_eq!(library.list(), Ok(vec![]));
}

/// An added model is listed as it was given: its path, format, size,
/// origin (repository, each file's name, size and checksum, and licence
/// for a download), the time it was added, and whether it is missing.
pub fn an_added_model_is_listed_with_all_it_carries(mut library: impl ModelLibrary + LibraryDisk) {
    let downloaded = downloaded_at(Path::new("/models/qwen.gguf"), 491_400_032, 1_000);
    let without_licence = LocalModel::downloaded(
        "/models/Q8_0/other.gguf",
        remote_file("Q8_0/other.gguf", 8_000),
        None,
        at(1_500),
    )
    .unwrap();
    let folder = LocalModel::downloaded(
        "/models/Qwen/Qwen2.5-0.5B-Instruct",
        safetensors_package(),
        Some("apache-2.0".to_owned()),
        at(1_700),
    )
    .unwrap();
    let mut imported =
        LocalModel::imported("/home/me/llama.gguf", 4_000, ModelFormat::Gguf, at(2_000)).unwrap();
    imported.set_missing(true);
    let imported_folder = LocalModel::imported(
        "/home/me/Qwen2.5-0.5B-Instruct",
        990_000_000,
        ModelFormat::Safetensors,
        at(2_500),
    )
    .unwrap();
    let models = [
        downloaded,
        without_licence,
        folder,
        imported,
        imported_folder,
    ];

    for model in &models {
        library.add(model).unwrap();
    }

    assert_eq!(library.list(), Ok(models.to_vec()));
}

/// The list keeps the order in which the models were added.
pub fn models_are_listed_in_the_order_they_were_added(
    mut library: impl ModelLibrary + LibraryDisk,
) {
    let names = ["/models/b.gguf", "/models/c.gguf", "/models/a.gguf"];
    for (path, added_at) in names.iter().zip([3_000, 1_000, 2_000]) {
        library
            .add(&downloaded_at(Path::new(path), 64, added_at))
            .unwrap();
    }

    assert_eq!(
        paths(&library),
        names.iter().map(PathBuf::from).collect::<Vec<_>>()
    );
}

/// Two models never share a path: adding one at the path of another
/// replaces that one, at its place in the list.
pub fn adding_a_model_at_the_path_of_another_replaces_it_in_place(
    mut library: impl ModelLibrary + LibraryDisk,
) {
    let first = downloaded_at(Path::new("/models/first.gguf"), 64, 1_000);
    let second = downloaded_at(Path::new("/models/second.gguf"), 64, 2_000);
    library.add(&first).unwrap();
    library.add(&second).unwrap();
    let replacement = downloaded_at(Path::new("/models/first.gguf"), 128, 3_000);

    library.add(&replacement).unwrap();

    assert_eq!(library.list(), Ok(vec![replacement, second]));
}

/// Importing a GGUF file adds it where it is, with its size on disk and
/// the time given, and leaves the file in place.
pub fn an_imported_file_enters_the_library_where_it_is_with_its_size(
    mut library: impl ModelLibrary + LibraryDisk,
) {
    let path = library.write_gguf_file("Downloads/llama.gguf", &gguf_chat_header(), 1_000);

    let model = library.import(&path, at(5_000), &gguf_abilities()).unwrap();

    assert_eq!(
        model,
        LocalModel::imported(path.clone(), 1_000, ModelFormat::Gguf, at(5_000)).unwrap()
    );
    assert_eq!(library.list(), Ok(vec![model]));
    assert!(library.file_exists(&path));
}

/// A file already in the library is not added twice, nor judged again:
/// importing it again gives its entry as it is, added at the first time.
pub fn a_file_imported_twice_is_in_the_library_once(mut library: impl ModelLibrary + LibraryDisk) {
    let path = library.write_gguf_file("llama.gguf", &gguf_chat_header(), 1_000);
    let first = library.import(&path, at(5_000), &gguf_abilities()).unwrap();

    let knowing_nothing = EngineAbilities {
        chat_architectures: Vec::new(),
        ..gguf_abilities()
    };
    let second = library.import(&path, at(6_000), &knowing_nothing).unwrap();

    assert_eq!(second, first);
    assert_eq!(library.list(), Ok(vec![first]));
}

/// Importing a path where no file is fails with
/// [`LibraryError::FileNotFound`], and adds nothing.
pub fn importing_a_file_that_does_not_exist_is_not_found_and_adds_nothing(
    mut library: impl ModelLibrary + LibraryDisk,
) {
    let path = library.write_file("gone.gguf", &gguf_content(100));
    library.delete_file(&path);

    assert_eq!(
        library.import(&path, at(5_000), &gguf_abilities()),
        Err(LibraryError::FileNotFound)
    );
    assert_eq!(library.list(), Ok(vec![]));
}

/// Importing a file that does not start like a GGUF file, whatever its
/// name says, fails with [`LibraryError::UnsupportedFormat`], adds
/// nothing, and leaves the file alone.
pub fn importing_a_file_that_is_not_gguf_is_unsupported_and_adds_nothing(
    mut library: impl ModelLibrary + LibraryDisk,
) {
    let contents: [&[u8]; 4] = [b"PK\x03\x04 a zip archive", b"gguf lower case", b"GG", b""];
    for (number, content) in contents.into_iter().enumerate() {
        let path = library.write_file(&format!("not-a-model-{number}.gguf"), content);

        assert_eq!(
            library.import(&path, at(5_000), &gguf_abilities()),
            Err(LibraryError::UnsupportedFormat),
            "{content:?}"
        );
        assert!(library.file_exists(&path));
    }
    assert_eq!(library.list(), Ok(vec![]));
}

/// Importing a file that starts like GGUF but whose header is cut or
/// damaged fails with [`LibraryError::Unusable`], as a damaged file, and
/// adds nothing.
pub fn importing_a_gguf_file_with_a_damaged_header_is_refused_as_damaged_and_adds_nothing(
    mut library: impl ModelLibrary + LibraryDisk,
) {
    let contents = [b"GGUF".to_vec(), gguf_content(8), gguf_content(1_000)];
    for (number, content) in contents.into_iter().enumerate() {
        let path = library.write_file(&format!("damaged-{number}.gguf"), &content);

        assert_eq!(
            library.import(&path, at(5_000), &gguf_abilities()),
            Err(LibraryError::Unusable(Reason::DamagedFile)),
            "{} bytes",
            content.len()
        );
    }
    assert_eq!(library.list(), Ok(vec![]));
}

/// Importing a GGUF file whose header proves that it cannot chat fails with
/// [`LibraryError::Unusable`] and the reason, adds nothing, and leaves the
/// file alone.
pub fn importing_a_gguf_file_that_cannot_chat_is_refused_with_the_reason(
    mut library: impl ModelLibrary + LibraryDisk,
) {
    let chat = gguf_chat_header;
    let of = |architecture: &str| HeaderFacts {
        architecture: Some(architecture.to_owned()),
        ..chat()
    };
    let projector = HeaderFacts {
        form: CandidateForm::Companion,
        ..of("clip")
    };
    let part = HeaderFacts {
        form: CandidateForm::Incomplete,
        ..chat()
    };
    let embeddings = HeaderFacts {
        holds_layers: false,
        ..chat()
    };
    let base = HeaderFacts {
        chat_template: None,
        ..chat()
    };
    let exotic = HeaderFacts {
        tensor_types: vec![0, 145],
        ..chat()
    };
    let cut = HeaderFacts {
        least_file_bytes: 5_000,
        ..chat()
    };
    let cases = [
        ("cut", cut, Reason::DamagedFile),
        (
            "exotic",
            exotic,
            Reason::UnknownTensorType("145".to_owned()),
        ),
        ("projector", projector, Reason::CompanionFile),
        ("embeddings", embeddings, Reason::CompanionFile),
        ("part", part, Reason::MissingFiles(None)),
        (
            "embedding",
            of("bert"),
            Reason::NotChatModel("bert".to_owned()),
        ),
        (
            "new",
            of("lfm9"),
            Reason::UnknownArchitecture("lfm9".to_owned()),
        ),
        ("base", base, Reason::NoChatTemplate),
    ];
    for (name, header, reason) in cases {
        let path = library.write_gguf_file(&format!("{name}.gguf"), &header, 1_000);

        assert_eq!(
            library.import(&path, at(5_000), &gguf_abilities()),
            Err(LibraryError::Unusable(reason)),
            "{name}"
        );
        assert!(library.file_exists(&path));
    }
    assert_eq!(library.list(), Ok(vec![]));
}

/// The names of the parts of a small split model.
const SPLIT_PARTS: [&str; 3] = [
    "qwen-Q8_0-00001-of-00003.gguf",
    "qwen-Q8_0-00002-of-00003.gguf",
    "qwen-Q8_0-00003-of-00003.gguf",
];

/// The header of a later part of a split model, which only tells of the
/// weights it holds, numbers of the types `tensor_types`.
fn part_header(tensor_types: Vec<u32>) -> HeaderFacts {
    HeaderFacts {
        form: CandidateForm::Incomplete,
        architecture: None,
        chat_template: None,
        tensor_types,
        ..gguf_chat_header()
    }
}

/// Importing a split model by its first part adds that file, which the
/// engine loads the model from, with the size of all its parts. They are
/// told by their names, beside the first, and stay the user's.
pub fn importing_the_first_part_of_a_split_model_takes_all_its_parts(
    mut library: impl ModelLibrary + LibraryDisk,
) {
    let known = gguf_chat_header().tensor_types;
    let first = library.write_gguf_file(
        &format!("Downloads/{}", SPLIT_PARTS[0]),
        &gguf_chat_header(),
        500,
    );
    let later = [(SPLIT_PARTS[1], 2_000), (SPLIT_PARTS[2], 1_500)].map(|(name, size)| {
        library.write_gguf_file(
            &format!("Downloads/{name}"),
            &part_header(known.clone()),
            size,
        )
    });

    let model = library
        .import(&first, at(5_000), &gguf_abilities())
        .unwrap();

    assert_eq!(
        model,
        LocalModel::imported(first, 4_000, ModelFormat::Gguf, at(5_000)).unwrap()
    );
    library.remove(model.path()).unwrap();
    for path in later {
        assert!(library.file_exists(&path));
    }
}

/// Importing a split model fails with [`LibraryError::Unusable`], and adds
/// nothing, when a part is not beside the first, which the reason names,
/// or when one holds weights the engine cannot read.
pub fn importing_a_split_model_without_a_part_or_with_a_bad_one_is_refused(
    mut library: impl ModelLibrary + LibraryDisk,
) {
    let [first, second, third] = SPLIT_PARTS;
    let path = library.write_gguf_file(first, &gguf_chat_header(), 500);
    library.write_gguf_file(second, &part_header(gguf_chat_header().tensor_types), 2_000);

    assert_eq!(
        library.import(&path, at(5_000), &gguf_abilities()),
        Err(LibraryError::Unusable(Reason::MissingFiles(Some(
            third.to_owned()
        ))))
    );

    library.write_gguf_file(third, &part_header(vec![145]), 1_500);

    assert_eq!(
        library.import(&path, at(5_000), &gguf_abilities()),
        Err(LibraryError::Unusable(Reason::UnknownTensorType(
            "145".to_owned()
        )))
    );
    assert_eq!(library.list(), Ok(vec![]));
}

/// Importing a folder that holds a safetensors model adds it where it is,
/// as a safetensors model whose size is that of the files in it, and
/// leaves its files in place.
pub fn an_imported_safetensors_folder_enters_the_library_with_the_size_of_its_files(
    mut library: impl ModelLibrary + LibraryDisk,
) {
    let folder = write_safetensors_folder(&mut library, "Models/Qwen2.5-0.5B-Instruct");

    let model = library
        .import(&folder, at(5_000), &gguf_abilities())
        .unwrap();

    assert_eq!(
        model,
        LocalModel::imported(
            folder.clone(),
            safetensors_size(),
            ModelFormat::Safetensors,
            at(5_000)
        )
        .unwrap()
    );
    assert_eq!(library.list(), Ok(vec![model]));
    assert!(library.file_exists(&folder.join("model.safetensors")));
}

/// Importing a folder that lacks a safetensors model's configuration or
/// weights fails with [`LibraryError::UnsupportedFormat`], adds nothing,
/// and leaves the folder alone.
pub fn importing_a_folder_that_holds_no_safetensors_model_is_unsupported(
    mut library: impl ModelLibrary + LibraryDisk,
) {
    let readme = library.write_file("Models/notes/README.md", b"# Notes");
    let weights = library.write_file("Models/no-config/model.safetensors", b"weights");

    for folder in [readme.parent().unwrap(), weights.parent().unwrap()] {
        assert_eq!(
            library.import(folder, at(5_000), &gguf_abilities()),
            Err(LibraryError::UnsupportedFormat),
            "{}",
            folder.display()
        );
    }
    assert_eq!(library.list(), Ok(vec![]));
    assert!(library.file_exists(&weights));
}

/// Removing a downloaded model deletes its file: the library wrote it.
pub fn removing_a_downloaded_model_deletes_its_file(mut library: impl ModelLibrary + LibraryDisk) {
    let model = download(&mut library, "models/qwen.gguf");

    library.remove(model.path()).unwrap();

    assert_eq!(library.list(), Ok(vec![]));
    assert!(!library.file_exists(model.path()));
}

/// Removing a downloaded split model deletes every part of it, not only
/// the one it is loaded from.
pub fn removing_a_downloaded_split_model_deletes_every_part(
    mut library: impl ModelLibrary + LibraryDisk,
) {
    let paths = SPLIT_PARTS
        .map(|name| library.write_file(&format!("models/Q8_0/{name}"), &gguf_content(64)));
    let other = library.write_file("models/Q8_0/other.gguf", &gguf_content(64));
    let files = SPLIT_PARTS
        .iter()
        .map(|name| {
            let sha256 = Sha256::from_hex(&"ab".repeat(32)).unwrap();
            ModelFile::new(&format!("Q8_0/{name}"), 64, sha256).unwrap()
        })
        .collect();
    let package = RemotePackage {
        repository: RepositoryId::new("Qwen/Qwen2.5-7B-Instruct-GGUF").unwrap(),
        package: ModelPackage::new(ModelFormat::Gguf, files).unwrap(),
    };
    let model = LocalModel::downloaded(&paths[0], package, None, at(1_000)).unwrap();
    library.add(&model).unwrap();

    library.remove(model.path()).unwrap();

    assert_eq!(library.list(), Ok(vec![]));
    for path in paths {
        assert!(!library.file_exists(&path), "{}", path.display());
    }
    assert!(library.file_exists(&other));
}

/// Removing a downloaded safetensors model deletes each of its files, then
/// its folder, left empty.
pub fn removing_a_downloaded_safetensors_model_deletes_its_files_and_its_folder(
    mut library: impl ModelLibrary + LibraryDisk,
) {
    let model = download_safetensors(&mut library, "models/Qwen/Qwen2.5-0.5B-Instruct");

    library.remove(model.path()).unwrap();

    assert_eq!(library.list(), Ok(vec![]));
    for (name, _) in SAFETENSORS_FILES {
        assert!(!library.file_exists(&model.path().join(name)), "{name}");
    }
    assert!(!library.folder_exists(model.path()));
}

/// Removing a downloaded safetensors model deletes only the files the
/// library wrote for it: another file of its folder, such as a GGUF file
/// of the same repository, stays, and so does the folder.
pub fn removing_a_downloaded_safetensors_model_keeps_the_other_files_of_its_folder(
    mut library: impl ModelLibrary + LibraryDisk,
) {
    let model = download_safetensors(&mut library, "models/Qwen/Qwen2.5-0.5B-Instruct");
    let gguf = library.write_file(
        "models/Qwen/Qwen2.5-0.5B-Instruct/qwen-q4_k_m.gguf",
        &gguf_content(64),
    );

    library.remove(model.path()).unwrap();

    assert!(!library.file_exists(&model.path().join("model.safetensors")));
    assert!(library.file_exists(&gguf));
    assert!(library.folder_exists(model.path()));
}

/// Removing an imported model takes it out of the library and leaves its
/// file on disk: it is the user's.
pub fn removing_an_imported_model_keeps_the_user_s_file(
    mut library: impl ModelLibrary + LibraryDisk,
) {
    let model = import(&mut library, "Downloads/llama.gguf");

    library.remove(model.path()).unwrap();

    assert_eq!(library.list(), Ok(vec![]));
    assert!(library.file_exists(model.path()));
}

/// Removing an imported safetensors folder takes it out of the library and
/// leaves the folder and its files on disk: they are the user's.
pub fn removing_an_imported_folder_keeps_the_user_s_files(
    mut library: impl ModelLibrary + LibraryDisk,
) {
    let folder = write_safetensors_folder(&mut library, "Models/Qwen2.5-0.5B-Instruct");
    let model = library
        .import(&folder, at(5_000), &gguf_abilities())
        .unwrap();

    library.remove(model.path()).unwrap();

    assert_eq!(library.list(), Ok(vec![]));
    for (name, _) in SAFETENSORS_FILES {
        assert!(library.file_exists(&folder.join(name)), "{name}");
    }
}

/// Removing a model leaves the others, and their files, as they were.
pub fn removing_a_model_leaves_the_others(mut library: impl ModelLibrary + LibraryDisk) {
    let first = download(&mut library, "models/first.gguf");
    let second = download(&mut library, "models/second.gguf");
    let third = import(&mut library, "Downloads/third.gguf");

    library.remove(second.path()).unwrap();

    assert_eq!(library.list(), Ok(vec![first.clone(), third.clone()]));
    assert!(library.file_exists(first.path()));
    assert!(library.file_exists(third.path()));
}

/// A downloaded model whose file is already gone can still be removed.
pub fn removing_a_downloaded_model_whose_file_is_gone_is_not_an_error(
    mut library: impl ModelLibrary + LibraryDisk,
) {
    let model = download(&mut library, "models/qwen.gguf");
    library.delete_file(model.path());

    assert_eq!(library.remove(model.path()), Ok(()));
    assert_eq!(library.list(), Ok(vec![]));
}

/// Removing a path that no model has fails with
/// [`LibraryError::NotInLibrary`], and changes nothing.
pub fn removing_a_path_that_is_not_in_the_library_is_not_found(
    mut library: impl ModelLibrary + LibraryDisk,
) {
    let model = download(&mut library, "models/qwen.gguf");
    let elsewhere = library.write_file("models/other.gguf", &gguf_content(64));

    assert_eq!(library.remove(&elsewhere), Err(LibraryError::NotInLibrary));
    assert_eq!(library.list(), Ok(vec![model]));
    assert!(library.file_exists(&elsewhere));
}

/// Reconciling the library with the disk marks as missing the models
/// whose file was deleted, keeps them in the library, and leaves the
/// others as they were.
pub fn reconciling_marks_a_model_whose_file_was_deleted_as_missing(
    mut library: impl ModelLibrary + LibraryDisk,
) {
    let downloaded = download(&mut library, "models/qwen.gguf");
    let kept = import(&mut library, "Downloads/kept.gguf");
    let deleted = import(&mut library, "Downloads/deleted.gguf");
    library.delete_file(downloaded.path());
    library.delete_file(deleted.path());

    library.reconcile().unwrap();

    let missing: Vec<bool> = library
        .list()
        .unwrap()
        .iter()
        .map(LocalModel::is_missing)
        .collect();
    assert_eq!(missing, [true, false, true]);
    assert_eq!(
        paths(&library),
        [downloaded.path(), kept.path(), deleted.path()]
    );
}

/// A model marked missing is no longer missing once its file is back, for
/// example on a drive plugged in again.
pub fn reconciling_finds_a_file_that_came_back(mut library: impl ModelLibrary + LibraryDisk) {
    let model = import(&mut library, "Drive/llama.gguf");
    library.delete_file(model.path());
    library.reconcile().unwrap();
    library.write_file("Drive/llama.gguf", &gguf_content(64));

    library.reconcile().unwrap();

    assert_eq!(library.list(), Ok(vec![model]));
}

/// Reconciling marks as missing a safetensors model whose folder is gone,
/// and finds it again once the folder is back.
pub fn reconciling_marks_a_safetensors_model_whose_folder_is_gone_as_missing(
    mut library: impl ModelLibrary + LibraryDisk,
) {
    let folder = write_safetensors_folder(&mut library, "Drive/Qwen2.5-0.5B-Instruct");
    let model = library
        .import(&folder, at(5_000), &gguf_abilities())
        .unwrap();
    library.delete_folder(&folder);

    library.reconcile().unwrap();
    let while_gone = library.list().unwrap()[0].is_missing();
    write_safetensors_folder(&mut library, "Drive/Qwen2.5-0.5B-Instruct");
    library.reconcile().unwrap();

    assert!(while_gone);
    assert_eq!(library.list(), Ok(vec![model]));
}
