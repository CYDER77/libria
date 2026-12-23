use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use libria_application::ports::InferenceError;
use libria_domain::Reason;
use serde::Deserialize;

use crate::errors::failure;

/// The model's configuration: its architecture and its size.
pub(crate) const CONFIG: &str = "config.json";
/// The tokenizer: the model's vocabulary and how text maps to it.
pub(crate) const TOKENIZER: &str = "tokenizer.json";
/// The tokenizer's settings, with the chat template and the special tokens.
pub(crate) const TOKENIZER_CONFIG: &str = "tokenizer_config.json";
/// The model's generation settings, with the tokens that end a reply.
/// Optional.
pub(crate) const GENERATION_CONFIG: &str = "generation_config.json";
/// The chat template as a file of its own, which newer models ship in
/// place of the one in the tokenizer's settings. Optional.
pub(crate) const CHAT_TEMPLATE: &str = "chat_template.jinja";
/// The weights, when they fit in one file.
const WEIGHTS: &str = "model.safetensors";
/// The list of the files the weights are spread over, when there are
/// several.
const WEIGHTS_INDEX: &str = "model.safetensors.index.json";

/// The files every model folder needs besides its weights, in the order
/// they are checked.
const REQUIRED: [&str; 3] = [CONFIG, TOKENIZER, TOKENIZER_CONFIG];

/// A safetensors model's folder, checked to hold every file the engine
/// reads.
#[derive(Debug)]
pub(crate) struct ModelFolder {
    path: PathBuf,
    weights: Vec<PathBuf>,
}

impl ModelFolder {
    /// Checks that the folder at `path` holds every file the engine reads,
    /// before any is read, so that the user learns which one is missing.
    ///
    /// Returns [`InferenceError::ModelNotFound`] when nothing is at `path`,
    /// [`InferenceError::UnsupportedFormat`] when it is a file rather than
    /// a folder, and [`Reason::MissingFiles`] naming the first
    /// file it lacks: `config.json`, `tokenizer.json`,
    /// `tokenizer_config.json`, then the weights, `model.safetensors` or
    /// each file that `model.safetensors.index.json` lists.
    pub(crate) fn open(path: &Path) -> Result<Self, InferenceError> {
        let metadata = fs::metadata(path).map_err(|_| InferenceError::ModelNotFound)?;
        if !metadata.is_dir() {
            return Err(InferenceError::UnsupportedFormat);
        }
        for name in REQUIRED {
            require(path, name)?;
        }
        Ok(Self {
            path: path.to_owned(),
            weights: weight_files(path)?,
        })
    }

    /// The text of the file `name`, which [`Self::open`] checked is there.
    /// A file that can no longer be read is [`InferenceError::ModelNotFound`].
    pub(crate) fn read(&self, name: &str) -> Result<String, InferenceError> {
        fs::read_to_string(self.path_of(name)).map_err(|_| InferenceError::ModelNotFound)
    }

    /// The text of the file `name`, or `None` when the folder has none.
    pub(crate) fn read_optional(&self, name: &str) -> Result<Option<String>, InferenceError> {
        match fs::read_to_string(self.path_of(name)) {
            Ok(text) => Ok(Some(text)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(_) => Err(InferenceError::ModelNotFound),
        }
    }

    /// Where the file `name` is.
    pub(crate) fn path_of(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    /// The files that hold the weights.
    pub(crate) fn weights(&self) -> &[PathBuf] {
        &self.weights
    }
}

/// The file `name` of `folder`, or [`Reason::MissingFiles`].
fn require(folder: &Path, name: &str) -> Result<PathBuf, InferenceError> {
    let file = folder.join(name);
    if file.is_file() {
        Ok(file)
    } else {
        Err(Reason::MissingFiles(Some(name.to_owned())).into())
    }
}

/// The files that hold the weights: the one `model.safetensors`, or every
/// file the index lists when there is an index.
fn weight_files(folder: &Path) -> Result<Vec<PathBuf>, InferenceError> {
    let index = folder.join(WEIGHTS_INDEX);
    if !index.is_file() {
        return Ok(vec![require(folder, WEIGHTS)?]);
    }
    let index = fs::read_to_string(index).map_err(|_| InferenceError::ModelNotFound)?;
    parts_listed(&index)?
        .iter()
        .map(|name| require(folder, name))
        .collect()
}

/// The part of the index that says which file holds each weight.
#[derive(Deserialize)]
struct WeightsIndex {
    weight_map: BTreeMap<String, String>,
}

/// The files the index lists, each once, in order of their names, which
/// number them. A name that leads out of the folder is refused: the index
/// came from the Internet, and the engine reads only the model's folder.
fn parts_listed(index: &str) -> Result<BTreeSet<String>, InferenceError> {
    let index: WeightsIndex = serde_json::from_str(index)
        .map_err(|error| failure(&format!("{WEIGHTS_INDEX} cannot be read"), error))?;
    let parts: BTreeSet<String> = index.weight_map.into_values().collect();
    match parts.iter().find(|name| !is_plain_file_name(name)) {
        Some(name) => Err(InferenceError::EngineFailure(format!(
            "{WEIGHTS_INDEX} names a file outside the model's folder: {name:?}"
        ))),
        None if parts.is_empty() => Err(InferenceError::EngineFailure(format!(
            "{WEIGHTS_INDEX} lists no weights"
        ))),
        None => Ok(parts),
    }
}

/// Whether `name` is the name of a file, with no folder in it: no `/`,
/// no `..`, not an absolute path.
fn is_plain_file_name(name: &str) -> bool {
    Path::new(name)
        .file_name()
        .is_some_and(|file_name| file_name == name)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    /// A folder holding a file for each of `names`.
    fn folder_with(names: &[&str]) -> TempDir {
        let folder = TempDir::new().unwrap();
        for name in names {
            fs::write(folder.path().join(name), "{}").unwrap();
        }
        folder
    }

    /// The files a model in one weights file needs.
    const COMPLETE: [&str; 4] = [
        "config.json",
        "tokenizer.json",
        "tokenizer_config.json",
        "model.safetensors",
    ];

    /// An index that spreads three weights over two files.
    const INDEX: &str = r#"{
        "metadata": {"total_size": 1000},
        "weight_map": {
            "model.embed_tokens.weight": "model-00001-of-00002.safetensors",
            "model.norm.weight": "model-00002-of-00002.safetensors",
            "lm_head.weight": "model-00002-of-00002.safetensors"
        }
    }"#;

    fn missing(name: &str) -> Result<ModelFolder, InferenceError> {
        Err(Reason::MissingFiles(Some(name.to_owned())).into())
    }

    #[test]
    fn a_folder_with_its_files_and_one_weights_file_opens() {
        let folder = folder_with(&COMPLETE);

        let opened = ModelFolder::open(folder.path()).unwrap();

        assert_eq!(opened.weights(), [folder.path().join("model.safetensors")]);
    }

    #[test]
    fn a_folder_that_does_not_exist_is_not_found() {
        let folder = TempDir::new().unwrap();

        assert_eq!(
            ModelFolder::open(&folder.path().join("gone")).unwrap_err(),
            InferenceError::ModelNotFound
        );
    }

    #[test]
    fn a_file_where_the_folder_should_be_is_not_a_safetensors_model() {
        let folder = folder_with(&["model.gguf"]);

        assert_eq!(
            ModelFolder::open(&folder.path().join("model.gguf")).unwrap_err(),
            InferenceError::UnsupportedFormat
        );
    }

    #[test]
    fn each_file_the_folder_lacks_is_named() {
        for lacking in ["config.json", "tokenizer.json", "tokenizer_config.json"] {
            let names: Vec<&str> = COMPLETE
                .into_iter()
                .filter(|name| *name != lacking)
                .collect();
            let folder = folder_with(&names);

            assert_eq!(
                ModelFolder::open(folder.path()).unwrap_err(),
                missing(lacking).unwrap_err()
            );
        }
    }

    #[test]
    fn a_folder_without_weights_lacks_model_safetensors() {
        let folder = folder_with(&COMPLETE[..3]);

        assert_eq!(
            ModelFolder::open(folder.path()).unwrap_err(),
            missing("model.safetensors").unwrap_err()
        );
    }

    #[test]
    fn weights_spread_over_several_files_are_all_found_each_once() {
        let folder = folder_with(&[
            "config.json",
            "tokenizer.json",
            "tokenizer_config.json",
            "model-00001-of-00002.safetensors",
            "model-00002-of-00002.safetensors",
        ]);
        fs::write(folder.path().join("model.safetensors.index.json"), INDEX).unwrap();

        let opened = ModelFolder::open(folder.path()).unwrap();

        assert_eq!(
            opened.weights(),
            [
                folder.path().join("model-00001-of-00002.safetensors"),
                folder.path().join("model-00002-of-00002.safetensors"),
            ]
        );
    }

    #[test]
    fn a_part_of_the_weights_that_is_missing_is_named() {
        let folder = folder_with(&[
            "config.json",
            "tokenizer.json",
            "tokenizer_config.json",
            "model-00001-of-00002.safetensors",
        ]);
        fs::write(folder.path().join("model.safetensors.index.json"), INDEX).unwrap();

        assert_eq!(
            ModelFolder::open(folder.path()).unwrap_err(),
            missing("model-00002-of-00002.safetensors").unwrap_err()
        );
    }

    #[test]
    fn an_index_that_cannot_be_read_is_an_engine_failure() {
        let folder = folder_with(&COMPLETE[..3]);
        fs::write(
            folder.path().join("model.safetensors.index.json"),
            "not json",
        )
        .unwrap();

        assert!(matches!(
            ModelFolder::open(folder.path()),
            Err(InferenceError::EngineFailure(_))
        ));
    }

    #[test]
    fn an_index_that_names_a_file_outside_the_folder_is_refused() {
        let folder = folder_with(&COMPLETE[..3]);
        let index = r#"{"weight_map": {"lm_head.weight": "../elsewhere.safetensors"}}"#;
        fs::write(folder.path().join("model.safetensors.index.json"), index).unwrap();

        assert!(matches!(
            ModelFolder::open(folder.path()),
            Err(InferenceError::EngineFailure(text)) if text.contains("elsewhere")
        ));
    }

    #[test]
    fn a_file_of_the_folder_is_read_as_text() {
        let folder = folder_with(&COMPLETE);
        fs::write(
            folder.path().join("config.json"),
            r#"{"model_type": "qwen2"}"#,
        )
        .unwrap();
        let opened = ModelFolder::open(folder.path()).unwrap();

        assert_eq!(
            opened.read("config.json").unwrap(),
            r#"{"model_type": "qwen2"}"#
        );
    }

    #[test]
    fn an_optional_file_the_folder_lacks_is_none() {
        let folder = folder_with(&COMPLETE);
        let opened = ModelFolder::open(folder.path()).unwrap();

        assert_eq!(
            opened.read_optional("generation_config.json").unwrap(),
            None
        );
    }

    #[test]
    fn an_optional_file_the_folder_has_is_read() {
        let folder = folder_with(&COMPLETE);
        fs::write(folder.path().join("chat_template.jinja"), "{{ x }}").unwrap();
        let opened = ModelFolder::open(folder.path()).unwrap();

        assert_eq!(
            opened.read_optional("chat_template.jinja").unwrap(),
            Some("{{ x }}".to_owned())
        );
    }
}
