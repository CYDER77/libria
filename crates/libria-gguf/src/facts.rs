//! What a header's values say of the model.

use std::collections::{BTreeSet, HashMap, HashSet};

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
    /// The types of the tensors, as GGUF numbers them.
    tensor_types: BTreeSet<u32>,
    /// Where the last tensor starts, counted from the first one; `None`
    /// without tensors.
    last_tensor: Option<u64>,
}

/// Where a file may start a tensor when it does not say: at a multiple of
/// this many bytes.
const DEFAULT_ALIGNMENT: u64 = 32;

/// The bytes of a number that llama.cpp keeps of a conversation: 16 bits.
const KEPT_NUMBER_BYTES: u64 = 2;

impl<'prefix> Values<'prefix> {
    pub(crate) fn text(&mut self, key: &'prefix [u8], value: &'prefix [u8]) {
        self.texts.insert(key, value);
    }

    pub(crate) fn integer(&mut self, key: &'prefix [u8], value: u64) {
        self.integers.insert(key, value);
    }

    /// Takes note of the tensor `name`, of the type GGUF numbers
    /// `tensor_type`, which starts `offset` bytes after the first one. Each
    /// layer's tensors are named "blk.<number>.…", or "enc.blk.…" and
    /// "dec.blk.…" in the models that have two kinds of them.
    pub(crate) fn tensor(&mut self, name: &[u8], tensor_type: u32, offset: u64) {
        self.tensor_types.insert(tensor_type);
        self.last_tensor = self.last_tensor.max(Some(offset));
        self.any_layer |= name.split(|byte| *byte == b'.').any(|part| part == b"blk");
        let layer: Option<u64> = name
            .strip_prefix(b"blk.")
            .and_then(|rest| rest.split(|byte| *byte == b'.').next())
            .and_then(|number| str::from_utf8(number).ok()?.parse().ok());
        self.layers.extend(layer);
    }

    /// What the values, read in a header of `header_bytes` bytes, say of
    /// the model.
    pub(crate) fn facts(&self, header_bytes: u64) -> HeaderFacts {
        let architecture = self.text_at("general.architecture");
        HeaderFacts {
            form: self.form(architecture.as_deref()),
            bytes_per_token: architecture
                .as_deref()
                .and_then(|architecture| self.bytes_per_token(architecture))
                .unwrap_or(0),
            architecture,
            holds_layers: self.any_layer || self.is_split(),
            tensor_types: self.tensor_types.iter().copied().collect(),
            least_file_bytes: self.least_file_bytes(header_bytes),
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

    /// The fewest bytes of a file with this header: the tensors start after
    /// it, at the first multiple of the file's alignment. How long the last
    /// one is, only its type tells, which the engine knows.
    fn least_file_bytes(&self, header_bytes: u64) -> u64 {
        let Some(last_tensor) = self.last_tensor else {
            return header_bytes;
        };
        let alignment = self
            .integer_at("general.alignment")
            .filter(|alignment| *alignment > 0)
            .unwrap_or(DEFAULT_ALIGNMENT);
        header_bytes
            .div_ceil(alignment)
            .saturating_mul(alignment)
            .saturating_add(last_tensor)
    }

    /// The memory a token of the conversation takes: in each layer, a key
    /// and a value for each head that has its own. `None` when the header
    /// does not tell, or counts the heads of each layer apart, as when some
    /// layers keep nothing.
    fn bytes_per_token(&self, architecture: &str) -> Option<u64> {
        let of = |key: &str| self.integer_at(&format!("{architecture}.{key}"));
        let heads = of("attention.head_count_kv")?;
        let width = || of("embedding_length")?.checked_div(of("attention.head_count")?);
        let key = of("attention.key_length").or_else(width)?;
        let value = of("attention.value_length").or_else(width)?;
        Some(
            of("block_count")?
                .saturating_mul(heads)
                .saturating_mul(key.saturating_add(value))
                .saturating_mul(KEPT_NUMBER_BYTES),
        )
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
    fn the_types_of_the_weights_are_given_once_each() {
        let model = GgufBytes::default()
            .tensor_of_type("a", 145)
            .tensor_of_type("b", 12)
            .tensor_of_type("c", 145)
            .tensor_of_type("d", 0);

        assert_eq!(facts(&model).tensor_types, [0, 12, 145]);
    }

    #[test]
    fn a_file_reaches_at_least_to_where_its_last_tensor_starts() {
        // Not always the last one described.
        let model = GgufBytes::default()
            .tensor_at("a", 0, 0)
            .tensor_at("b", 0, 4_096)
            .tensor_at("c", 0, 1_024);
        let header = model.build().len() as u64;

        let least = facts(&model).least_file_bytes;

        assert_eq!(least, header.next_multiple_of(32) + 4_096);
        // The file may align its tensors otherwise.
        let model = model.u32("general.alignment", 4_096);
        assert_eq!(facts(&model).least_file_bytes, 2 * 4_096);
        // Nonsense is no reason to fail.
        let model = GgufBytes::default()
            .u32("general.alignment", 0)
            .tensor_at("a", 0, u64::MAX);
        assert_eq!(facts(&model).least_file_bytes, u64::MAX);
    }

    #[test]
    fn a_file_without_tensors_ends_with_its_header_at_the_soonest() {
        let header = GgufBytes::default().text("general.architecture", "qwen2");

        let least = facts(&header).least_file_bytes;

        assert_eq!(least, header.build().len() as u64);
    }

    /// The values of Qwen2.5 0.5B that tell the memory of a conversation.
    fn sized() -> GgufBytes {
        GgufBytes::default()
            .text("general.architecture", "qwen2")
            .u32("qwen2.block_count", 24)
            .u32("qwen2.embedding_length", 896)
            .u32("qwen2.attention.head_count", 14)
            .u32("qwen2.attention.head_count_kv", 2)
    }

    #[test]
    fn a_token_takes_a_key_and_a_value_of_16_bits_per_layer() {
        // 24 layers of 2 heads of 64 numbers, twice, on 2 bytes each.
        assert_eq!(facts(&sized()).bytes_per_token, 24 * 2 * 64 * 2 * 2);

        // Gemma's heads are not a share of the model's width.
        let wide = sized()
            .u32("qwen2.attention.key_length", 256)
            .u32("qwen2.attention.value_length", 128);
        assert_eq!(facts(&wide).bytes_per_token, 24 * 2 * (256 + 128) * 2);
    }

    #[test]
    fn the_memory_of_a_token_is_not_guessed_from_a_header_that_does_not_tell_it() {
        let no_heads = GgufBytes::default()
            .text("general.architecture", "mamba")
            .u32("mamba.block_count", 24)
            .u32("mamba.embedding_length", 896);
        // Some layers of this one keep nothing: one count per layer.
        let mut counts = 4u32.to_le_bytes().to_vec();
        counts.extend_from_slice(&2u64.to_le_bytes());
        counts.extend_from_slice(&[0, 0, 0, 0, 8, 0, 0, 0]);
        let per_layer = GgufBytes::default()
            .text("general.architecture", "lfm2")
            .u32("lfm2.block_count", 2)
            .u32("lfm2.embedding_length", 1_024)
            .u32("lfm2.attention.head_count", 16)
            .value("lfm2.attention.head_count_kv", 9, &counts);
        let no_architecture = GgufBytes::default().u32("qwen2.block_count", 24);
        let absurd = sized().u32("qwen2.attention.head_count", 0);

        for header in [no_heads, per_layer, no_architecture, absurd] {
            assert_eq!(facts(&header).bytes_per_token, 0, "{header:?}");
        }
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
