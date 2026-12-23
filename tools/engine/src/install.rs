//! Puts an engine's files into a folder: gathered from an unpacked archive
//! or from a build, without what LibrIA does not need, and listed with
//! their checksums.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::error::EngineToolError;
use crate::manifest;
use crate::pins::{Archive, Engine};

/// Gets an archive: downloads what is at the address into the file.
pub type Download<'a> = &'a dyn Fn(&str, &Path) -> Result<(), EngineToolError>;

/// Unpacks an archive into an empty folder.
pub type Unpack<'a> = &'a dyn Fn(&Path, &Path) -> Result<(), EngineToolError>;

/// The archive of `archive`, in the folder `downloads`: fetched unless it
/// is already there, and with its pinned checksum whatever happens. One
/// that fails its checksum is deleted.
pub fn verified_archive(
    archive: &Archive,
    downloads: &Path,
    download: Download<'_>,
) -> Result<PathBuf, EngineToolError> {
    let name = archive.url.rsplit('/').next().unwrap_or_default();
    let path = downloads.join(name);
    fs::create_dir_all(downloads).map_err(|error| EngineToolError::file(downloads, &error))?;
    if path.exists() {
        if manifest::sha256_of(&path)? == archive.sha256 {
            return Ok(path);
        }
        tracing::warn!("{} is damaged: fetching it again", path.display());
    }
    download(&archive.url, &path)?;
    let actual = manifest::sha256_of(&path)?;
    if actual != archive.sha256 {
        fs::remove_file(&path).map_err(|error| EngineToolError::file(&path, &error))?;
        return Err(EngineToolError::ChecksumMismatch {
            what: archive.url.clone(),
            expected: archive.sha256.clone(),
            actual,
        });
    }
    Ok(path)
}

/// Copies into `target` the files under `source` that `patterns` name,
/// whatever folder they are in. A link is copied as the file it leads to,
/// so that the engine's folder holds only plain files. Every pattern must
/// name some file.
pub fn gather(source: &Path, patterns: &[String], target: &Path) -> Result<(), EngineToolError> {
    let files = files_under(source)?;
    for pattern in patterns {
        let mut found = false;
        for (name, path) in files.iter().filter(|(name, _)| matches(pattern, name)) {
            // `copy` follows links, and keeps the right to execute.
            fs::copy(path, target.join(name))
                .map_err(|error| EngineToolError::file(path, &error))?;
            found = true;
        }
        if !found {
            return Err(EngineToolError::MissingFile(pattern.clone()));
        }
    }
    Ok(())
}

/// The name and the path of every file under `folder`, links included.
fn files_under(folder: &Path) -> Result<Vec<(String, PathBuf)>, EngineToolError> {
    let failed = |error: io::Error| EngineToolError::file(folder, &error);
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let path = entry.path();
        // Not the kind of what a link leads to: a link to a folder is not
        // followed, so the walk always ends.
        if entry.file_type().map_err(failed)?.is_dir() {
            files.extend(files_under(&path)?);
        } else if path.is_file() {
            files.push((entry.file_name().to_string_lossy().into_owned(), path));
        }
    }
    Ok(files)
}

/// Whether `name` is one that `pattern` names, where one `*` stands for
/// any text.
fn matches(pattern: &str, name: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == name,
        Some((start, end)) => {
            name.len() >= start.len() + end.len() && name.starts_with(start) && name.ends_with(end)
        }
    }
}

/// Installs `engine` from its archives as the folder `target`, in place of
/// the one there, and gives its checksum. Nothing is replaced unless every
/// file is the pinned one.
pub fn install(
    engine: &Engine,
    downloads: &Path,
    target: &Path,
    download: Download<'_>,
    unpack: Unpack<'_>,
) -> Result<String, EngineToolError> {
    let parent = parent_of(target)?;
    // Beside the engine's folder, so that putting it in place is a rename
    // within one disk.
    let staging = tempfile::tempdir_in(parent).map_err(|e| EngineToolError::file(parent, &e))?;
    let files = staging.path().join("files");
    fs::create_dir(&files).map_err(|error| EngineToolError::file(&files, &error))?;
    for (number, archive) in engine.archives.iter().enumerate() {
        let path = verified_archive(archive, downloads, download)?;
        let unpacked = staging.path().join(number.to_string());
        fs::create_dir(&unpacked).map_err(|error| EngineToolError::file(&unpacked, &error))?;
        unpack(&path, &unpacked)?;
        gather(&unpacked, &archive.files, &files)?;
    }
    let checksum = manifest::write(&files)?;
    if checksum != engine.checksum {
        return Err(EngineToolError::ChecksumMismatch {
            what: format!("the files of {}/{}", engine.platform, engine.variant),
            expected: engine.checksum.clone(),
            actual: checksum,
        });
    }
    put_in_place(&files, target)?;
    Ok(checksum)
}

/// The folder that holds `target`, made if needed.
pub fn parent_of(target: &Path) -> Result<&Path, EngineToolError> {
    let parent = target.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(parent).map_err(|error| EngineToolError::file(parent, &error))?;
    Ok(parent)
}

/// Moves the folder `files` to `target`, in place of the engine there.
pub fn put_in_place(files: &Path, target: &Path) -> Result<(), EngineToolError> {
    if target.exists() {
        fs::remove_dir_all(target).map_err(|error| EngineToolError::file(target, &error))?;
    }
    fs::rename(files, target).map_err(|error| EngineToolError::file(target, &error))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use tempfile::TempDir;

    use super::*;

    /// `printf abc | sha256sum`.
    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn archive(sha256: &str, files: &[&str]) -> Archive {
        Archive {
            url: "https://example.org/b1/engine.tar.gz".to_owned(),
            sha256: sha256.to_owned(),
            files: files.iter().map(|file| (*file).to_owned()).collect(),
        }
    }

    fn engine(checksum: &str, archive: Archive) -> Engine {
        Engine {
            platform: "linux-x86_64".to_owned(),
            variant: "cpu".to_owned(),
            checksum: checksum.to_owned(),
            contains: Vec::new(),
            archives: vec![archive],
        }
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// Downloads "abc", whatever the address.
    fn abc(_: &str, to: &Path) -> Result<(), EngineToolError> {
        fs::write(to, "abc").unwrap();
        Ok(())
    }

    /// Unpacks a server, a library and a program LibrIA does not run.
    fn a_release(_: &Path, into: &Path) -> Result<(), EngineToolError> {
        let folder = into.join("llama-b1");
        fs::create_dir(&folder).unwrap();
        for name in ["llama-server", "libggml-cpu-zen4.so", "llama-connect"] {
            fs::write(folder.join(name), name).unwrap();
        }
        Ok(())
    }

    #[test]
    fn a_star_stands_for_any_text() {
        assert!(matches("llama-server", "llama-server"));
        assert!(matches("libggml-cpu-*.so", "libggml-cpu-zen4.so"));
        assert!(!matches("llama-server", "llama-server.exe"));
        assert!(!matches("libggml-cpu-*.so", "libggml-rpc.so"));
        // The text before and after the star do not overlap.
        assert!(!matches("aba*aba", "aba"));
    }

    #[test]
    fn an_archive_is_downloaded_once_under_the_name_in_its_address() {
        let folder = TempDir::new().unwrap();
        let times = Cell::new(0);
        let download = |url: &str, to: &Path| {
            times.set(times.get() + 1);
            abc(url, to)
        };

        let first = verified_archive(&archive(ABC, &[]), folder.path(), &download).unwrap();
        let second = verified_archive(&archive(ABC, &[]), folder.path(), &download).unwrap();

        assert_eq!(first, folder.path().join("engine.tar.gz"));
        assert_eq!(second, first);
        assert_eq!(times.get(), 1);
        assert_eq!(names(folder.path()), ["engine.tar.gz"]);
    }

    #[test]
    fn an_archive_that_is_not_the_pinned_one_is_refused_and_deleted() {
        let folder = TempDir::new().unwrap();

        let refused = verified_archive(&archive(&"0".repeat(64), &[]), folder.path(), &abc);

        let text = refused.unwrap_err().to_string();
        assert!(
            text.contains(ABC) && text.contains("engine.tar.gz"),
            "{text}"
        );
        assert_eq!(names(folder.path()), Vec::<String>::new());
    }

    #[test]
    fn an_archive_kept_but_damaged_is_downloaded_again() {
        let folder = TempDir::new().unwrap();
        fs::write(folder.path().join("engine.tar.gz"), "damaged").unwrap();

        let kept = verified_archive(&archive(ABC, &[]), folder.path(), &abc).unwrap();

        assert_eq!(fs::read_to_string(kept).unwrap(), "abc");
    }

    #[test]
    fn only_the_files_named_are_gathered() {
        let source = TempDir::new().unwrap();
        let target = TempDir::new().unwrap();
        a_release(Path::new(""), source.path()).unwrap();
        let patterns = archive(ABC, &["llama-server", "libggml-cpu-*.so"]).files;

        gather(source.path(), &patterns, target.path()).unwrap();

        assert_eq!(
            names(target.path()),
            ["libggml-cpu-zen4.so", "llama-server"]
        );
    }

    #[test]
    fn a_file_the_engine_needs_and_lacks_is_named() {
        let source = TempDir::new().unwrap();
        let target = TempDir::new().unwrap();
        a_release(Path::new(""), source.path()).unwrap();
        let patterns = archive(ABC, &["llama-server", "libggml-vulkan.so"]).files;

        let refused = gather(source.path(), &patterns, target.path());

        let text = refused.unwrap_err().to_string();
        assert!(text.contains("libggml-vulkan.so"), "{text}");
    }

    // Links are made otherwise on Windows, whose archives hold none.
    #[cfg(unix)]
    #[test]
    fn a_link_is_gathered_as_the_file_it_leads_to() {
        let source = TempDir::new().unwrap();
        let target = TempDir::new().unwrap();
        fs::write(source.path().join("libllama.so.1.2.0"), "abc").unwrap();
        std::os::unix::fs::symlink("libllama.so.1.2.0", source.path().join("libllama.so.1"))
            .unwrap();

        gather(source.path(), &["libllama.so.1".to_owned()], target.path()).unwrap();

        let copy = target.path().join("libllama.so.1");
        assert!(fs::symlink_metadata(&copy).unwrap().is_file());
        assert_eq!(fs::read_to_string(&copy).unwrap(), "abc");
    }

    /// The checksum of [`a_release`]'s server alone, once installed.
    fn checksum_of_the_server() -> String {
        let folder = TempDir::new().unwrap();
        fs::write(folder.path().join("llama-server"), "llama-server").unwrap();
        manifest::write(folder.path()).unwrap()
    }

    #[test]
    fn an_engine_is_installed_with_the_list_of_its_files_in_place_of_the_old_one() {
        let root = TempDir::new().unwrap();
        let target = root.path().join("installed/linux-x86_64/cpu");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("old-library.so"), "old").unwrap();
        let checksum = checksum_of_the_server();
        let engine = engine(&checksum, archive(ABC, &["llama-server"]));

        let installed = install(
            &engine,
            &root.path().join("downloads"),
            &target,
            &abc,
            &a_release,
        );

        assert_eq!(installed.unwrap(), checksum);
        assert_eq!(names(&target), [manifest::MANIFEST, "llama-server"]);
    }

    #[test]
    fn files_that_are_not_the_pinned_ones_leave_the_installed_engine_alone() {
        let root = TempDir::new().unwrap();
        let target = root.path().join("installed");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("llama-server"), "the engine before").unwrap();
        let engine = engine(&"0".repeat(64), archive(ABC, &["llama-server"]));

        let refused = install(
            &engine,
            &root.path().join("downloads"),
            &target,
            &abc,
            &a_release,
        );

        // The checksum found is told: it is the one to pin after an update.
        let text = refused.unwrap_err().to_string();
        assert!(text.contains(&checksum_of_the_server()), "{text}");
        let kept = fs::read_to_string(target.join("llama-server")).unwrap();
        assert_eq!(kept, "the engine before");
    }
}
