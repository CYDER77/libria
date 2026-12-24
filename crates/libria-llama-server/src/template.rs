//! What a model's chat template does with its reasoning. No header field
//! says it: the server applies the template to a short conversation, and
//! what comes out tells.

use std::io;

use libria_domain::ChatTemplate;
use serde_json::json;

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

/// How the server can end the reasoning of a model before the model does, on
/// demand or once it has taken all it may.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReasoningEnd {
    /// It must not: the reply would break.
    Never,
    /// It knows how the format marks a reasoning.
    KnownMarks,
    /// It must be told how.
    MarksToTell(ReasoningMarks),
}

/// How a format marks the reasoning of a reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ReasoningMarks {
    /// What the model writes before its reasoning.
    pub(crate) start: &'static str,
    /// What it writes between its reasoning and its answer.
    pub(crate) end: &'static str,
}

/// Those of Muse Glimmer and Muse Spark, which address each part of a reply:
/// the reasoning to the model itself, the answer to the user. The end goes on
/// until the answer, or the model could take up its reasoning again.
const MUSE: ReasoningMarks = ReasoningMarks {
    start: " to=self<|message|>",
    end: "<|eom|><|start|>assistant to=user<|message|>",
};

/// How the server can end the reasoning of a model with this template.
///
/// Two workarounds for the pinned build (b13368), to be tried again with each
/// new one. It can force the end of every reasoning, but its own parser then
/// refused half the replies of gpt-oss (ADR 0002). And of the formats whose
/// models think, the two of Muse alone do not say how they mark it: the
/// server then answers that it ends the reasoning, and does nothing.
pub(crate) fn reasoning_end(template: Option<&ChatTemplate>) -> ReasoningEnd {
    let source = template.map(ChatTemplate::source).unwrap_or_default();
    if source.contains(HARMONY) {
        return ReasoningEnd::Never;
    }
    // By the marks llama.cpp itself tells Muse Spark and Muse Glimmer.
    let muse = ["to=commentary", "<atem:function_calls>"];
    if source.contains("<|eom|>") && muse.iter().any(|mark| source.contains(mark)) {
        return ReasoningEnd::MarksToTell(MUSE);
    }
    ReasoningEnd::KnownMarks
}
