//! The list of an engine's files with their checksums, in the format of
//! `sha256sum`: SHA256SUMS, written beside them. The checksum of the list
//! stands for every file, so the pin holds one number per engine, and the
//! adapter checks them all from it before each start.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::error::EngineToolError;

/// The list's name, in the engine's folder.
pub const MANIFEST: &str = "SHA256SUMS";

/// Writes the list of the files in `folder`, and gives its own SHA-256.
pub fn write(folder: &Path) -> Result<String, EngineToolError> {
    let failed = |error: io::Error| EngineToolError::file(folder, &error);
    let mut names = Vec::new();
    for entry in fs::read_dir(folder).map_err(failed)? {
        let name = entry.map_err(failed)?.file_name();
        let name = name.into_string().map_err(|name| {
            EngineToolError::Invalid(format!("{} is not a readable name", name.display()))
        })?;
        // The list does not list itself.
        if name != MANIFEST {
            names.push(name);
        }
    }
    names.sort();
    let mut list = String::new();
    for name in names {
        let checksum = sha256_of(&folder.join(&name))?;
        list.push_str(&format!("{checksum}  {name}\n"));
    }
    let path = folder.join(MANIFEST);
    fs::write(&path, list).map_err(|error| EngineToolError::file(&path, &error))?;
    sha256_of(&path)
}

/// The SHA-256 of the file at `path`, in hexadecimal.
pub fn sha256_of(path: &Path) -> Result<String, EngineToolError> {
    let failed = |error: io::Error| EngineToolError::file(path, &error);
    let mut file = File::open(path).map_err(failed)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        match file.read(&mut buffer).map_err(failed)? {
            0 => break,
            read => hasher.update(&buffer[..read]),
        }
    }
    let digest = hasher.finalize();
    Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    /// `printf abc | sha256sum`.
    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    /// `printf '' | sha256sum`.
    const EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    #[test]
    fn a_file_s_checksum_is_the_one_sha256sum_gives() {
        let folder = TempDir::new().unwrap();
        let path = folder.path().join("abc");
        fs::write(&path, "abc").unwrap();

        assert_eq!(sha256_of(&path).unwrap(), ABC);
    }

    #[test]
    fn the_list_names_every_file_in_order_and_its_checksum_is_given() {
        let folder = TempDir::new().unwrap();
        fs::write(folder.path().join("llama-server"), "abc").unwrap();
        fs::write(folder.path().join("LICENSE"), "").unwrap();

        let checksum = write(folder.path()).unwrap();

        let list = folder.path().join(MANIFEST);
        assert_eq!(
            fs::read_to_string(&list).unwrap(),
            format!("{EMPTY}  LICENSE\n{ABC}  llama-server\n")
        );
        assert_eq!(checksum, sha256_of(&list).unwrap());
    }

    #[test]
    fn writing_the_list_again_gives_the_same_one() {
        let folder = TempDir::new().unwrap();
        fs::write(folder.path().join("llama-server"), "abc").unwrap();

        let first = write(folder.path()).unwrap();

        assert_eq!(write(folder.path()).unwrap(), first);
        assert!(!first.is_empty());
    }
}
