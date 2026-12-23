//! What a model's chat template does with its reasoning. No header field
//! says it: the server applies the template to a short conversation, and
//! what comes out tells.

use std::io;

use libria_domain::ChatTemplate;
use serde_json::{Value, json};

use crate::client::Client;

/// What a chat template does with the reasoning of its model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct TemplateAbilities {
    /// It gives the model the reasoning of its earlier replies again.
    pub(crate) rereads_reasoning: bool,
    /// It has the model think, or not, as `enable_thinking` says.
    pub(crate) obeys_thinking: bool,
}

/// A reasoning found nowhere else in what a template writes.
const TRACE: &str = "libria-reasoning-trace";

impl TemplateAbilities {
    /// Tries the template of the model `client`'s server runs. One that
    /// cannot be tried is taken for the simplest: the model then reads its
    /// answers alone, and thinks as it wants.
    pub(crate) fn of(client: &Client) -> Self {
        Self::tried(client).unwrap_or_else(|error| {
            tracing::warn!("could not try the model's chat template: {error}");
            Self::default()
        })
    }

    fn tried(client: &Client) -> io::Result<Self> {
        let thinking = prompt(client, true)?;
        let not_thinking = prompt(client, false)?;
        Ok(Self {
            rereads_reasoning: thinking.contains(TRACE),
            obeys_thinking: thinking != not_thinking,
        })
    }
}

/// What the model would read to write its second reply.
fn prompt(client: &Client, thinking: bool) -> io::Result<String> {
    client.apply_template(&json!({
        "messages": [
            { "role": "user", "content": "Hello" },
            { "role": "assistant", "content": "Hi", "reasoning_content": TRACE },
            { "role": "user", "content": "How are you?" },
        ],
        "chat_template_kwargs": { "enable_thinking": thinking },
    }))
}

/// The mark of OpenAI's harmony format, that of gpt-oss, by which llama.cpp
/// itself knows it.
const HARMONY: &str = "<|channel|>";

/// Whether the server can end the reasoning of a model with this template
/// before the model does, on demand or once its budget is spent.
///
/// A workaround: the pinned build (b13368) forces the end of the reasoning
/// for every format, but its own parser then refused half the replies of
/// gpt-oss (ADR 0002). To be tried again with each new build.
pub(crate) fn reasoning_can_be_ended(template: Option<&ChatTemplate>) -> bool {
    !template.is_some_and(|template| template.source().contains(HARMONY))
}

/// The size of the context window, in the server's properties.
pub(crate) fn context_size_in(properties: &Value) -> Option<u32> {
    let size = properties
        .get("default_generation_settings")?
        .get("n_ctx")?
        .as_u64()?;
    u32::try_from(size).ok()
}
