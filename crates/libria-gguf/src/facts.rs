//! What a header's values say of the model.

use std::collections::{HashMap, HashSet};

use libria_domain::{CandidateForm, ChatTemplate, HeaderFacts};

/// The values of a header, as the file gives them, that say something of
/// the model: its texts, its integers and its layers.
#[derive(Debug, Default)]
pub(crate) struct Values<'prefix> {
    texts: HashMap<&'prefix [u8], &'prefix [u8]>,
    integers: HashMap<&'prefix [u8], u64>,
    /// The numbers of the layers named "blk.<number>".
    layers: HashSet<u64>,
    /// Whether a tensor belongs to a layer, whatever comes before "blk".
    any_layer: bool,
}

impl<'prefix> Values<'prefix> {
    pub(crate) fn text(&mut self, key: &'prefix [u8], value: &'prefix [u8]) {
        self.texts.insert(key, value);
    }

    pub(crate) fn integer(&mut self, key: &'prefix [u8], value: u64) {
        self.integers.insert(key, value);
    }

    /// Takes note of the tensor `name`: each layer's tensors are named
    /// "blk.<number>.…", or "enc.blk.…" and "dec.blk.…" in the models that
    /// have two kinds of them.
    pub(crate) fn tensor(&mut self, name: &[u8]) {
        self.any_layer |= name.split(|byte| *byte == b'.').any(|part| part == b"blk");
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
            holds_layers: self.any_layer || self.is_split(),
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

    /// Whether the file is one that goes with a model, by the type it gives
    /// itself: any but "model", as llama.cpp's tools write "mmproj" for a
    /// vision projector, "adapter" and "imatrix". A file that gives none is
    /// a model, but for the older projectors.
    fn goes_with_a_model(&self, architecture: Option<&str>) -> bool {
        let file_type = self.text_at("general.type");
        architecture == Some("clip") || file_type.is_some_and(|file_type| file_type != "model")
    }

    /// Whether the model is split into several files, this one among them.
    fn is_split(&self) -> bool {
        self.integer_at("split.count")
            .is_some_and(|parts| parts > 1)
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
        if self.is_split() {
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
    use libria_domain::{CandidateForm, HeaderFacts};

    use crate::test_support::GgufBytes;
    use crate::{HeaderReading, read_header};

    fn facts(header: &GgufBytes) -> HeaderFacts {
        match read_header(&header.build()) {
            Ok(HeaderReading::Facts(facts)) => facts,
            other => panic!("not read: {other:?}"),
        }
    }

    fn form(header: &GgufBytes) -> CandidateForm {
        facts(header).form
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
        // T5 has layers that read and layers that write. The engine checks
        // such a file itself when it loads it.
        for layer in ["enc.blk.0.attn_q.weight", "dec.blk.0.attn_q.weight"] {
            let model = GgufBytes::default()
                .text("general.architecture", "t5")
                .u32("t5.block_count", 2)
                .tensor(layer);

            assert_eq!(form(&model), CandidateForm::Model, "{layer}");
            assert!(facts(&model).holds_layers, "{layer}");
        }
    }

    #[test]
    fn a_file_with_no_layer_says_so() {
        // The per-layer embeddings of Qwen3.8-Flash-Next, 28.8 GB published
        // apart: the header is the model's, the layers are elsewhere.
        let embeddings = model(48, 0, []).tensor("per_layer_token_embd.weight");
        // A tensor that only looks like a layer's.
        let lookalike = GgufBytes::default().tensor("blocks.0.attn.qkv_proj.weight");

        assert!(!facts(&embeddings).holds_layers);
        assert!(!facts(&lookalike).holds_layers);
        assert!(facts(&model(4, 0, 0..4)).holds_layers);
    }

    #[test]
    fn the_first_part_of_a_split_model_holds_the_layers_of_its_other_parts() {
        // Unsloth's first parts hold the header only.
        let first = model(48, 0, []).u32("split.no", 0).u32("split.count", 3);

        assert_eq!(form(&first), CandidateForm::Model);
        assert!(facts(&first).holds_layers);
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
        // The last one is no type known today: only a model is a model.
        for kind in ["mmproj", "adapter", "imatrix", "vocoder"] {
            let companion = model(4, 0, 0..4).text("general.type", kind);

            assert_eq!(form(&companion), CandidateForm::Companion, "{kind}");
        }
        let said = model(4, 0, 0..4).text("general.type", "model");
        let unsaid = model(4, 0, 0..4);
        assert_eq!(form(&said), CandidateForm::Model);
        assert_eq!(form(&unsaid), CandidateForm::Model);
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
