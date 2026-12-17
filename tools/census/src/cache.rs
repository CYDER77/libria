use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::CensusError;

/// Whether the census uses the hub's answers kept on disk, and whether it
/// may ask the hub.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CacheMode {
    /// Uses what is kept; asks the hub for the rest, and keeps it.
    UseKept,
    /// Uses what is kept; never asks the hub, so that a census after a
    /// change of the code judges the same facts as before.
    Offline,
    /// Asks the hub for everything again, and keeps the new answers.
    Refresh,
}

/// The hub's answers, kept on disk so that a census needs the network once
/// only: each in a file of its own, under a folder, as JSON.
pub(crate) struct Cache {
    folder: PathBuf,
    mode: CacheMode,
}

/// One answer as it is kept: its text, or `None` when the hub has nothing
/// there, which is an answer too.
#[derive(Serialize, Deserialize)]
struct Kept {
    text: Option<String>,
}

impl Cache {
    /// A cache in `folder`, used as `mode` says.
    pub(crate) fn new(folder: impl Into<PathBuf>, mode: CacheMode) -> Self {
        Self {
            folder: folder.into(),
            mode,
        }
    }

    /// The answer kept under `key`, a path in the cache's folder given one
    /// name at a time, or the one `ask` gives, then kept.
    pub(crate) fn get(
        &self,
        key: &[&str],
        ask: impl FnOnce() -> Result<Option<String>, CensusError>,
    ) -> Result<Option<String>, CensusError> {
        let path = self.path_of(key)?;
        if self.mode != CacheMode::Refresh
            && let Some(kept) = read(&path)?
        {
            return Ok(kept.text);
        }
        if self.mode == CacheMode::Offline {
            return Err(CensusError::NotKept(path.display().to_string()));
        }
        let text = ask()?;
        write(&path, &Kept { text: text.clone() })?;
        Ok(text)
    }

    /// Where the answer under `key` is kept. Each name must be a plain
    /// one: the keys hold repository names, which come from the network.
    fn path_of(&self, key: &[&str]) -> Result<PathBuf, CensusError> {
        let plain = |name: &&str| {
            !name.is_empty() && !matches!(*name, "." | "..") && !name.contains(['/', '\\'])
        };
        if key.is_empty() || !key.iter().all(plain) {
            return Err(CensusError::file(
                &self.folder,
                &format!("{key:?} is no place in the cache"),
            ));
        }
        Ok(key
            .iter()
            .fold(self.folder.clone(), |path, name| path.join(name)))
    }
}

/// The answer kept at `path`, or `None` when none is.
fn read(path: &Path) -> Result<Option<Kept>, CensusError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(CensusError::file(path, &error)),
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|error| CensusError::file(path, &error))
}

/// Keeps `kept` at `path`, whole: written beside it first, then moved, so
/// that a census stopped midway leaves no half answer.
fn write(path: &Path, kept: &Kept) -> Result<(), CensusError> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(|error| CensusError::file(folder, &error))?;
    }
    let text = serde_json::to_string(kept).map_err(|error| CensusError::file(path, &error))?;
    let partial = path.with_extension("partial");
    fs::write(&partial, text).map_err(|error| CensusError::file(&partial, &error))?;
    fs::rename(&partial, path).map_err(|error| CensusError::file(path, &error))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn answer(text: &str) -> Result<Option<String>, CensusError> {
        Ok(Some(text.to_owned()))
    }

    #[test]
    fn an_answer_is_asked_once_then_kept() {
        let folder = tempfile::tempdir().unwrap();
        let cache = Cache::new(folder.path(), CacheMode::UseKept);
        let asked = Cell::new(0);
        let ask = || {
            asked.set(asked.get() + 1);
            answer("{\"id\":1}")
        };

        let first = cache.get(&["repo--name", "details.json"], ask).unwrap();
        let again = Cache::new(folder.path(), CacheMode::UseKept)
            .get(&["repo--name", "details.json"], || answer("other"))
            .unwrap();

        assert_eq!(first.as_deref(), Some("{\"id\":1}"));
        assert_eq!(again.as_deref(), Some("{\"id\":1}"));
        assert_eq!(asked.get(), 1);
    }

    #[test]
    fn nothing_there_is_an_answer_kept_too() {
        let folder = tempfile::tempdir().unwrap();
        let cache = Cache::new(folder.path(), CacheMode::UseKept);

        cache.get(&["absent.jinja"], || Ok(None)).unwrap();
        let again = cache.get(&["absent.jinja"], || answer("late")).unwrap();

        assert_eq!(again, None);
    }

    #[test]
    fn offline_the_kept_answers_are_used_and_no_other_is_asked() {
        let folder = tempfile::tempdir().unwrap();
        Cache::new(folder.path(), CacheMode::UseKept)
            .get(&["kept.json"], || answer("kept"))
            .unwrap();
        let offline = Cache::new(folder.path(), CacheMode::Offline);

        let kept = offline.get(&["kept.json"], || answer("new")).unwrap();
        let missing = offline.get(&["missing.json"], || panic!("the hub was asked"));

        assert_eq!(kept.as_deref(), Some("kept"));
        assert!(matches!(missing, Err(CensusError::NotKept(_))));
    }

    #[test]
    fn a_refresh_asks_again_and_keeps_the_new_answer() {
        let folder = tempfile::tempdir().unwrap();
        Cache::new(folder.path(), CacheMode::UseKept)
            .get(&["kept.json"], || answer("old"))
            .unwrap();

        let fresh = Cache::new(folder.path(), CacheMode::Refresh)
            .get(&["kept.json"], || answer("new"))
            .unwrap();
        let kept = Cache::new(folder.path(), CacheMode::Offline)
            .get(&["kept.json"], || answer("other"))
            .unwrap();

        assert_eq!(fresh.as_deref(), Some("new"));
        assert_eq!(kept.as_deref(), Some("new"));
    }

    #[test]
    fn a_key_that_would_lead_out_of_the_folder_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let cache = Cache::new(folder.path(), CacheMode::UseKept);

        for key in [&["..", "x.json"][..], &["a/b.json"], &[""], &["."], &[]] {
            assert!(cache.get(key, || answer("x")).is_err(), "{key:?}");
        }
    }
}
