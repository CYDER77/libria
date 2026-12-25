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

/// The settings of a model, where those of the part that writes text are
/// apart in one that also reads images.
#[derive(Deserialize)]
struct Config {
    text_config: Option<Sizes>,
    #[serde(flatten)]
    sizes: Sizes,
}

/// The sizes of the model, by the names transformers gives them.
#[derive(Deserialize)]
struct Sizes {
    num_hidden_layers: Option<u64>,
    num_attention_heads: Option<u64>,
    num_key_value_heads: Option<u64>,
    head_dim: Option<u64>,
    hidden_size: Option<u64>,
    max_position_embeddings: Option<u32>,
    /// How each layer looks at the conversation, for the models whose layers
    /// do not all look at the whole of it.
    layer_types: Option<Vec<String>>,
}

/// What `layer_types` calls a layer that looks at the whole conversation.
/// The others keep as much however long it gets.
const LOOKS_AT_ALL: &str = "full_attention";

/// What a conversation takes in the model whose configuration is `json`;
/// nothing is known when it cannot be read.
pub(crate) fn conversation_memory(json: &[u8]) -> ConversationMemory {
    let sizes = match serde_json::from_slice::<Config>(json) {
        Ok(config) => config.text_config.unwrap_or(config.sizes),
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
    let growing = sizes.layer_types.as_ref().map(|layers| {
        let all = layers.iter().filter(|layer| *layer == LOOKS_AT_ALL);
        u64::try_from(all.count()).unwrap_or(u64::MAX)
    });
    Some(AttentionShape {
        layers: growing.or(sizes.num_hidden_layers)?,
        kept_heads: sizes.num_key_value_heads.unwrap_or(heads),
        head_size: sizes.head_dim.or_else(share)?,
    })
}
