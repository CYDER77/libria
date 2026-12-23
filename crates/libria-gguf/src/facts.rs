//! What a header's values say of the model.

use std::collections::{HashMap, HashSet};

use libria_domain::{CandidateForm, ChatTemplate, HeaderFacts};

/// The values of a header, as the file gives them, that say something of
/// the model: its texts, its integers and the numbers of its layers.
#[derive(Debug, Default)]
pub(crate) struct Values<'prefix> {
    texts: HashMap<&'prefix [u8], &'prefix [u8]>,
    integers: HashMap<&'prefix [u8], u64>,
    layers: HashSet<u64>,
}

impl<'prefix> Values<'prefix> {
    pub(crate) fn text(&mut self, key: &'prefix [u8], value: &'prefix [u8]) {
        self.texts.insert(key, value);
    }

    pub(crate) fn integer(&mut self, key: &'prefix [u8], value: u64) {
        self.integers.insert(key, value);
    }

    /// Takes note of the tensor `name`: each layer's tensors are named
    /// "blk.<number>.…".
    pub(crate) fn tensor(&mut self, name: &[u8]) {
        let layer: Option<u64> = name
            .strip_prefix(b"blk.")
            .and_then(|rest| rest.split(|byte| *byte == b'.').next())
            .and_then(|number| str::from_utf8(number).ok()?.parse().ok());
        self.layers.extend(layer);
    }

    /// What the values say of the model.
    pub(crate) fn facts(&self) -> HeaderFacts {
        let architecture = self.text_at("general.architecture");
        HeaderFacts {
            form: self.form(architecture.as_deref()),
            architecture,
            chat_template: self
                .text_at("tokenizer.chat_template")
                .map(ChatTemplate::new),
        }
    }

    fn form(&self, architecture: Option<&str>) -> CandidateForm {
        if self.goes_with_a_model(architecture) {
            CandidateForm::Companion
        } else if self.integer_at("split.no").is_some_and(|part| part > 0)
            || architecture.is_some_and(|architecture| self.lacks_layers(architecture))
        {
            CandidateForm::Incomplete
        } else {
            CandidateForm::Model
        }
    }

    /// Whether the file is a vision projector, a LoRA adapter or an
    /// importance matrix: the types of file, besides a model, that
    /// llama.cpp's tools write.
    fn goes_with_a_model(&self, architecture: Option<&str>) -> bool {
        let file_type = self.text_at("general.type");
        // The older projectors give no type.
        architecture == Some("clip")
            || matches!(file_type.as_deref(), Some("mmproj" | "adapter" | "imatrix"))
    }

    /// Whether some layers of the model are missing from the file: a
    /// multi-token prediction head, for example, published on its own. The
    /// header says how many layers there are, the last ones of them for
    /// multi-token prediction, which a model chats without.
    ///
    /// Only answers yes when sure: a file whose header misses these facts,
    /// or whose layers are named otherwise, is left to the engine.
    fn lacks_layers(&self, architecture: &str) -> bool {
        // The other parts of a split model hold the layers this one lacks.
        if self
            .integer_at("split.count")
            .is_some_and(|parts| parts > 1)
        {
            return false;
        }
        let Some(layers) = self.integer_at(&format!("{architecture}.block_count")) else {
            return false;
        };
        let prediction_layers = self
            .integer_at(&format!("{architecture}.nextn_predict_layers"))
            .unwrap_or(0);
        !self.layers.is_empty()
            && (0..layers.saturating_sub(prediction_layers))
                .any(|layer| !self.layers.contains(&layer))
    }

    /// The text stored under `key`, its bytes that are not UTF-8 replaced.
    fn text_at(&self, key: &str) -> Option<String> {
        self.texts
            .get(key.as_bytes())
            .map(|text| String::from_utf8_lossy(text).into_owned())
    }

    fn integer_at(&self, key: &str) -> Option<u64> {
        self.integers.get(key.as_bytes()).copied()
    }
}

#[cfg(test)]
mod tests {
    use libria_domain::CandidateForm;

    use crate::test_support::GgufBytes;
    use crate::{HeaderReading, read_header};

    fn form(header: &GgufBytes) -> CandidateForm {
        match read_header(&header.build()) {
            Ok(HeaderReading::Facts(facts)) => facts.form,
            other => panic!("not read: {other:?}"),
        }
    }

    /// The header of a model of `layers` layers, the last `mtp_layers` of
    /// them for multi-token prediction, holding the tensors of the layers
    /// `present` only.
    fn model(layers: u32, mtp_layers: u32, present: impl IntoIterator<Item = u32>) -> GgufBytes {
        let mut model = GgufBytes::default()
            .text("general.architecture", "qwen4exp")
            .u32("qwen4exp.block_count", layers)
            .u32("qwen4exp.nextn_predict_layers", mtp_layers)
            .tensor("token_embd.weight");
        for layer in present {
            model = model
                .tensor(&format!("blk.{layer}.attn_q.weight"))
                .tensor(&format!("blk.{layer}.ffn_up.weight"));
        }
        model.tensor("output.weight")
    }

    #[test]
    fn a_file_holding_every_layer_of_its_model_is_a_model() {
        assert_eq!(form(&model(4, 1, 0..4)), CandidateForm::Model);
    }

    #[test]
    fn a_file_without_its_multi_token_prediction_layers_is_a_model() {
        // llama.cpp skips these layers unless asked: a model chats without
        // them.
        assert_eq!(form(&model(4, 1, 0..3)), CandidateForm::Model);
    }

    #[test]
    fn a_file_holding_only_the_multi_token_prediction_layer_is_incomplete() {
        assert_eq!(form(&model(4, 1, [3])), CandidateForm::Incomplete);
    }

    #[test]
    fn a_file_missing_one_layer_is_incomplete() {
        assert_eq!(form(&model(4, 0, [0, 1, 3])), CandidateForm::Incomplete);
    }

    #[test]
    fn a_model_naming_its_layers_otherwise_is_not_said_incomplete() {
        // The engine checks such a file itself when it loads it.
        let model = GgufBytes::default()
            .text("general.architecture", "t5")
            .u32("t5.block_count", 2)
            .tensor("dec.blk.0.attn_q.weight");

        assert_eq!(form(&model), CandidateForm::Model);
    }

    #[test]
    fn the_first_part_of_a_split_model_stands_for_it() {
        // The other parts, beside it, hold the layers this one lacks.
        let first = model(4, 0, [0]).u32("split.no", 0).u32("split.count", 3);

        assert_eq!(form(&first), CandidateForm::Model);
    }

    #[test]
    fn a_later_part_of_a_split_model_is_incomplete() {
        // Only the first part holds the model's metadata, and llama.cpp
        // loads a split model by that one.
        let later = GgufBytes::default()
            .u32("split.no", 1)
            .u32("split.count", 3)
            .tensor("blk.2.attn_q.weight");

        assert_eq!(form(&later), CandidateForm::Incomplete);
    }

    #[test]
    fn files_that_go_with_a_model_say_so() {
        for kind in ["mmproj", "adapter", "imatrix"] {
            let companion = model(4, 0, 0..4).text("general.type", kind);

            assert_eq!(form(&companion), CandidateForm::Companion, "{kind}");
        }
        let model = model(4, 0, 0..4).text("general.type", "model");
        assert_eq!(form(&model), CandidateForm::Model);
    }

    #[test]
    fn a_vision_projector_is_known_by_its_architecture_too() {
        // The older ones give no type.
        let projector = GgufBytes::default()
            .text("general.architecture", "clip")
            .u32("clip.vision.block_count", 27)
            .tensor("v.blk.0.attn_q.weight");

        assert_eq!(form(&projector), CandidateForm::Companion);
    }
}
