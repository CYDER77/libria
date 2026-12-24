//! What a header's values say of the model.

use std::collections::{BTreeSet, HashMap, HashSet};

use libria_domain::{
    CandidateForm, ChatTemplate, ConversationMemory, HeaderFacts, SamplingSetting, WeightsSize,
};

/// The values of a header, as the file gives them, that say something of
/// the model: its texts, its integers and its layers.
#[derive(Debug, Default)]
pub(crate) struct Values<'prefix> {
    texts: HashMap<&'prefix [u8], &'prefix [u8]>,
    integers: HashMap<&'prefix [u8], u64>,
    /// The short lists of integers, such as one per layer.
    lists: HashMap<&'prefix [u8], Vec<u64>>,
    /// The names of all the values met, kept here or not.
    keys: HashSet<&'prefix [u8]>,
    /// The numbers of the layers named "blk.<number>".
    layers: HashSet<u64>,
    /// The tensors, in the order of the header.
    tensors: Vec<Tensor>,
}

/// What a header says of one tensor.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Tensor {
    /// Its type, as GGUF numbers them.
    pub(crate) tensor_type: u32,
    /// How many numbers it holds.
    pub(crate) count: u64,
    /// Where it starts, in bytes, counted from the first one.
    pub(crate) offset: u64,
    /// Whether it belongs to a layer.
    in_a_layer: bool,
}

impl Tensor {
    /// The tensor of `count` numbers of the type `tensor_type` that starts
    /// at `offset`, before its name says what it is part of.
    pub(crate) fn new(tensor_type: u32, count: u64, offset: u64) -> Self {
        Self {
            tensor_type,
            count,
            offset,
            in_a_layer: false,
        }
    }
}

/// Where a file may start a tensor when it does not say: at a multiple of
/// this many bytes.
const DEFAULT_ALIGNMENT: u64 = 32;

/// More layers than any model has: a damaged file may claim any number.
const MOST_LAYERS: usize = 4_096;

/// What the names of a model's vocabulary start with.
const VOCABULARY: &[u8] = b"tokenizer.";

/// The sampling settings a file may recommend, as GGUF names them.
const SAMPLING: [(&[u8], SamplingSetting); 4] = [
    (b"general.sampling.temp", SamplingSetting::Temperature),
    (b"general.sampling.top_k", SamplingSetting::TopK),
    (b"general.sampling.top_p", SamplingSetting::TopP),
    (b"general.sampling.min_p", SamplingSetting::MinP),
];

/// The bytes of a number that llama.cpp keeps of a conversation: 16 bits.
const KEPT_NUMBER_BYTES: u64 = 2;

impl<'prefix> Values<'prefix> {
    pub(crate) fn text(&mut self, key: &'prefix [u8], value: &'prefix [u8]) {
        self.texts.insert(key, value);
    }

    pub(crate) fn integer(&mut self, key: &'prefix [u8], value: u64) {
        self.integers.insert(key, value);
    }

    pub(crate) fn list(&mut self, key: &'prefix [u8], numbers: Vec<u64>) {
        self.lists.insert(key, numbers);
    }

    /// Takes note that the header has a value named `key`, whatever it is.
    pub(crate) fn key(&mut self, key: &'prefix [u8]) {
        self.keys.insert(key);
    }

    /// Whether the vocabulary has begun: the model's sizes, which files give
    /// first, are then all known.
    pub(crate) fn reached_the_vocabulary(&self) -> bool {
        self.keys.iter().any(|key| key.starts_with(VOCABULARY))
    }

    /// Takes note of `tensor`, named `name`. Each layer's tensors are named
    /// "blk.<number>.…", or "enc.blk.…" and "dec.blk.…" in the models that
    /// have two kinds of them.
    pub(crate) fn tensor(&mut self, name: &[u8], tensor: Tensor) {
        self.tensors.push(Tensor {
            in_a_layer: name.split(|byte| *byte == b'.').any(|part| part == b"blk"),
            ..tensor
        });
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
            conversation: self.conversation(),
            recommended_sampling: SAMPLING
                .into_iter()
                .filter(|(key, _)| self.keys.contains(key))
                .map(|(_, setting)| setting)
                .collect(),
            architecture,
            holds_layers: self.is_split() || self.tensors.iter().any(|tensor| tensor.in_a_layer),
            tensor_types: self.tensor_types(),
            layer_weights: self.layer_weights(),
            least_file_bytes: self.least_file_bytes(header_bytes),
            chat_template: self
                .text_at("tokenizer.chat_template")
                .map(ChatTemplate::new),
        }
    }

    /// What a conversation takes in the model.
    pub(crate) fn conversation(&self) -> ConversationMemory {
        let Some(architecture) = self.text_at("general.architecture") else {
            return ConversationMemory::default();
        };
        ConversationMemory {
            bytes_per_token: self.bytes_per_token(&architecture),
            trained_context: self
                .integer_at(&format!("{architecture}.context_length"))
                .and_then(|tokens| u32::try_from(tokens).ok())
                .filter(|tokens| *tokens > 0),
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

    /// The types of the tensors, each once.
    fn tensor_types(&self) -> Vec<u32> {
        let types: BTreeSet<u32> = self
            .tensors
            .iter()
            .map(|tensor| tensor.tensor_type)
            .collect();
        types.into_iter().collect()
    }

    /// How many numbers the tensors of the layers hold, and their bytes.
    ///
    /// A tensor ends where the next one starts, up to a few bytes that align
    /// it: no table of the types' sizes is needed, which llama.cpp extends
    /// now and then. The last one's end is not in the header: it is left out.
    fn layer_weights(&self) -> WeightsSize {
        let mut in_order = self.tensors.clone();
        in_order.sort_by_key(|tensor| tensor.offset);
        in_order
            .iter()
            .zip(in_order.iter().skip(1))
            .filter(|(tensor, _)| tensor.in_a_layer)
            .map(|(tensor, next)| WeightsSize {
                count: tensor.count,
                bytes: next.offset - tensor.offset,
            })
            .fold(WeightsSize::default(), WeightsSize::and)
    }

    /// The fewest bytes of a file with this header: the tensors start after
    /// it, at the first multiple of the file's alignment. How long the last
    /// one is, only its type tells, which the engine knows.
    fn least_file_bytes(&self, header_bytes: u64) -> u64 {
        let Some(last_tensor) = self.tensors.iter().map(|tensor| tensor.offset).max() else {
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

    /// The memory a token of the conversation takes: a key and a value for
    /// each head that has its own, in each layer that keeps every token.
    /// `None` when the header does not tell.
    fn bytes_per_token(&self, architecture: &str) -> Option<u64> {
        let of = |key: &str| self.integer_at(&format!("{architecture}.{key}"));
        let width = || of("embedding_length")?.checked_div(of("attention.head_count")?);
        let key = of("attention.key_length").or_else(width)?;
        let value = of("attention.value_length").or_else(width)?;
        Some(
            self.heads_keeping_all(architecture)?
                .saturating_mul(key.saturating_add(value))
                .saturating_mul(KEPT_NUMBER_BYTES),
        )
    }

    /// How many heads, over all the layers, keep something of every token.
    /// Some layers keep less: only the last tokens (a sliding window), or a
    /// memory whose size does not change (a recurrent layer).
    ///
    /// `None` when the header does not say which, as only llama.cpp's code
    /// knows it for some architectures.
    fn heads_keeping_all(&self, architecture: &str) -> Option<u64> {
        let named = |key: &str| format!("{architecture}.{key}");
        let layers = usize::try_from(self.integer_at(&named("block_count"))?)
            .ok()
            .filter(|layers| *layers <= MOST_LAYERS)?;
        let per_layer = self.lists.get(named("attention.head_count_kv").as_bytes());
        if per_layer.is_some_and(|heads| heads.len() < layers) {
            return None;
        }
        let same_for_all = self.integer_at(&named("attention.head_count_kv"));
        let heads_of = |layer: usize| match per_layer {
            Some(heads) => heads.get(layer).copied(),
            None => same_for_all,
        };
        let interval = self
            .integer_at(&named("full_attention_interval"))
            .and_then(|interval| usize::try_from(interval).ok());
        let slides = self
            .integer_at(&named("attention.sliding_window"))
            .is_some_and(|tokens| tokens > 0);
        let sliding = self
            .lists
            .get(named("attention.sliding_window_pattern").as_bytes());
        let loops = self.integer_at(&named("loop.count"));
        let looped = self
            .integer_at(&named("loop.start"))
            .zip(self.integer_at(&named("loop.end")));
        let recurrent = named("ssm.");
        let has_recurrent_layers = || {
            let mut keys = self.keys.iter();
            keys.any(|key| key.starts_with(recurrent.as_bytes()))
        };
        let untold = (slides && sliding.is_none_or(|pattern| pattern.len() < layers))
            // One count for all the layers does not say which are recurrent.
            || (interval.is_none() && per_layer.is_none() && has_recurrent_layers())
            || self.keys.contains(named("attention.key_length_mla").as_bytes())
            || (loops.is_some() && looped.is_none());
        if untold {
            return None;
        }
        let keeps_all = |layer: &usize| {
            let attends =
                interval.is_none_or(|interval| (layer + 1).checked_rem(interval) == Some(0));
            let slides = slides && sliding.is_some_and(|pattern| pattern.get(*layer) == Some(&1));
            attends && !slides
        };
        // A layer run several times keeps each token once per pass.
        let passes = |layer: usize| {
            let looped = looped.is_some_and(|(start, end)| (start..end).contains(&(layer as u64)));
            loops.filter(|_| looped).unwrap_or(1)
        };
        (0..layers)
            .filter(keeps_all)
            .try_fold(0, |sum: u64, layer| {
                let heads = heads_of(layer)?.saturating_mul(passes(layer));
                Some(sum.saturating_add(heads))
            })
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
    use libria_domain::{CandidateForm, HeaderFacts, SamplingSetting, WeightsSize};

    use crate::test_support::{GgufBytes, value_type};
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

    fn bytes_per_token(header: &GgufBytes) -> Option<u64> {
        facts(header).conversation.bytes_per_token
    }

    #[test]
    fn a_token_takes_a_key_and_a_value_of_16_bits_per_layer() {
        // 24 layers of 2 heads of 64 numbers, twice, on 2 bytes each.
        assert_eq!(bytes_per_token(&sized()), Some(24 * 2 * 64 * 2 * 2));

        // Gemma's heads are not a share of the model's width.
        let wide = sized()
            .u32("qwen2.attention.key_length", 256)
            .u32("qwen2.attention.value_length", 128);
        assert_eq!(bytes_per_token(&wide), Some(24 * 2 * (256 + 128) * 2));
    }

    #[test]
    fn a_layer_that_keeps_nothing_of_a_token_does_not_count() {
        // LFM3 gives each layer its own count of heads.
        let per_layer = sized().u32s("qwen2.attention.head_count_kv", &[0, 0, 4, 0, 4, 0]);
        let per_layer = per_layer.u32("qwen2.block_count", 6);

        assert_eq!(bytes_per_token(&per_layer), Some((4 + 4) * 64 * 2 * 2));
    }

    #[test]
    fn a_layer_that_reads_only_the_last_tokens_does_not_grow_with_the_conversation() {
        // Gemma 4: five layers of a sliding window, then one that reads all.
        let pattern = [true, true, true, true, true, false];
        let heads = [8, 8, 8, 8, 8, 1];
        let gemma = sized()
            .u32("qwen2.block_count", 6)
            .u32("qwen2.attention.sliding_window", 1_024)
            .bools("qwen2.attention.sliding_window_pattern", &pattern);

        assert_eq!(bytes_per_token(&gemma), Some(2 * 64 * 2 * 2));
        assert_eq!(
            bytes_per_token(&gemma.u32s("qwen2.attention.head_count_kv", &heads)),
            Some(64 * 2 * 2)
        );
    }

    #[test]
    fn a_layer_with_a_memory_of_its_own_size_does_not_grow_with_the_conversation() {
        // Qwen3.8: one layer of attention out of four.
        let hybrid = sized().u32("qwen2.full_attention_interval", 4);

        assert_eq!(bytes_per_token(&hybrid), Some(6 * 2 * 64 * 2 * 2));
    }

    #[test]
    fn a_layer_run_several_times_keeps_each_token_as_many_times() {
        // Inkling 2 goes three times through its layers 6 to 17.
        let looped = sized()
            .u32("qwen2.loop.count", 3)
            .u32("qwen2.loop.start", 6)
            .u32("qwen2.loop.end", 18);
        let without_its_bounds = sized().u32("qwen2.loop.count", 3);

        assert_eq!(
            bytes_per_token(&looped),
            Some((24 + 2 * 12) * 2 * 64 * 2 * 2)
        );
        assert_eq!(bytes_per_token(&without_its_bounds), None);
    }

    #[test]
    fn the_memory_of_a_token_is_not_guessed_from_a_header_that_does_not_tell_it() {
        let no_heads = GgufBytes::default()
            .text("general.architecture", "mamba")
            .u32("mamba.block_count", 24)
            .u32("mamba.embedding_length", 896);
        let no_architecture = GgufBytes::default().u32("qwen2.block_count", 24);
        let absurd = sized().u32("qwen2.attention.head_count", 0);
        // gpt-oss: which layers slide is written in llama.cpp only.
        let sliding = sized().u32("qwen2.attention.sliding_window", 128);
        // DeepSeek keeps a compressed form, which each build lays out as it
        // likes.
        let compressed = sized().u32("qwen2.attention.key_length_mla", 64);
        // Layers with a memory of their own, that it does not number.
        let recurrent = sized().u32("qwen2.ssm.state_size", 128);
        let too_few = sized().u32s("qwen2.attention.head_count_kv", &[2, 2]);

        for header in [
            no_heads,
            no_architecture,
            absurd,
            sliding,
            compressed,
            recurrent,
            too_few,
        ] {
            assert_eq!(bytes_per_token(&header), None, "{header:?}");
        }
    }

    #[test]
    fn a_damaged_count_of_layers_or_heads_costs_nothing_to_read() {
        let endless = sized().value(
            "qwen2.block_count",
            value_type::UINT64,
            &u64::MAX.to_le_bytes(),
        );
        let most = u64::MAX.to_le_bytes();
        let headed = sized().value("qwen2.attention.head_count_kv", value_type::UINT64, &most);

        assert_eq!(bytes_per_token(&endless), None);
        assert_eq!(bytes_per_token(&headed), Some(u64::MAX));
    }

    #[test]
    fn a_sliding_window_of_nothing_is_none() {
        let written = sized().u32("qwen2.attention.sliding_window", 0);

        assert_eq!(bytes_per_token(&written), bytes_per_token(&sized()));
    }

    #[test]
    fn the_longest_conversation_a_model_was_trained_on_is_read() {
        let trained = |tokens: u32| {
            let header = sized().u32("qwen2.context_length", tokens);
            facts(&header).conversation.trained_context
        };

        assert_eq!(trained(32_768), Some(32_768));
        // No model reads nothing.
        assert_eq!(trained(0), None);
        assert_eq!(facts(&sized()).conversation.trained_context, None);
    }

    #[test]
    fn the_sampling_settings_a_publisher_recommends_are_named() {
        // Qwen3.8's file, which says nothing of min_p.
        let qwen = sized()
            .f32("general.sampling.temp", 1.0)
            .f32("general.sampling.top_p", 0.95)
            .u32("general.sampling.top_k", 20);

        assert_eq!(
            facts(&qwen).recommended_sampling,
            [
                SamplingSetting::Temperature,
                SamplingSetting::TopK,
                SamplingSetting::TopP
            ]
        );
        assert_eq!(
            facts(&sized().f32("general.sampling.min_p", 0.0)).recommended_sampling,
            [SamplingSetting::MinP]
        );
        assert_eq!(facts(&sized()).recommended_sampling, []);
    }

    #[test]
    fn the_weights_of_the_layers_are_measured_without_the_others() {
        // The table of embeddings, kept finer, says nothing of the layers;
        // nor does the tensor that comes last, whose size is not told.
        let header = GgufBytes::default()
            .text("general.architecture", "qwen2")
            .tensor_of_size("token_embd.weight", 1, &[64, 1_000], 128_000)
            .tensor_of_size("blk.0.attn_q.weight", 12, &[64, 10], 192)
            .tensor_of_size("blk.0.ffn_up.weight", 12, &[64, 10, 2], 352)
            .tensor_of_size("blk.1.ffn_up.weight", 12, &[64, 10], 192);

        assert_eq!(
            facts(&header).layer_weights,
            WeightsSize {
                count: 640 + 1_280,
                bytes: 192 + 352,
            }
        );
    }

    #[test]
    fn the_size_of_a_tensor_ends_where_the_next_one_starts_whatever_their_order() {
        let header = GgufBytes::default()
            .tensor_at("output.weight", 0, 96)
            .tensor_at("blk.1.attn_q.weight", 0, 32)
            .tensor_at("blk.0.attn_q.weight", 0, 0);

        assert_eq!(
            facts(&header).layer_weights,
            WeightsSize {
                count: 4 + 4,
                bytes: 32 + 64,
            }
        );
    }

    #[test]
    fn a_header_without_layers_measures_nothing() {
        let first = GgufBytes::default()
            .text("general.architecture", "qwen2")
            .u32("split.count", 3);

        assert_eq!(facts(&first).layer_weights, WeightsSize::default());
        assert_eq!(
            facts(&GgufBytes::default().tensor("output.weight")).layer_weights,
            WeightsSize::default()
        );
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
