//! What the SQLite model library does beyond the `ModelLibrary` contract:
//! the list outlives the library, it shares its file with the
//! conversations, and every failure underneath reaches the caller as a
//! port error.

// Clippy treats only `#[test]` functions as test code, not the helpers
// below; but this whole file is tests, where failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

use libria_application::fakes::{gguf_abilities, gguf_chat_header};
use libria_application::ports::{ConversationRepository, LibraryError, ModelLibrary};
use libria_domain::{
    Conversation, ConversationId, GitBlobSha1, LocalModel, ModelFile, ModelFormat, ModelPackage,
    Reason, RemotePackage, RepositoryId, Sha256, Timestamp,
};
use libria_gguf::test_support::GgufBytes;
use libria_store::{SqliteConversationRepository, SqliteModelLibrary};
use rusqlite::Connection;
use tempfile::TempDir;
use uuid::Uuid;

fn at(millis: i64) -> Timestamp {
    Timestamp::from_unix_millis(millis)
}

/// A temporary folder, removed at the end of the test, and the path of a
/// database file in it.
fn database_file() -> (TempDir, PathBuf) {
    let folder = TempDir::new().unwrap();
    let path = folder.path().join("libria.db");
    (folder, path)
}

fn open(path: &Path) -> SqliteModelLibrary {
    SqliteModelLibrary::open(path).unwrap()
}

/// A connection of the test's own to the library's file, to damage it as
/// another program could.
fn raw(path: &Path) -> Connection {
    Connection::open(path).unwrap()
}

fn is_storage_failure<T>(result: Result<T, LibraryError>) -> bool {
    matches!(result, Err(LibraryError::Storage(_)))
}

/// A model downloaded to `path`, with everything a model can carry.
fn downloaded(path: impl Into<PathBuf>) -> LocalModel {
    let file = ModelFile::new(
        "Q8_0/Qwen3-8B-Q8_0.gguf",
        8_709_519_872,
        Sha256::from_hex(&"cd".repeat(32)).unwrap(),
    )
    .unwrap();
    let source = RemotePackage {
        repository: RepositoryId::new("unsloth/Qwen3-8B-GGUF").unwrap(),
        package: ModelPackage::new(ModelFormat::Gguf, vec![file]).unwrap(),
    };
    LocalModel::downloaded(path, source, Some("apache-2.0".to_owned()), at(1_000)).unwrap()
}

/// A safetensors model downloaded to the folder `path`, its small files
/// checked by their Git blob id.
fn downloaded_folder(path: impl Into<PathBuf>) -> LocalModel {
    let blob = GitBlobSha1::from_hex(&"ef".repeat(20)).unwrap();
    let files = vec![
        ModelFile::new(
            "model.safetensors",
            988_097_824,
            Sha256::from_hex(&"ab".repeat(32)).unwrap(),
        )
        .unwrap(),
        ModelFile::new("config.json", 659, blob.clone()).unwrap(),
        ModelFile::new("tokenizer.json", 7_031_645, blob.clone()).unwrap(),
        ModelFile::new("tokenizer_config.json", 7_305, blob).unwrap(),
    ];
    let source = RemotePackage {
        repository: RepositoryId::new("Qwen/Qwen2.5-0.5B-Instruct").unwrap(),
        package: ModelPackage::new(ModelFormat::Safetensors, files).unwrap(),
    };
    LocalModel::downloaded(path, source, None, at(1_500)).unwrap()
}

/// Writes a small chat model's GGUF file at `path`, its folders made as
/// needed.
fn write_gguf(path: &Path) {
    write_gguf_with_vocabulary(path, 3);
}

/// The same, with a vocabulary of `words` words of 100 bytes.
fn write_gguf_with_vocabulary(path: &Path, words: usize) {
    let word = "a".repeat(100);
    let header = GgufBytes::saying(&gguf_chat_header())
        .texts("tokenizer.ggml.tokens", &vec![word.as_str(); words]);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, header.build_file()).unwrap();
}

#[test]
fn reopening_the_file_gives_back_the_same_library() {
    let (folder, path) = database_file();
    let model_file = folder.path().join("Downloads/llama.gguf");
    write_gguf(&model_file);
    let mut library = open(&path);
    library.add(&downloaded("/models/qwen.gguf")).unwrap();
    library
        .import(&model_file, at(2_000), &gguf_abilities())
        .unwrap();
    library.add(&downloaded_folder("/models/Qwen")).unwrap();
    library.reconcile().unwrap();
    let listed = library.list().unwrap();
    drop(library);

    let reopened = open(&path);

    assert_eq!(reopened.list(), Ok(listed.clone()));
    assert!(listed[0].is_missing());
    assert!(!listed[1].is_missing());
    assert_eq!(listed[2].format(), ModelFormat::Safetensors);
}

#[test]
fn the_library_and_the_conversations_share_one_database_file() {
    let (_folder, path) = database_file();
    let mut conversations = SqliteConversationRepository::open(&path).unwrap();
    let mut library = open(&path);
    let conversation = Conversation::new(ConversationId::from_uuid(Uuid::from_u128(1)), at(0));

    conversations.save(&conversation).unwrap();
    library.add(&downloaded("/models/qwen.gguf")).unwrap();

    assert_eq!(conversations.load(conversation.id()), Ok(conversation));
    assert_eq!(library.list(), Ok(vec![downloaded("/models/qwen.gguf")]));
}

#[test]
fn importing_a_folder_that_holds_no_model_is_unsupported() {
    let (folder, path) = database_file();
    let mut library = open(&path);

    assert_eq!(
        library.import(folder.path(), at(0), &gguf_abilities()),
        Err(LibraryError::UnsupportedFormat)
    );
    assert_eq!(library.list(), Ok(vec![]));
}

#[test]
fn a_file_whose_header_takes_megabytes_is_read_to_its_end() {
    // As real ones do, for their vocabulary; the layers come after it.
    let (folder, path) = database_file();
    let whole = folder.path().join("whole.gguf");
    write_gguf_with_vocabulary(&whole, 50_000);
    let cut = folder.path().join("cut.gguf");
    let content = fs::read(&whole).unwrap();
    fs::write(&cut, &content[..content.len() / 2]).unwrap();
    let mut library = open(&path);

    let imported = library.import(&whole, at(0), &gguf_abilities()).unwrap();
    let refused = library.import(&cut, at(0), &gguf_abilities());

    assert_eq!(imported.size_bytes(), content.len() as u64);
    assert!(content.len() > 5_000_000);
    assert_eq!(refused, Err(LibraryError::Unusable(Reason::DamagedFile)));
}

#[test]
fn a_model_added_again_at_its_path_keeps_only_its_new_files() {
    let (_folder, path) = database_file();
    let mut library = open(&path);
    library.add(&downloaded_folder("/models/Qwen")).unwrap();

    let replacement = downloaded("/models/Qwen");
    library.add(&replacement).unwrap();

    assert_eq!(library.list(), Ok(vec![replacement]));
}

#[cfg(unix)]
#[test]
fn a_downloaded_model_whose_file_cannot_be_deleted_stays_in_the_library() {
    use std::os::unix::fs::PermissionsExt;

    let (folder, path) = database_file();
    let models = folder.path().join("models");
    let model_file = models.join("qwen.gguf");
    write_gguf(&model_file);
    let mut library = open(&path);
    library.add(&downloaded(&model_file)).unwrap();
    // A file cannot be deleted from a folder that cannot be written to.
    fs::set_permissions(&models, fs::Permissions::from_mode(0o555)).unwrap();

    let removed = library.remove(&model_file);

    fs::set_permissions(&models, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(is_storage_failure(removed));
    assert_eq!(library.list(), Ok(vec![downloaded(&model_file)]));
    assert!(model_file.exists());
}

#[cfg(unix)]
#[test]
fn a_path_that_is_not_utf8_is_a_storage_failure() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let (_folder, path) = database_file();
    let mut library = open(&path);
    let not_utf8 = Path::new(OsStr::from_bytes(b"/models/\xff.gguf"));

    assert!(is_storage_failure(library.add(&downloaded(not_utf8))));
    assert_eq!(library.list(), Ok(vec![]));
}

#[test]
fn a_stored_model_that_breaks_a_domain_rule_is_a_storage_failure() {
    let (_folder, path) = database_file();
    let mut library = open(&path);
    library.add(&downloaded("/models/qwen.gguf")).unwrap();

    raw(&path)
        .execute("UPDATE model_files SET sha256 = 'not a checksum'", [])
        .unwrap();

    assert!(is_storage_failure(library.list()));
}

#[test]
fn a_file_that_is_not_a_database_is_a_storage_failure() {
    let (_folder, path) = database_file();
    fs::write(
        &path,
        "This is not a database, but it is long enough to look like a file header.",
    )
    .unwrap();

    assert!(is_storage_failure(SqliteModelLibrary::open(&path)));
}

#[test]
fn a_database_failure_in_any_call_is_a_storage_failure() {
    let (folder, path) = database_file();
    let model_file = folder.path().join("llama.gguf");
    write_gguf(&model_file);
    let mut library = open(&path);
    library.add(&downloaded("/models/qwen.gguf")).unwrap();

    raw(&path).execute_batch("DROP TABLE models;").unwrap();

    assert!(is_storage_failure(library.list()));
    assert!(is_storage_failure(
        library.add(&downloaded("/models/other.gguf"))
    ));
    assert!(is_storage_failure(
        library.remove(Path::new("/models/qwen.gguf"))
    ));
    assert!(is_storage_failure(library.import(
        &model_file,
        at(0),
        &gguf_abilities()
    )));
    assert!(is_storage_failure(library.reconcile()));
}
