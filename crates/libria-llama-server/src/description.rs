use std::io::{self, Write};
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use libria_application::ports::EngineDescription;
use libria_domain::{ChatTemplate, EngineAbilities, ModelFormat};

use crate::capabilities::capabilities;
use crate::tied_child::TiedChild;
use crate::{ServerProgram, command};

/// How long the server may take to judge a chat template: it takes some
/// milliseconds.
const JUDGE_TIMEOUT: Duration = Duration::from_secs(5);

/// What the pinned llama-server can run, for the application to judge a
/// GGUF model before it is downloaded or loaded. Its abilities are built in;
/// only judging a chat template starts the server, for a moment and without
/// a model.
#[derive(Debug, Clone)]
pub struct LlamaServerDescription {
    program: ServerProgram,
}

impl LlamaServerDescription {
    /// The description of the engine that `program` runs.
    pub fn new(program: ServerProgram) -> Self {
        Self { program }
    }

    /// Has the server judge a template; `None` when it takes too long.
    fn judge(&self, template: &ChatTemplate) -> io::Result<Option<ExitStatus>> {
        self.program.verify().map_err(io::Error::other)?;
        // Too long for a command line: some take 20,000 characters.
        let mut file = tempfile::NamedTempFile::new()?;
        file.write_all(template.source().as_bytes())?;
        let mut command = command::judge_template(&self.program, std::env::vars_os(), file.path());
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        Ok(TiedChild::spawn(command)?.status_within(JUDGE_TIMEOUT))
    }
}

impl EngineDescription for LlamaServerDescription {
    fn abilities(&self) -> EngineAbilities {
        let capabilities = capabilities();
        // In the order of their numbers, as llama.cpp lists them.
        let mut tensor_types: Vec<_> = capabilities.tensor_types.iter().collect();
        tensor_types.sort_by_key(|(_, number)| **number);
        EngineAbilities {
            format: ModelFormat::Gguf,
            engine: format!("llama.cpp {} (llama-server)", capabilities.build),
            chat_architectures: capabilities.chat_architectures.clone(),
            not_chat_architectures: capabilities.not_chat_architectures.clone(),
            tensor_types: tensor_types.into_iter().map(|(n, _)| n.clone()).collect(),
            // GGUF files hold their compressed types themselves.
            quantization_methods: Vec::new(),
        }
    }

    /// Whether the server's template engine reads the template and lays out
    /// a conversation with it: the very check it makes when a model loads.
    /// An engine that cannot run accepts none, and the log says why.
    fn accepts_chat_template(&self, template: &ChatTemplate) -> bool {
        match self.judge(template) {
            Ok(Some(status)) => status.success(),
            Ok(None) => {
                tracing::warn!("llama-server did not judge a chat template in time");
                false
            }
            Err(error) => {
                tracing::error!("llama-server cannot judge a chat template: {error}");
                false
            }
        }
    }
}
