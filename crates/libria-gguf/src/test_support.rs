//! Headers of GGUF files for tests, so they need no model file.

// This module is test code that ships in the library, behind the
// `test-support` feature, so that other crates can use it.

use libria_domain::{CandidateForm, HeaderFacts, WeightsSize};

/// The type numbers GGUF writes before each metadata value.
pub mod value_type {
    /// An unsigned byte.
    pub const UINT8: u32 = 0;
    /// A signed 16-bit integer.
    pub const INT16: u32 = 3;
    /// An unsigned 32-bit integer.
    pub const UINT32: u32 = 4;
    /// A signed 32-bit integer.
    pub const INT32: u32 = 5;
    /// A 32-bit float.
    pub const FLOAT32: u32 = 6;
    /// A boolean, one byte.
    pub const BOOL: u32 = 7;
    /// A text.
    pub const STRING: u32 = 8;
    /// A list of values of one type.
    pub const ARRAY: u32 = 9;
    /// An unsigned 64-bit integer.
    pub const UINT64: u32 = 10;
}

/// The number GGUF gives 32-bit floats among the types of tensors.
const FLOAT32: u32 = 0;

/// Where a tensor may start: at a multiple of this many bytes.
const ALIGNMENT: u64 = 32;

/// The header of a GGUF file: metadata and tensor descriptions. Its tensors
/// come one after the other, of 32 bytes each unless told otherwise, as files
/// align them.
#[derive(Debug, Clone, Default)]
pub struct GgufBytes {
    metadata: Vec<u8>,
    metadata_count: u64,
    tensors: Vec<u8>,
    tensor_count: u64,
    /// The bytes the tensors described so far take, one after the other.
    tensor_bytes: u64,
}

impl GgufBytes {
    /// A header that says what `facts` hold.
    pub fn saying(facts: &HeaderFacts) -> Self {
        let mut header = Self::default();
        if let Some(architecture) = &facts.architecture {
            header = header.text("general.architecture", architecture);
        }
        if let Some(template) = &facts.chat_template {
            header = header.text("tokenizer.chat_template", template.source());
        }
        if facts.holds_layers {
            let WeightsSize { count, bytes } = facts.layer_weights;
            header = header.tensor_of_size("blk.0.attn_q.weight", FLOAT32, &[count], bytes);
        }
        for tensor_type in &facts.tensor_types {
            header = header.tensor_of_type(&format!("extra.{tensor_type}"), *tensor_type);
        }
        if facts.least_file_bytes > 0 {
            // Counted from the end of the header, so a little further.
            header = header.tensor_at("extra.last", FLOAT32, facts.least_file_bytes);
        }
        match facts.form {
            CandidateForm::Companion => header.text("general.type", "mmproj"),
            // The second part of a split model.
            CandidateForm::Incomplete => header.u32("split.no", 1).u32("split.count", 2),
            CandidateForm::Model => header.tensor("token_embd.weight"),
        }
    }

    /// Adds a text value.
    pub fn text(self, key: &str, value: &str) -> Self {
        let mut bytes = Vec::new();
        push_string(&mut bytes, value);
        self.value(key, value_type::STRING, &bytes)
    }

    /// Adds an unsigned 32-bit integer, the type GGUF files use for most
    /// counts.
    pub fn u32(self, key: &str, value: u32) -> Self {
        self.value(key, value_type::UINT32, &value.to_le_bytes())
    }

    /// Adds a list of texts, such as a vocabulary.
    pub fn texts(self, key: &str, values: &[&str]) -> Self {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&value_type::STRING.to_le_bytes());
        bytes.extend_from_slice(&(values.len() as u64).to_le_bytes());
        for value in values {
            push_string(&mut bytes, value);
        }
        self.value(key, value_type::ARRAY, &bytes)
    }

    /// Adds a list of unsigned 32-bit integers, such as one count per layer.
    pub fn u32s(self, key: &str, values: &[u32]) -> Self {
        let mut bytes = value_type::UINT32.to_le_bytes().to_vec();
        bytes.extend_from_slice(&(values.len() as u64).to_le_bytes());
        for value in values {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        self.value(key, value_type::ARRAY, &bytes)
    }

    /// Adds a list of booleans, such as one answer per layer.
    pub fn bools(self, key: &str, values: &[bool]) -> Self {
        let mut bytes = value_type::BOOL.to_le_bytes().to_vec();
        bytes.extend_from_slice(&(values.len() as u64).to_le_bytes());
        bytes.extend(values.iter().map(|value| u8::from(*value)));
        self.value(key, value_type::ARRAY, &bytes)
    }

    /// Adds a 32-bit float.
    pub fn f32(self, key: &str, value: f32) -> Self {
        self.value(key, value_type::FLOAT32, &value.to_le_bytes())
    }

    /// Adds a value of any type, given as the bytes that follow its type.
    pub fn value(mut self, key: &str, value_type: u32, bytes: &[u8]) -> Self {
        push_string(&mut self.metadata, key);
        self.metadata.extend_from_slice(&value_type.to_le_bytes());
        self.metadata.extend_from_slice(bytes);
        self.metadata_count += 1;
        self
    }

    /// Describes a tensor of four 32-bit floats named `name`.
    pub fn tensor(self, name: &str) -> Self {
        self.tensor_of_type(name, FLOAT32)
    }

    /// Describes a tensor of four numbers of the type GGUF gives the number
    /// `tensor_type`.
    pub fn tensor_of_type(self, name: &str, tensor_type: u32) -> Self {
        self.tensor_of_size(name, tensor_type, &[4], ALIGNMENT)
    }

    /// The same, for a tensor that starts `offset` bytes after the first.
    pub fn tensor_at(mut self, name: &str, tensor_type: u32, offset: u64) -> Self {
        self.describe(name, tensor_type, &[4], offset);
        self.tensor_bytes += ALIGNMENT;
        self
    }

    /// Describes a tensor of `dimensions` that takes `bytes` bytes, after
    /// those before it.
    pub fn tensor_of_size(
        mut self,
        name: &str,
        tensor_type: u32,
        dimensions: &[u64],
        bytes: u64,
    ) -> Self {
        self.describe(name, tensor_type, dimensions, self.tensor_bytes);
        self.tensor_bytes += bytes;
        self
    }

    fn describe(&mut self, name: &str, tensor_type: u32, dimensions: &[u64], offset: u64) {
        push_string(&mut self.tensors, name);
        self.tensors
            .extend_from_slice(&(dimensions.len() as u32).to_le_bytes());
        for dimension in dimensions {
            self.tensors.extend_from_slice(&dimension.to_le_bytes());
        }
        self.tensors.extend_from_slice(&tensor_type.to_le_bytes());
        self.tensors.extend_from_slice(&offset.to_le_bytes());
        self.tensor_count += 1;
    }

    /// The bytes of the header, in version 3 of the format.
    pub fn build(&self) -> Vec<u8> {
        let mut bytes = b"GGUF".to_vec();
        bytes.extend_from_slice(&3u32.to_le_bytes());
        bytes.extend_from_slice(&self.tensor_count.to_le_bytes());
        bytes.extend_from_slice(&self.metadata_count.to_le_bytes());
        bytes.extend_from_slice(&self.metadata);
        bytes.extend_from_slice(&self.tensors);
        bytes
    }

    /// The bytes of a whole file: the header, then its tensors, all zeros.
    pub fn build_file(&self) -> Vec<u8> {
        let mut bytes = self.build();
        let tensors = self.tensor_bytes as usize;
        bytes.resize(
            bytes.len().next_multiple_of(ALIGNMENT as usize) + tensors,
            0,
        );
        bytes
    }
}

/// Writes a text as GGUF does: its length in bytes, then its bytes.
fn push_string(bytes: &mut Vec<u8>, text: &str) {
    bytes.extend_from_slice(&(text.len() as u64).to_le_bytes());
    bytes.extend_from_slice(text.as_bytes());
}
