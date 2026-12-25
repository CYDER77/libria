use std::num::NonZeroUsize;

use libria_domain::{RemoteModel, RepositoryId, Verdict};

use super::judge_repository::judge_found;
use crate::ApplicationError;
use crate::ports::{EngineDescription, ModelCatalog};

/// How many versions are given: enough to choose from, few enough to read.
const MOST_GIVEN: usize = 3;

/// How many versions the catalogue is asked for: more than are given, since
/// some may not run.
const ASKED: NonZeroUsize = match NonZeroUsize::new(10) {
    Some(count) => count,
    None => NonZeroUsize::MIN,
};

/// Use case: the user looks for GGUF versions of the safetensors model of
/// `repository`, which LibrIA cannot run, or runs less well: the few that come
/// first in the catalogue, the most downloaded, without those that `engine`,
/// the one of GGUF models, is known not to run. Empty when there are none.
///
/// A model already compressed (GPTQ, AWQ...) seldom has versions of its own,
/// and those of the model it was made from do as well. When both have some, the
/// most downloaded tell which are meant: a few are made from weights compressed
/// by someone else, but some models are published compressed by their own
/// author (DeepSeek's in FP8), and said to be made from a base model, which
/// does not chat. For a model that is not compressed, its own come first.
/// The catalogue goes by what publishers say of their own models: one trained
/// further and said to be a compressed version is given as such.
///
/// `has_token` tells whether the user has a token, for a gated version; it is
/// not called when there is none, since the keychain may ask to be unlocked.
pub fn gguf_versions(
    catalog: &dyn ModelCatalog,
    engine: &dyn EngineDescription,
    repository: &RepositoryId,
    has_token: &dyn Fn() -> bool,
) -> Result<Vec<RemoteModel>, ApplicationError> {
    let usable_versions_of = |original: &RepositoryId| {
        let versions = catalog.gguf_versions(original, ASKED)?;
        Ok::<Vec<RemoteModel>, ApplicationError>(
            versions
                .into_iter()
                .filter(|version| version.repository != *repository)
                .filter(|version| may_run(engine, version, has_token))
                .take(MOST_GIVEN)
                .collect(),
        )
    };
    let facts = catalog.facts(repository)?;
    let own = usable_versions_of(repository)?;
    let compressed = facts.safetensors.quantization_method.is_some();
    if !compressed && !own.is_empty() {
        return Ok(own);
    }
    let of_original = match &facts.quantized_from {
        Some(original) => usable_versions_of(original)?,
        None => Vec::new(),
    };
    Ok(if most_downloads(&of_original) > most_downloads(&own) {
        of_original
    } else {
        own
    })
}

/// The downloads of the most downloaded of `versions`, the first; `None`, less
/// than any number, when there are none.
fn most_downloads(versions: &[RemoteModel]) -> Option<u64> {
    versions.first().map(|version| version.downloads)
}

/// Whether nothing known of `version` says that LibrIA cannot run it.
fn may_run(
    engine: &dyn EngineDescription,
    version: &RemoteModel,
    has_token: &dyn Fn() -> bool,
) -> bool {
    let has_token = version.facts.gated && has_token();
    let found = judge_found(engine, version, has_token);
    !matches!(found.verdict, Verdict::Unusable(_))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use libria_domain::{
        CatalogTemplate, ChatTemplate, FormatFacts, ModelFormat, RepositoryFacts, RepositoryId,
    };

    use super::*;
    use crate::fakes::{FakeEngineDescription, FakeModelCatalog, gguf_abilities};
    use crate::ports::CatalogError;

    const ORIGINAL: &str = "Qwen/Qwen2.5-7B-Instruct";
    const COMPRESSED: &str = "Qwen/Qwen2.5-7B-Instruct-AWQ";

    fn id(id: &str) -> RepositoryId {
        RepositoryId::new(id).unwrap()
    }

    /// The safetensors repository `name`, made from `original` if any.
    fn safetensors(name: &str, original: Option<&str>) -> RemoteModel {
        RemoteModel {
            repository: id(name),
            licence: None,
            downloads: 1_000,
            formats: vec![ModelFormat::Safetensors],
            file_names: vec!["model.safetensors".to_owned()],
            facts: RepositoryFacts {
                quantized_from: original.map(id),
                ..RepositoryFacts::default()
            },
        }
    }

    /// The repository `name`, a GGUF version of `original` of the
    /// architecture `architecture`.
    fn version(name: &str, original: &str, architecture: &str) -> RemoteModel {
        let mut version = safetensors(name, Some(original));
        version.formats = vec![ModelFormat::Gguf];
        version.file_names = vec!["model-Q4_K_M.gguf".to_owned()];
        version.facts.gguf = FormatFacts {
            architecture: Some(architecture.to_owned()),
            chat_template: CatalogTemplate::Present(ChatTemplate::new("{{ messages }}")),
            ..FormatFacts::default()
        };
        version
    }

    /// The versions of `repository` in a catalogue of `models`, for a user
    /// without a token.
    fn versions_of(repository: &str, models: Vec<RemoteModel>) -> Vec<String> {
        gguf_versions(
            &FakeModelCatalog::with_models(models),
            &FakeEngineDescription::new(gguf_abilities()),
            &id(repository),
            &|| false,
        )
        .unwrap()
        .iter()
        .map(|model| model.repository.as_str().to_owned())
        .collect()
    }

    #[test]
    fn the_three_most_downloaded_versions_are_given() {
        let mut models = vec![safetensors(ORIGINAL, None)];
        models.extend(["a/1", "b/2", "c/3", "d/4"].map(|name| version(name, ORIGINAL, "qwen2")));

        assert_eq!(versions_of(ORIGINAL, models), ["a/1", "b/2", "c/3"]);
    }

    #[test]
    fn a_version_the_engine_does_not_run_leaves_its_place_to_the_next() {
        let models = vec![
            safetensors(ORIGINAL, None),
            version("a/Newer", ORIGINAL, "qwen9"),
            version("b/Runs", ORIGINAL, "qwen2"),
        ];

        assert_eq!(versions_of(ORIGINAL, models), ["b/Runs"]);
    }

    #[test]
    fn a_compressed_model_is_offered_the_versions_of_the_one_it_was_made_from() {
        let models = vec![
            safetensors(COMPRESSED, Some(ORIGINAL)),
            version("Qwen/Qwen2.5-7B-Instruct-GGUF", ORIGINAL, "qwen2"),
        ];

        assert_eq!(
            versions_of(COMPRESSED, models),
            ["Qwen/Qwen2.5-7B-Instruct-GGUF"]
        );
    }

    /// The repository [`COMPRESSED`], whose weights are compressed by AWQ.
    fn compressed() -> RemoteModel {
        let mut compressed = safetensors(COMPRESSED, Some(ORIGINAL));
        compressed.facts.safetensors.quantization_method = Some("awq".to_owned());
        compressed
    }

    /// `model`, downloaded `downloads` times.
    fn downloaded(downloads: u64, mut model: RemoteModel) -> RemoteModel {
        model.downloads = downloads;
        model
    }

    #[test]
    fn of_a_compressed_model_and_its_original_the_one_whose_versions_are_most_downloaded_wins() {
        let of_itself = |downloads| downloaded(downloads, version("a/Own", COMPRESSED, "qwen2"));
        let of_original = |downloads| downloaded(downloads, version("b/Orig", ORIGINAL, "qwen2"));
        let versions = |models: Vec<RemoteModel>| {
            versions_of(COMPRESSED, [vec![compressed()], models].concat())
        };

        // Qwen2.5-Coder-7B-Instruct-GPTQ-Int4: someone made one from its
        // GPTQ weights, when Qwen publishes those of the original.
        assert_eq!(versions(vec![of_original(900), of_itself(3)]), ["b/Orig"]);
        // DeepSeek-V3.1, published in FP8 and said to be made from its base
        // model, which does not chat.
        assert_eq!(versions(vec![of_itself(900), of_original(3)]), ["a/Own"]);
        // No one downloaded the only one yet.
        assert_eq!(versions(vec![of_itself(0)]), ["a/Own"]);
        assert_eq!(versions(vec![of_original(0)]), ["b/Orig"]);
    }

    #[test]
    fn the_versions_of_the_model_itself_come_before_those_of_the_one_it_was_made_from() {
        // SmolLM2-135M-Instruct is said to be compressed from its base model,
        // which does not chat.
        let models = vec![
            safetensors(
                "HuggingFaceTB/SmolLM2-Instruct",
                Some("HuggingFaceTB/SmolLM2"),
            ),
            version("a/SmolLM2-GGUF", "HuggingFaceTB/SmolLM2", "qwen2"),
            downloaded(
                3,
                version(
                    "b/SmolLM2-Instruct-GGUF",
                    "HuggingFaceTB/SmolLM2-Instruct",
                    "qwen2",
                ),
            ),
        ];

        assert_eq!(
            versions_of("HuggingFaceTB/SmolLM2-Instruct", models),
            ["b/SmolLM2-Instruct-GGUF"]
        );
    }

    #[test]
    fn a_repository_is_not_offered_in_its_own_place() {
        // Some publishers say of a model that it is made from itself.
        let itself = version(COMPRESSED, COMPRESSED, "qwen2");
        let sibling = version(COMPRESSED, ORIGINAL, "qwen2");

        assert!(versions_of(COMPRESSED, vec![itself]).is_empty());
        assert!(versions_of(COMPRESSED, vec![sibling]).is_empty());
    }

    #[test]
    fn a_gated_version_is_offered_only_to_a_user_with_a_token() {
        let mut gated = version("a/Gated", ORIGINAL, "qwen2");
        gated.facts.gated = true;
        let catalog = FakeModelCatalog::with_models(vec![safetensors(ORIGINAL, None), gated]);
        let count = |has_token: bool| {
            let engine = FakeEngineDescription::new(gguf_abilities());
            gguf_versions(&catalog, &engine, &id(ORIGINAL), &|| has_token)
                .unwrap()
                .len()
        };

        assert_eq!(count(false), 0);
        assert_eq!(count(true), 1);
    }

    #[test]
    fn whether_the_user_has_a_token_is_not_asked_without_a_gated_version() {
        let models = vec![
            safetensors(ORIGINAL, None),
            version("a/Open", ORIGINAL, "qwen2"),
        ];
        let asked = Cell::new(false);

        let versions = gguf_versions(
            &FakeModelCatalog::with_models(models),
            &FakeEngineDescription::new(gguf_abilities()),
            &id(ORIGINAL),
            &|| {
                asked.set(true);
                false
            },
        );

        assert_eq!(versions.unwrap().len(), 1);
        assert!(!asked.get());
    }

    #[test]
    fn a_model_no_one_made_a_version_of_has_none() {
        assert!(versions_of(ORIGINAL, vec![safetensors(ORIGINAL, None)]).is_empty());
    }

    #[test]
    fn a_catalogue_out_of_reach_is_an_error() {
        let versions = gguf_versions(
            &FakeModelCatalog::failing(CatalogError::Offline),
            &FakeEngineDescription::new(gguf_abilities()),
            &id(ORIGINAL),
            &|| false,
        );

        assert_eq!(versions, Err(CatalogError::Offline.into()));
    }
}
