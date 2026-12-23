//! Reads the header of a GGUF file: its metadata and the names of its
//! tensors, without the weights that follow them.

use std::collections::{HashMap, HashSet};
use std::io::{self, BufReader, Read, Seek};
use std::ops::RangeInclusive;

/// What the header of a GGUF file says, as far as LibrIA needs it: its
/// short texts, its integers and the names of its tensors.
///
/// Long texts (a chat template) and lists (a vocabulary) are skipped
/// rather than kept, so reading a header takes little memory.
#[derive(Debug, Default)]
pub(crate) struct GgufHeader {
    texts: HashMap<String, String>,
    /// The keys of the texts too long to keep.
    long_texts: HashSet<String>,
    integers: HashMap<String, u64>,
    tensor_names: Vec<String>,
}

impl GgufHeader {
    /// The text stored under `key`, unless there is none or it is too long
    /// to have been kept.
    pub(crate) fn text(&self, key: &str) -> Option<&str> {
        self.texts.get(key).map(String::as_str)
    }

    /// Whether a text is stored under `key`, kept or not.
    pub(crate) fn has_text(&self, key: &str) -> bool {
        self.texts.contains_key(key) || self.long_texts.contains(key)
    }

    /// The integer stored under `key`, whatever its width, unless there is
    /// none or it is negative.
    pub(crate) fn integer(&self, key: &str) -> Option<u64> {
        self.integers.get(key).copied()
    }

    /// The names of the file's tensors, in the order the file lists them.
    pub(crate) fn tensor_names(&self) -> impl Iterator<Item = &str> {
        self.tensor_names.iter().map(String::as_str)
    }
}

/// The four bytes every GGUF file starts with.
const SIGNATURE: [u8; 4] = *b"GGUF";
/// The versions of the format this reader knows: the only ones llama.cpp
/// still reads.
const VERSIONS: RangeInclusive<u32> = 2..=3;
/// The longest text kept, in bytes: room for any key, architecture name or
/// tensor name (llama.cpp allows 64 bytes), but not for a chat template.
const MAX_KEPT_TEXT: u64 = 256;
/// The most dimensions a tensor has in llama.cpp.
const MAX_DIMENSIONS: u32 = 4;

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

/// Reads the header of the GGUF file `reader` holds, from where it is.
///
/// Fails with [`io::ErrorKind::InvalidData`] when it is not a GGUF header
/// of a version llama.cpp reads, and with an error of the reader when the
/// file ends too soon. The values not kept are skipped, not read, so even a
/// vocabulary of 250,000 words is passed over quickly.
pub(crate) fn read_header<R: Read + Seek>(reader: &mut BufReader<R>) -> io::Result<GgufHeader> {
    let mut fields = Fields { reader };
    if fields.bytes()? != SIGNATURE {
        return Err(invalid("not a GGUF file"));
    }
    if !VERSIONS.contains(&fields.u32()?) {
        return Err(invalid("a GGUF version llama.cpp does not read"));
    }
    let tensor_count = fields.u64()?;
    let metadata_count = fields.u64()?;
    let mut header = GgufHeader::default();
    for _ in 0..metadata_count {
        fields.metadata_into(&mut header)?;
    }
    for _ in 0..tensor_count {
        let name = fields.text()?;
        fields.skip_tensor_layout()?;
        header.tensor_names.extend(name);
    }
    Ok(header)
}

/// A metadata value, as far as it is kept.
enum Value {
    Text(String),
    LongText,
    Integer(u64),
    Skipped,
}

/// Reads the fields of a GGUF header one after the other: numbers in
/// little-endian order, and texts preceded by their length in bytes.
struct Fields<'reader, R> {
    reader: &'reader mut BufReader<R>,
}

impl<R: Read + Seek> Fields<'_, R> {
    /// One metadata entry, kept in `header` when it is a short text or a
    /// non-negative integer.
    fn metadata_into(&mut self, header: &mut GgufHeader) -> io::Result<()> {
        let key = self.text()?;
        let value_type = self.u32()?;
        let value = self.value(value_type)?;
        // A key too long to keep is none that LibrIA looks for.
        let Some(key) = key else {
            return Ok(());
        };
        match value {
            Value::Text(text) => {
                header.texts.insert(key, text);
            }
            Value::LongText => {
                header.long_texts.insert(key);
            }
            Value::Integer(integer) => {
                header.integers.insert(key, integer);
            }
            Value::Skipped => {}
        }
        Ok(())
    }

    fn value(&mut self, value_type: u32) -> io::Result<Value> {
        match value_type {
            STRING => Ok(self.text()?.map_or(Value::LongText, Value::Text)),
            ARRAY => {
                self.skip_array()?;
                Ok(Value::Skipped)
            }
            _ => self.scalar(value_type),
        }
    }

    /// A number or a boolean. Integers of every width are kept as one
    /// type, as a file may store a count in any of them.
    fn scalar(&mut self, value_type: u32) -> io::Result<Value> {
        let integer = match value_type {
            UINT8 => i128::from(u8::from_le_bytes(self.bytes()?)),
            INT8 => i128::from(i8::from_le_bytes(self.bytes()?)),
            UINT16 => i128::from(u16::from_le_bytes(self.bytes()?)),
            INT16 => i128::from(i16::from_le_bytes(self.bytes()?)),
            UINT32 => i128::from(self.u32()?),
            INT32 => i128::from(i32::from_le_bytes(self.bytes()?)),
            UINT64 => i128::from(self.u64()?),
            INT64 => i128::from(i64::from_le_bytes(self.bytes()?)),
            _ => {
                let size = scalar_size(value_type).ok_or_else(|| invalid("unknown value type"))?;
                self.skip(size)?;
                return Ok(Value::Skipped);
            }
        };
        Ok(u64::try_from(integer).map_or(Value::Skipped, Value::Integer))
    }

    fn skip_array(&mut self) -> io::Result<()> {
        let item_type = self.u32()?;
        let count = self.u64()?;
        if item_type == STRING {
            for _ in 0..count {
                let length = self.u64()?;
                self.skip(length)?;
            }
            return Ok(());
        }
        // A list of lists is refused, as llama.cpp does.
        let size = scalar_size(item_type).ok_or_else(|| invalid("unknown list item type"))?;
        let length = size
            .checked_mul(count)
            .ok_or_else(|| invalid("a list longer than any file"))?;
        self.skip(length)
    }

    /// Passes over what follows a tensor's name: its dimensions, its type
    /// and where its data starts. They are read rather than skipped, so a
    /// file that ends among them is noticed.
    fn skip_tensor_layout(&mut self) -> io::Result<()> {
        let dimensions = self.u32()?;
        if dimensions > MAX_DIMENSIONS {
            return Err(invalid("a tensor with too many dimensions"));
        }
        for _ in 0..dimensions {
            self.u64()?;
        }
        self.u32()?;
        self.u64()?;
        Ok(())
    }

    /// A text, or `None` when it is too long to keep or not UTF-8.
    fn text(&mut self) -> io::Result<Option<String>> {
        let length = self.u64()?;
        if length > MAX_KEPT_TEXT {
            self.skip(length)?;
            return Ok(None);
        }
        let length = usize::try_from(length).map_err(|_| invalid("a text too long"))?;
        let mut bytes = vec![0; length];
        self.reader.read_exact(&mut bytes)?;
        Ok(String::from_utf8(bytes).ok())
    }

    fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(self.bytes()?))
    }

    fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(self.bytes()?))
    }

    fn bytes<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let mut bytes = [0; N];
        self.reader.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    /// Moves `length` bytes on without reading them. Moving past the end
    /// of the file is noticed by the next read.
    fn skip(&mut self, length: u64) -> io::Result<()> {
        let offset = i64::try_from(length).map_err(|_| invalid("a length beyond any file"))?;
        // Unlike `seek`, this keeps the buffer when the bytes are already
        // in it, which matters for the many short words of a vocabulary.
        self.reader.seek_relative(offset)
    }
}

/// The size, in bytes, of a value of a fixed-size type; `None` for texts,
/// lists and unknown types.
fn scalar_size(value_type: u32) -> Option<u64> {
    match value_type {
        UINT8 | INT8 | BOOL => Some(1),
        UINT16 | INT16 => Some(2),
        UINT32 | INT32 | FLOAT32 => Some(4),
        UINT64 | INT64 | FLOAT64 => Some(8),
        _ => None,
    }
}

fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, ErrorKind};

    use super::*;
    use crate::test_files::{GgufBytes, gguf_type};

    fn read(bytes: Vec<u8>) -> io::Result<GgufHeader> {
        read_header(&mut BufReader::new(Cursor::new(bytes)))
    }

    #[test]
    fn a_header_gives_its_texts_its_integers_and_its_tensor_names() {
        let bytes = GgufBytes::default()
            .text("general.architecture", "qwen2")
            .u32("qwen2.block_count", 24)
            .value(
                "qwen2.context_length",
                gguf_type::UINT64,
                &32_768u64.to_le_bytes(),
            )
            .value("split.count", gguf_type::INT16, &3i16.to_le_bytes())
            .tensor("token_embd.weight")
            .tensor("blk.0.attn_q.weight")
            .build();

        let header = read(bytes).unwrap();

        assert_eq!(header.text("general.architecture"), Some("qwen2"));
        assert_eq!(header.integer("qwen2.block_count"), Some(24));
        assert_eq!(header.integer("qwen2.context_length"), Some(32_768));
        assert_eq!(header.integer("split.count"), Some(3));
        assert_eq!(header.text("general.name"), None);
        assert_eq!(
            header.tensor_names().collect::<Vec<_>>(),
            ["token_embd.weight", "blk.0.attn_q.weight"]
        );
    }

    #[test]
    fn the_values_not_kept_are_skipped_so_the_rest_is_read() {
        let mut numbers = gguf_type::INT32.to_le_bytes().to_vec();
        numbers.extend_from_slice(&3u64.to_le_bytes());
        for number in [1i32, 2, 3] {
            numbers.extend_from_slice(&number.to_le_bytes());
        }
        let bytes = GgufBytes::default()
            .texts("tokenizer.ggml.tokens", &["<|im_start|>", "Hello", "!"])
            .value("tokenizer.ggml.token_type", gguf_type::ARRAY, &numbers)
            .value(
                "qwen2.rope.freq_base",
                gguf_type::FLOAT32,
                &1e6f32.to_le_bytes(),
            )
            .value("tokenizer.ggml.add_bos_token", gguf_type::BOOL, &[0])
            .value("general.file_type", gguf_type::UINT8, &[15])
            .value("general.offset", gguf_type::INT32, &(-1i32).to_le_bytes())
            .text(
                "tokenizer.chat_template",
                &"{% for message in messages %}".repeat(200),
            )
            .text("general.architecture", "qwen2")
            .tensor("output.weight")
            .build();

        let header = read(bytes).unwrap();

        assert_eq!(header.text("tokenizer.chat_template"), None);
        assert_eq!(header.integer("general.file_type"), Some(15));
        assert_eq!(header.integer("general.offset"), None);
        assert_eq!(header.text("general.architecture"), Some("qwen2"));
        assert_eq!(header.tensor_names().collect::<Vec<_>>(), ["output.weight"]);
    }

    #[test]
    fn a_text_too_long_to_keep_is_still_known_to_be_there() {
        let bytes = GgufBytes::default()
            .text("tokenizer.chat_template", &"{{ message }}".repeat(200))
            .text("general.architecture", "qwen2")
            .u32("qwen2.block_count", 24)
            .build();

        let header = read(bytes).unwrap();

        assert!(header.has_text("tokenizer.chat_template"));
        assert!(header.has_text("general.architecture"));
        assert!(!header.has_text("qwen2.block_count"));
        assert!(!header.has_text("general.name"));
    }

    #[test]
    fn a_header_that_ends_too_soon_cannot_be_read() {
        let mut bytes = GgufBytes::default()
            .text("general.architecture", "qwen2")
            .tensor("output.weight")
            .build();
        bytes.truncate(bytes.len() - 3);

        assert_eq!(read(bytes).unwrap_err().kind(), ErrorKind::UnexpectedEof);
    }

    #[test]
    fn a_text_longer_than_the_file_cannot_be_read() {
        let mut bytes = GgufBytes::default().build();
        // One metadata value, whose key claims to be longer than any file.
        bytes[16..24].copy_from_slice(&1u64.to_le_bytes());
        bytes.extend_from_slice(&u64::MAX.to_le_bytes());

        assert!(read(bytes).is_err());
    }

    #[test]
    fn only_versions_2_and_3_of_the_format_are_read() {
        for version in [1u32, 4] {
            let mut bytes = GgufBytes::default().build();
            bytes[4..8].copy_from_slice(&version.to_le_bytes());

            assert_eq!(
                read(bytes).unwrap_err().kind(),
                ErrorKind::InvalidData,
                "version {version}"
            );
        }
    }

    #[test]
    fn a_file_that_is_not_gguf_cannot_be_read() {
        let mut bytes = GgufBytes::default().build();
        bytes[..4].copy_from_slice(b"GGML");

        assert_eq!(read(bytes).unwrap_err().kind(), ErrorKind::InvalidData);
    }
}
