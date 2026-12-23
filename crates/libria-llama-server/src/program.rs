use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// The list of the engine's files, in the format of `sha256sum`.
const LIST: &str = "SHA256SUMS";

/// The llama-server to run: where it is and how to know it is the right
/// one. The app gives both; this crate looks for no program itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerProgram {
    /// The executable, in a folder that holds its libraries, nothing else,
    /// and their list, `SHA256SUMS`, as `just fetch-engine` installs them.
    pub executable: PathBuf,
    /// The SHA-256 of that list, in hexadecimal: it stands for every file,
    /// as the executable alone is a launcher of some kilobytes and the
    /// engine is in its libraries.
    pub checksum: String,
}

/// Why a program is not run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ProgramError {
    /// A file is missing or cannot be read.
    #[error("the engine's file {0} cannot be read: {1}")]
    Unreadable(String, String),
    /// A file is not the expected one: damaged, or changed.
    #[error("the engine's file {0} is not the expected one")]
    Altered(String),
    /// The folder holds a file its list does not name. The server loads the
    /// libraries it finds there, so one more would run unchecked.
    #[error("the engine's folder holds {0}, which is not on its list")]
    Unexpected(String),
}

impl ServerProgram {
    /// Checks that every file of the engine is the expected one.
    pub(crate) fn verify(&self) -> Result<(), ProgramError> {
        let folder = self.executable.parent().unwrap_or(Path::new("."));
        let list = read(folder, LIST)?;
        if sha256(&mut list.as_slice(), LIST)? != self.checksum {
            return Err(ProgramError::Altered(LIST.to_owned()));
        }
        let list = String::from_utf8_lossy(&list);
        let listed: HashMap<&str, &str> = list
            .lines()
            .filter_map(|line| line.split_once("  "))
            .map(|(checksum, name)| (name, checksum))
            .collect();
        let executable = self.executable.file_name().unwrap_or_default();
        let present = names_in(folder)?;
        for name in present
            .iter()
            .chain([&executable.to_string_lossy().into_owned()])
        {
            if name != LIST && !listed.contains_key(name.as_str()) {
                return Err(ProgramError::Unexpected(name.clone()));
            }
        }
        for (name, checksum) in listed {
            let mut file = File::open(folder.join(name)).map_err(|e| unreadable(name, &e))?;
            if sha256(&mut file, name)? != checksum {
                return Err(ProgramError::Altered(name.to_owned()));
            }
        }
        Ok(())
    }
}

/// The names of what is in the engine's folder.
fn names_in(folder: &Path) -> Result<Vec<String>, ProgramError> {
    let name = |entry: io::Result<fs::DirEntry>| {
        entry.map(|entry| entry.file_name().to_string_lossy().into_owned())
    };
    fs::read_dir(folder)
        .and_then(|entries| entries.map(name).collect())
        .map_err(|error| unreadable(&folder.display().to_string(), &error))
}

fn read(folder: &Path, name: &str) -> Result<Vec<u8>, ProgramError> {
    fs::read(folder.join(name)).map_err(|error| unreadable(name, &error))
}

/// The SHA-256 of what `reader` holds, in hexadecimal.
fn sha256(reader: &mut impl Read, name: &str) -> Result<String, ProgramError> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => hasher.update(&buffer[..read]),
            Err(error) => return Err(unreadable(name, &error)),
        }
    }
    let digest = hasher.finalize();
    Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn unreadable(name: &str, error: &io::Error) -> ProgramError {
    ProgramError::Unreadable(name.to_owned(), error.to_string())
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    fn hex(bytes: &[u8]) -> String {
        let digest = Sha256::digest(bytes);
        digest.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// An engine of two files in a folder of its own.
    fn engine() -> (TempDir, ServerProgram) {
        let folder = TempDir::new().unwrap();
        let mut list = String::new();
        for name in ["libllama.so.1", "llama-server"] {
            fs::write(folder.path().join(name), name).unwrap();
            list.push_str(&format!("{}  {name}\n", hex(name.as_bytes())));
        }
        fs::write(folder.path().join("SHA256SUMS"), &list).unwrap();
        let program = ServerProgram {
            executable: folder.path().join("llama-server"),
            checksum: hex(list.as_bytes()),
        };
        (folder, program)
    }

    fn in_folder(folder: &TempDir, name: &str) -> PathBuf {
        folder.path().join(name)
    }

    #[test]
    fn an_engine_with_all_its_files_as_listed_is_accepted() {
        let (_folder, program) = engine();

        assert_eq!(program.verify(), Ok(()));
    }

    #[test]
    fn a_library_changed_is_refused_by_name() {
        let (folder, program) = engine();
        fs::write(in_folder(&folder, "libllama.so.1"), "other").unwrap();

        assert_eq!(
            program.verify(),
            Err(ProgramError::Altered("libllama.so.1".to_owned()))
        );
    }

    #[test]
    fn a_list_changed_with_its_files_is_refused() {
        let (folder, program) = engine();
        fs::write(in_folder(&folder, "llama-server"), "other").unwrap();
        let list = format!("{}  llama-server\n", hex(b"other"));
        fs::write(in_folder(&folder, "SHA256SUMS"), list).unwrap();

        assert_eq!(
            program.verify(),
            Err(ProgramError::Altered("SHA256SUMS".to_owned()))
        );
    }

    #[test]
    fn a_missing_file_is_refused_by_name() {
        let (folder, program) = engine();
        fs::remove_file(in_folder(&folder, "libllama.so.1")).unwrap();

        assert!(matches!(
            program.verify(),
            Err(ProgramError::Unreadable(name, _)) if name == "libllama.so.1"
        ));
    }

    #[test]
    fn a_library_added_to_the_folder_is_refused() {
        let (folder, program) = engine();
        fs::write(in_folder(&folder, "libggml-evil.so"), "evil").unwrap();

        assert_eq!(
            program.verify(),
            Err(ProgramError::Unexpected("libggml-evil.so".to_owned()))
        );
    }

    #[test]
    fn an_executable_the_list_does_not_name_is_refused() {
        let (folder, program) = engine();
        let other = ServerProgram {
            executable: folder.path().join("llama-cli"),
            ..program
        };

        assert_eq!(
            other.verify(),
            Err(ProgramError::Unexpected("llama-cli".to_owned()))
        );
    }

    #[test]
    fn an_engine_not_installed_is_refused() {
        let program = ServerProgram {
            executable: PathBuf::from("/no/such/engine/llama-server"),
            checksum: String::new(),
        };

        assert!(matches!(
            program.verify(),
            Err(ProgramError::Unreadable(name, _)) if name == "SHA256SUMS"
        ));
    }
}
