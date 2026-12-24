use std::ops::RangeInclusive;

use libria_domain::{ConversationMemory, HeaderFacts};

use crate::facts::{Tensor, Values};

/// The longest header read, in bytes. Those of the models published today
/// take up to some twenty megabytes, nearly all of it vocabulary; a damaged
/// file can claim any length, and its reader must not fetch or hold it.
pub const MAX_HEADER_BYTES: u64 = 256 * 1024 * 1024;

/// What the first bytes of a GGUF file tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeaderReading {
    /// They hold the whole header, which says this.
    Facts(HeaderFacts),
    /// The header goes on for at least this many bytes more. A file that
    /// ends before them is cut or damaged. It may need more still once it
    /// has them, as lengths are only known when reached: a caller that asks
    /// for as many bytes again as it has, when that is more, gets to the
    /// end in a few steps.
    MoreNeeded(u64),
}

/// Why bytes are not the start of a GGUF file LibrIA reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum GgufError {
    /// They do not start with GGUF's signature.
    #[error("not a GGUF file")]
    NotGguf,
    /// The file is of a version of the format that llama.cpp does not read.
    #[error("version {0} of the GGUF format is not read")]
    UnsupportedVersion(u32),
    /// The header says something no GGUF header does.
    #[error("damaged GGUF header: {0}")]
    Damaged(&'static str),
}

/// Reads the header of a GGUF file from `prefix`, its first bytes: all of
/// them or only some, the weights included or not.
///
/// It starts over at each call and keeps nothing between two: the caller
/// holds the bytes.
pub fn read_header(prefix: &[u8]) -> Result<HeaderReading, GgufError> {
    let mut values = Values::default();
    match Fields::of(prefix).header_into(&mut values) {
        Ok(header_bytes) => Ok(HeaderReading::Facts(values.facts(header_bytes))),
        Err(Stop::Short(needed)) if needed > MAX_HEADER_BYTES => {
            Err(GgufError::Damaged("a length no header reaches"))
        }
        Err(Stop::Short(needed)) => Ok(HeaderReading::MoreNeeded(needed - prefix.len() as u64)),
        Err(Stop::Refused(error)) => Err(error),
    }
}

/// What a conversation takes in the model of the GGUF file that starts with
/// `prefix`, which need not hold the whole header: the sizes of a model come
/// before its vocabulary, the bulk of the header. Nothing is known (the
/// default) when `prefix` ends before the vocabulary starts, since a size
/// may be missing, or is no GGUF header.
pub fn read_conversation(prefix: &[u8]) -> ConversationMemory {
    let mut values = Values::default();
    match Fields::of(prefix).header_into(&mut values) {
        Err(Stop::Short(_)) if !values.reached_the_vocabulary() => ConversationMemory::default(),
        Ok(_) | Err(Stop::Short(_)) => values.conversation(),
        Err(Stop::Refused(_)) => ConversationMemory::default(),
    }
}

/// The four bytes every GGUF file starts with.
const SIGNATURE: &[u8] = b"GGUF";
/// The versions of the format this reader knows: the only ones llama.cpp
/// still reads.
const VERSIONS: RangeInclusive<u32> = 2..=3;
/// The longest list of numbers that is kept: one per layer of a model, of
/// which the largest has a hundred or two. A vocabulary has one per word.
const LONGEST_KEPT_LIST: u64 = 4_096;
/// The most dimensions a tensor has in llama.cpp.
const MAX_DIMENSIONS: u32 = 4;
/// The fewest bytes a metadata entry takes: the length of its key, its
/// type and a value of one byte.
const SMALLEST_ENTRY: u64 = 8 + 4 + 1;
/// The fewest bytes a tensor's description takes: the length of its name,
/// its number of dimensions, its type and where its data starts.
const SMALLEST_TENSOR: u64 = 8 + 4 + 4 + 8;
/// The fewest bytes a text takes: its length.
const SMALLEST_TEXT: u64 = 8;

// The type numbers GGUF writes before each metadata value.
const UINT8: u32 = 0;
const INT8: u32 = 1;
const UINT16: u32 = 2;
const INT16: u32 = 3;
const UINT32: u32 = 4;
const INT32: u32 = 5;
const FLOAT32: u32 = 6;
const BOOL: u32 = 7;
const STRING: u32 = 8;
const ARRAY: u32 = 9;
const UINT64: u32 = 10;
const INT64: u32 = 11;
const FLOAT64: u32 = 12;

/// Why the reading stops before the end of the header.
enum Stop {
    /// The header is at least this long, in bytes, and the prefix is not.
    Short(u64),
    Refused(GgufError),
}

fn damaged(reason: &'static str) -> Stop {
    Stop::Refused(GgufError::Damaged(reason))
}

/// Reads the fields of a GGUF header one after the other: numbers in
/// little-endian order, and texts preceded by their length in bytes.
struct Fields<'prefix> {
    prefix: &'prefix [u8],
    /// How many bytes were read.
    position: usize,
    /// The fewest bytes that follow the entry being read, from the counts
    /// already met.
    to_follow: u64,
    /// The same, for the items of the list being read.
    items_to_follow: u64,
}

impl<'prefix> Fields<'prefix> {
    fn of(prefix: &'prefix [u8]) -> Self {
        Self {
            prefix,
            position: 0,
            to_follow: 0,
            items_to_follow: 0,
        }
    }

    /// Reads the whole header into `values`, and gives how many bytes it
    /// takes.
    fn header_into(&mut self, values: &mut Values<'prefix>) -> Result<u64, Stop> {
        // A prefix shorter than the signature may already differ from it.
        let start = &self.prefix[..self.prefix.len().min(SIGNATURE.len())];
        if !SIGNATURE.starts_with(start) {
            return Err(Stop::Refused(GgufError::NotGguf));
        }
        // The version and the two counts.
        self.to_follow = 4 + 8 + 8;
        self.bytes(SIGNATURE.len() as u64)?;
        self.to_follow = 8 + 8;
        let version = self.u32()?;
        if !VERSIONS.contains(&version) {
            return Err(Stop::Refused(GgufError::UnsupportedVersion(version)));
        }
        self.to_follow = 8;
        let tensors = self.u64()?;
        self.to_follow = 0;
        let entries = self.u64()?;
        let smallest_tensors = tensors.saturating_mul(SMALLEST_TENSOR);
        for left in (0..entries).rev() {
            self.to_follow = left
                .saturating_mul(SMALLEST_ENTRY)
                .saturating_add(smallest_tensors);
            self.entry_into(values)?;
        }
        for left in (0..tensors).rev() {
            self.to_follow = left.saturating_mul(SMALLEST_TENSOR);
            let name = self.text()?;
            values.tensor(name, self.tensor_layout()?);
        }
        Ok(self.position as u64)
    }

    /// One metadata entry, kept in `values` when it is a text, a
    /// non-negative integer or a short list of them.
    fn entry_into(&mut self, values: &mut Values<'prefix>) -> Result<(), Stop> {
        let key = self.text()?;
        values.key(key);
        match self.u32()? {
            STRING => values.text(key, self.text()?),
            ARRAY => {
                if let Some(numbers) = self.list()? {
                    values.list(key, numbers);
                }
            }
            value_type => {
                if let Some(integer) = self.number(value_type)? {
                    values.integer(key, integer);
                }
            }
        }
        Ok(())
    }

    /// A number or a boolean: its value when it is a non-negative integer.
    /// Integers of every width are given as one type, as a file may store
    /// a count in any of them.
    fn number(&mut self, value_type: u32) -> Result<Option<u64>, Stop> {
        let integer = match value_type {
            UINT8 => i128::from(u8::from_le_bytes(self.array()?)),
            INT8 => i128::from(i8::from_le_bytes(self.array()?)),
            UINT16 => i128::from(u16::from_le_bytes(self.array()?)),
            INT16 => i128::from(i16::from_le_bytes(self.array()?)),
            UINT32 => i128::from(self.u32()?),
            INT32 => i128::from(i32::from_le_bytes(self.array()?)),
            UINT64 => i128::from(self.u64()?),
            INT64 => i128::from(i64::from_le_bytes(self.array()?)),
            _ => {
                let size = number_size(value_type).ok_or(damaged("a value of an unknown type"))?;
                self.bytes(size)?;
                return Ok(None);
            }
        };
        Ok(u64::try_from(integer).ok())
    }

    /// A list, passed over: given when it is a short one of non-negative
    /// integers, or of booleans, as 0 and 1.
    fn list(&mut self) -> Result<Option<Vec<u64>>, Stop> {
        let item_type = self.u32()?;
        let count = self.u64()?;
        if item_type == STRING {
            for left in (0..count).rev() {
                self.items_to_follow = left.saturating_mul(SMALLEST_TEXT);
                self.text()?;
            }
            return Ok(None);
        }
        // A list of lists is refused, as llama.cpp does.
        let size = number_size(item_type).ok_or(damaged("a list of an unknown type"))?;
        let mut items = Fields::of(self.bytes(size.saturating_mul(count))?);
        if count > LONGEST_KEPT_LIST {
            return Ok(None);
        }
        // Read as the number of one byte that a boolean is.
        let item_type = if item_type == BOOL { UINT8 } else { item_type };
        (0..count).map(|_| items.number(item_type)).collect()
    }

    /// What follows a tensor's name: its dimensions, then its type and where
    /// its data starts, counted from the first tensor's.
    fn tensor_layout(&mut self) -> Result<Tensor, Stop> {
        let dimensions = self.u32()?;
        if dimensions > MAX_DIMENSIONS {
            return Err(damaged("a tensor with too many dimensions"));
        }
        let mut count = 1u64;
        for _ in 0..dimensions {
            // A damaged file may claim any: such a count only misleads the
            // level of quality.
            count = count.saturating_mul(self.u64()?);
        }
        Ok(Tensor::new(self.u32()?, count, self.u64()?))
    }

    /// The bytes of a text, which should be UTF-8.
    fn text(&mut self) -> Result<&'prefix [u8], Stop> {
        let length = self.u64()?;
        self.bytes(length)
    }

    fn u32(&mut self) -> Result<u32, Stop> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    fn u64(&mut self) -> Result<u64, Stop> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Stop> {
        let mut array = [0; N];
        array.copy_from_slice(self.bytes(N as u64)?);
        Ok(array)
    }

    /// The next `length` bytes, or how long the header is at least when the
    /// prefix ends before them.
    fn bytes(&mut self, length: u64) -> Result<&'prefix [u8], Stop> {
        let rest = &self.prefix[self.position..];
        let taken = usize::try_from(length)
            .ok()
            .and_then(|length| rest.get(..length));
        let Some(taken) = taken else {
            return Err(Stop::Short(
                (self.position as u64)
                    .saturating_add(length)
                    .saturating_add(self.items_to_follow)
                    .saturating_add(self.to_follow),
            ));
        };
        self.position += taken.len();
        Ok(taken)
    }
}

/// The size, in bytes, of a number or a boolean; `None` for texts, lists
/// and unknown types.
fn number_size(value_type: u32) -> Option<u64> {
    match value_type {
        UINT8 | INT8 | BOOL => Some(1),
        UINT16 | INT16 => Some(2),
        UINT32 | INT32 | FLOAT32 => Some(4),
        UINT64 | INT64 | FLOAT64 => Some(8),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use libria_domain::{CandidateForm, ChatTemplate, ConversationMemory, WeightsSize};

    use super::*;
    use crate::test_support::{GgufBytes, value_type};

    const TEMPLATE: &str = "{% for message in messages %}{{ message.content }}{% endfor %}";

    /// What `header` says, all of its bytes given at once.
    fn facts(header: &GgufBytes) -> HeaderFacts {
        match read_header(&header.build()) {
            Ok(HeaderReading::Facts(facts)) => facts,
            other => panic!("not read: {other:?}"),
        }
    }

    fn more_needed(prefix: &[u8]) -> u64 {
        match read_header(prefix) {
            Ok(HeaderReading::MoreNeeded(more)) => more,
            other => panic!("nothing more needed: {other:?}"),
        }
    }

    /// The header of a small model, with a value of each kind.
    fn a_model() -> GgufBytes {
        let mut numbers = value_type::INT32.to_le_bytes().to_vec();
        numbers.extend_from_slice(&3u64.to_le_bytes());
        numbers.extend_from_slice(&[0; 12]);
        GgufBytes::default()
            .texts("tokenizer.ggml.tokens", &["<|im_start|>", "Hello", "!"])
            .value("tokenizer.ggml.token_type", value_type::ARRAY, &numbers)
            .value(
                "qwen2.rope.freq_base",
                value_type::FLOAT32,
                &1e6f32.to_le_bytes(),
            )
            .value("tokenizer.ggml.add_bos_token", value_type::BOOL, &[0])
            .value("general.file_type", value_type::UINT8, &[15])
            .value("general.offset", value_type::INT32, &(-1i32).to_le_bytes())
            .text("tokenizer.chat_template", TEMPLATE)
            .text("general.architecture", "qwen2")
            .u32("qwen2.block_count", 1)
            .tensor("blk.0.attn_q.weight")
            .tensor("output.weight")
    }

    #[test]
    fn a_header_gives_the_architecture_and_the_chat_template() {
        assert_eq!(
            facts(&a_model()),
            HeaderFacts {
                form: CandidateForm::Model,
                architecture: Some("qwen2".to_owned()),
                holds_layers: true,
                tensor_types: vec![0],
                layer_weights: WeightsSize {
                    count: 4,
                    bytes: 32,
                },
                least_file_bytes: a_model().build().len().next_multiple_of(32) as u64 + 32,
                conversation: ConversationMemory::default(),
                recommended_sampling: Vec::new(),
                chat_template: Some(ChatTemplate::new(TEMPLATE)),
            }
        );
    }

    #[test]
    fn a_header_that_says_nothing_of_a_model_is_still_read() {
        assert_eq!(
            facts(&GgufBytes::default().tensor("blocks.0.attn.qkv_proj.weight")),
            HeaderFacts {
                form: CandidateForm::Model,
                architecture: None,
                holds_layers: false,
                tensor_types: vec![0],
                layer_weights: WeightsSize::default(),
                // The header takes 86 bytes; the tensor starts at the next
                // multiple of 32.
                least_file_bytes: 96,
                conversation: ConversationMemory::default(),
                recommended_sampling: Vec::new(),
                chat_template: None,
            }
        );
    }

    /// The start of a real header: the model's sizes, then its vocabulary.
    fn with_a_vocabulary(sizes: GgufBytes) -> Vec<u8> {
        let words = vec!["word"; 1_000];
        sizes
            .text("tokenizer.ggml.model", "gpt2")
            .texts("tokenizer.ggml.tokens", &words)
            .build()
    }

    #[test]
    fn what_a_conversation_takes_is_known_before_the_vocabulary_is_read() {
        let sizes = GgufBytes::default()
            .text("general.architecture", "qwen2")
            .u32("qwen2.context_length", 32_768)
            .u32("qwen2.block_count", 24)
            .u32("qwen2.attention.head_count_kv", 2)
            .u32("qwen2.attention.key_length", 64)
            .u32("qwen2.attention.value_length", 64);
        let bytes = with_a_vocabulary(sizes);
        let whole = ConversationMemory {
            bytes_per_token: Some(24 * 2 * 128 * 2),
            trained_context: Some(32_768),
        };

        assert_eq!(read_conversation(&bytes), whole);
        assert_eq!(read_conversation(&bytes[..1_000]), whole);
    }

    #[test]
    fn what_a_conversation_takes_is_not_guessed_from_part_of_the_sizes() {
        // Cut before the pattern that says which layers slide, or in bytes
        // that are no header.
        let sizes = GgufBytes::default()
            .text("general.architecture", "qwen2")
            .u32("qwen2.context_length", 32_768)
            .u32("qwen2.block_count", 2)
            .u32("qwen2.attention.head_count_kv", 2);
        let bytes = with_a_vocabulary(sizes);
        let vocabulary = bytes.windows(9).position(|at| at == b"tokenizer").unwrap();

        for start in [&bytes[..vocabulary], &b"PK\x03\x04"[..], b""] {
            assert_eq!(read_conversation(start), ConversationMemory::default());
        }
    }

    #[test]
    fn a_long_chat_template_is_given_whole() {
        let template = "{{ message }}\n".repeat(3_000);
        let header = GgufBytes::default().text("tokenizer.chat_template", &template);

        assert_eq!(
            facts(&header).chat_template,
            Some(ChatTemplate::new(template))
        );
    }

    #[test]
    fn what_follows_the_header_is_not_read() {
        let mut bytes = a_model().build();
        let header_alone = read_header(&bytes);
        bytes.extend_from_slice(&[0xff; 64]);

        assert_eq!(read_header(&bytes), header_alone);
    }

    #[test]
    fn a_header_cut_anywhere_needs_more_bytes_never_more_than_it_lacks() {
        let bytes = a_model().build();

        for length in 0..bytes.len() {
            let more = more_needed(&bytes[..length]);

            let lacking = (bytes.len() - length) as u64;
            assert!(
                (1..=lacking).contains(&more),
                "{more} asked for after {length} bytes, {lacking} lacking"
            );
        }
    }

    #[test]
    fn asking_for_what_is_needed_always_ends_with_the_facts() {
        let bytes = a_model().build();
        let mut length = 0;
        let mut steps = 0;

        while let Ok(HeaderReading::MoreNeeded(more)) = read_header(&bytes[..length]) {
            length += usize::try_from(more).unwrap();
            steps += 1;
        }

        assert_eq!(length, bytes.len());
        // Far fewer than one per value: what is sure to follow is counted.
        assert!(steps < 20, "{steps} steps");
    }

    #[test]
    fn the_words_left_in_a_vocabulary_are_counted_in_what_is_needed() {
        let words = vec!["word"; 1_000];
        let bytes = GgufBytes::default().texts("tokenizer.ggml.tokens", &words);
        let bytes = bytes.build();

        // Each word takes at least the eight bytes of its length.
        assert!(more_needed(&bytes[..200]) > 900 * 8);
    }

    #[test]
    fn bytes_that_do_not_start_like_gguf_are_refused_from_the_first_one() {
        for start in [&b"PK\x03\x04 a zip archive"[..], b"GGML", b"G\0", b"{"] {
            assert_eq!(read_header(start), Err(GgufError::NotGguf), "{start:?}");
        }
    }

    #[test]
    fn only_versions_2_and_3_of_the_format_are_read() {
        let mut bytes = a_model().build();
        for (version, read) in [(1u32, false), (2, true), (3, true), (4, false)] {
            bytes[4..8].copy_from_slice(&version.to_le_bytes());

            let reading = read_header(&bytes);

            if read {
                assert!(reading.is_ok(), "version {version}");
            } else {
                assert_eq!(reading, Err(GgufError::UnsupportedVersion(version)));
            }
        }
    }

    #[test]
    fn a_length_no_header_reaches_is_damage_not_a_need() {
        // One value whose key claims a length: beyond any file, then beyond
        // any header.
        for length in [u64::MAX, MAX_HEADER_BYTES] {
            let mut bytes = GgufBytes::default().build();
            bytes[16..24].copy_from_slice(&1u64.to_le_bytes());
            bytes.extend_from_slice(&length.to_le_bytes());

            assert!(
                matches!(read_header(&bytes), Err(GgufError::Damaged(_))),
                "length {length}"
            );
        }
    }

    #[test]
    fn counts_no_header_reaches_are_damage_not_a_need() {
        // " and the rest" where the counts should be.
        let bytes = b"GGUF\x03\x00\x00\x00 and the rest of a text";

        assert!(matches!(read_header(bytes), Err(GgufError::Damaged(_))));
    }

    #[test]
    fn a_value_of_an_unknown_type_is_damage() {
        let unknown = GgufBytes::default().value("general.new", 13, &[0; 8]);
        let mut list_of_lists = value_type::ARRAY.to_le_bytes().to_vec();
        list_of_lists.extend_from_slice(&1u64.to_le_bytes());
        let list_of_lists =
            GgufBytes::default().value("general.lists", value_type::ARRAY, &list_of_lists);

        for header in [unknown, list_of_lists] {
            assert!(matches!(
                read_header(&header.build()),
                Err(GgufError::Damaged(_))
            ));
        }
    }

    #[test]
    fn a_tensor_with_too_many_dimensions_is_damage() {
        let mut bytes = GgufBytes::default().tensor("w").build();
        // After the signature, version and counts, the name takes 9 bytes.
        bytes[33..37].copy_from_slice(&5u32.to_le_bytes());

        assert!(matches!(read_header(&bytes), Err(GgufError::Damaged(_))));
    }
}
