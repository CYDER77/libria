//! The configuration of a safetensors model (`config.json`): what it says of
//! the memory a conversation takes.

use libria_domain::{AttentionShape, ConversationMemory};
use serde::Deserialize;

/// The name of the file, at the root of the repository.
pub(crate) const FILE: &str = "config.json";

/// The bytes of each number a model keeps of a conversation: half precision,
/// in which LibrIA runs safetensors models. The few whose numbers outgrow it
/// take twice as much, which only their weights tell, once loaded.
const NUMBER_BYTES: u64 = 2;

/// The sizes of the model, by the names transformers gives them.
#[derive(Deserialize)]
struct Sizes {
    num_hidden_layers: Option<u64>,
    num_attention_heads: Option<u64>,
    num_key_value_heads: Option<u64>,
    head_dim: Option<u64>,
    hidden_size: Option<u64>,
    max_position_embeddings: Option<u32>,
}

/// What a conversation takes in the model whose configuration is `json`;
/// nothing is known when it cannot be read.
pub(crate) fn conversation_memory(json: &[u8]) -> ConversationMemory {
    let sizes: Sizes = match serde_json::from_slice(json) {
        Ok(sizes) => sizes,
        Err(error) => {
            tracing::info!("the configuration of a model cannot be read: {error}");
            return ConversationMemory::default();
        }
    };
    ConversationMemory {
        bytes_per_token: attention(&sizes).map(|shape| shape.bytes_per_token(NUMBER_BYTES)),
        trained_context: sizes.max_position_embeddings.filter(|tokens| *tokens > 0),
    }
}

fn attention(sizes: &Sizes) -> Option<AttentionShape> {
    let heads = sizes.num_attention_heads?;
    let share = || sizes.hidden_size?.checked_div(heads);
    Some(AttentionShape {
        layers: sizes.num_hidden_layers?,
        kept_heads: sizes.num_key_value_heads.unwrap_or(heads),
        head_size: sizes.head_dim.or_else(share)?,
    })
}
