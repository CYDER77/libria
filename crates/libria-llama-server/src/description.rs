use std::collections::HashMap;
use std::io::{self, Write};
use std::process::{ExitStatus, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use libria_application::ports::EngineDescription;
use libria_domain::{ChatTemplate, EngineAbilities};
use sha2::{Digest, Sha256};

use crate::capabilities::abilities;
use crate::tied_child::TiedChild;
use crate::{ServerProgram, command};

/// How long the server may take to judge a chat template: it takes some
/// milliseconds.
const JUDGE_TIMEOUT: Duration = Duration::from_secs(5);

/// What the pinned llama-server can run, for the application to judge a
/// GGUF model before it is downloaded or loaded. Its abilities are built in;
/// only judging a chat template starts the server, for a moment and without
/// a model.
///
/// Each template is judged once, whichever clone is asked: the clones share
/// what they learnt. The repositories of a search have few templates among
/// them, and the server's files are checked before each start.
#[derive(Debug, Clone)]
pub struct LlamaServerDescription {
    program: ServerProgram,
    judged: Arc<Mutex<Judged>>,
}

/// Whether the server accepts each template it judged, known by the SHA-256
/// of its source: a template takes thousands of characters.
type Judged = HashMap<[u8; 32], bool>;

impl LlamaServerDescription {
    /// The description of the engine that `program` runs.
    pub fn new(program: ServerProgram) -> Self {
        Self {
            program,
            judged: Arc::default(),
        }
    }

    /// The templates judged so far. A thread that panicked while holding
    /// them left them as they were, still worth reading.
    fn judged(&self) -> MutexGuard<'_, Judged> {
        self.judged.lock().unwrap_or_else(PoisonError::into_inner)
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
        abilities()
    }

    /// Whether the server's template engine reads the template and lays out
    /// a conversation with it: the very check it makes when a model loads.
    /// An engine that cannot run says nothing of it, and the log says why.
    fn accepts_chat_template(&self, template: &ChatTemplate) -> Option<bool> {
        let key: [u8; 32] = Sha256::digest(template.source()).into();
        if let Some(accepted) = self.judged().get(&key) {
            return Some(*accepted);
        }
        match self.judge(template) {
            Ok(Some(status)) => {
                let accepted = status.success();
                self.judged().insert(key, accepted);
                Some(accepted)
            }
            Ok(None) => {
                tracing::warn!("llama-server did not judge a chat template in time");
                None
            }
            Err(error) => {
                tracing::error!("llama-server cannot judge a chat template: {error}");
                None
            }
        }
    }
}
