//! How llama-server is started: its arguments and its environment.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::Path;
use std::process::Command;

use crate::{LlamaServerSettings, ServerProgram};

/// How often the server says it is alive while it reads a conversation:
/// well under [`LlamaServerSettings::silence_timeout`].
const SIGN_OF_LIFE_SECONDS: &str = "10";

/// The secret a server is started with: it answers only requests that carry
/// it, so no other program, nor a web page open in a browser, can use it.
#[derive(Clone)]
pub(crate) struct ApiKey(String);

impl ApiKey {
    /// A new key, from the system's source of secrets.
    pub(crate) fn random() -> Result<Self, getrandom::Error> {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes)?;
        Ok(Self(
            bytes.iter().map(|byte| format!("{byte:02x}")).collect(),
        ))
    }

    /// The header that carries the key in a request.
    pub(crate) fn authorization(&self) -> String {
        format!("Bearer {}", self.0)
    }
}

/// Hides the key, so that no log can hold it.
impl fmt::Debug for ApiKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ApiKey(hidden)")
    }
}

/// What the server adds to a reasoning it ends before the model does, for
/// want of budget or because the user asked. Without it, a model may go on
/// thinking in its answer, end mark included (Qwen3.8-27B in 1 bit: 2
/// replies of 12, none of 8 with it), or answer at random. In English, the
/// language most models reason in; Qwen advises such a sentence.
const END_OF_REASONING: &str = "\n\nConsidering the limited time given by the user, I have to \
    answer directly now, from what I have thought so far.\n";

/// Starts the server on `port` of this machine, with the model at `model`,
/// whose reasoning it ends once its budget is spent if `with_budget`.
/// `inherited` is the environment of the app.
pub(crate) fn serve(
    program: &ServerProgram,
    inherited: impl Iterator<Item = (OsString, OsString)>,
    model: &Path,
    port: u16,
    key: &ApiKey,
    settings: &LlamaServerSettings,
    with_budget: bool,
) -> Command {
    let mut command = base(program, inherited);
    command
        .arg("--model")
        .arg(model)
        // This machine only: no other one on the network can reach it.
        .args(["--host", "127.0.0.1"])
        .args(["--port", &port.to_string()])
        .arg("--no-ui")
        .arg("--offline")
        .args(["--ctx-size", &settings.context_size.to_string()])
        // One reply at a time, as the port asks: by default the server
        // shares the context between four.
        .args(["--parallel", "1"])
        .args(["--cache-ram", &settings.prompt_cache_mib.to_string()])
        .args(["--sse-ping-interval", SIGN_OF_LIFE_SECONDS])
        .env("LLAMA_API_KEY", &key.0);
    if with_budget {
        command
            .args(["--reasoning-budget", &settings.reasoning_budget.to_string()])
            .args(["--reasoning-budget-message", END_OF_REASONING]);
    }
    command
}

/// Has the server judge the chat template in `file` as it would when a
/// model loads, then exit: with status 0 if it can apply it, 1 if not.
pub(crate) fn judge_template(
    program: &ServerProgram,
    inherited: impl Iterator<Item = (OsString, OsString)>,
    file: &Path,
) -> Command {
    let mut command = base(program, inherited);
    // The template is judged as the arguments are read; `--help` then ends
    // the server before it asks for a model.
    command.arg("--chat-template-file").arg(file).arg("--help");
    command
}

/// Has the server list the graphics cards it would use, then exit.
pub(crate) fn list_devices(
    program: &ServerProgram,
    inherited: impl Iterator<Item = (OsString, OsString)>,
) -> Command {
    let mut command = base(program, inherited);
    command.arg("--list-devices");
    command
}

/// The program, in the user's environment without what would change how
/// llama.cpp runs: each of its options can also be given by a variable.
fn base(program: &ServerProgram, inherited: impl Iterator<Item = (OsString, OsString)>) -> Command {
    let mut command = Command::new(&program.executable);
    for (name, value) in inherited {
        if configures_llama_cpp(&name) {
            command.env_remove(name);
        } else if cfg!(unix) && name == LIBRARY_PATH {
            command.env(name, own_libraries_first(program, &value));
        }
    }
    // On a crash, llama.cpp would start a debugger to describe it.
    command.env("GGML_NO_BACKTRACE", "1");
    command
}

fn configures_llama_cpp(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    name.starts_with("LLAMA_") || name.starts_with("AIP_") || name == "GGML_BACKEND_PATH"
}

/// Where Linux looks for libraries, before the folder of the executable.
const LIBRARY_PATH: &str = "LD_LIBRARY_PATH";

/// The user's folders of libraries, a GPU's for example, after the engine's
/// own: another llama.cpp among them must not replace the one checked.
fn own_libraries_first(program: &ServerProgram, folders: &OsStr) -> OsString {
    let mut own = program
        .executable
        .parent()
        .unwrap_or(Path::new("."))
        .as_os_str()
        .to_owned();
    own.push(":");
    own.push(folders);
    own
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn program() -> ServerProgram {
        ServerProgram {
            executable: PathBuf::from("/engine/llama-server"),
            checksum: String::new(),
        }
    }

    fn served(inherited: &[(&str, &str)]) -> Command {
        let inherited = inherited
            .iter()
            .map(|(name, value)| (OsString::from(name), OsString::from(value)));
        serve(
            &program(),
            inherited,
            Path::new("/models/a model.gguf"),
            4321,
            &ApiKey("secret".to_owned()),
            &LlamaServerSettings::default(),
            true,
        )
    }

    fn arguments(command: &Command) -> Vec<String> {
        let arguments = command.get_args();
        arguments.map(|a| a.to_str().unwrap().to_owned()).collect()
    }

    /// What the command does with a variable: sets it, removes it
    /// (`Some(None)`), or leaves it as inherited (`None`).
    fn variable(command: &Command, name: &str) -> Option<Option<String>> {
        command
            .get_envs()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.map(|value| value.to_str().unwrap().to_owned()))
    }

    #[test]
    fn the_server_listens_on_this_machine_only_with_no_web_page_and_no_network() {
        let arguments = arguments(&served(&[]));

        assert!(
            arguments
                .windows(2)
                .any(|pair| pair == ["--host", "127.0.0.1"])
        );
        assert!(arguments.windows(2).any(|pair| pair == ["--port", "4321"]));
        assert!(arguments.contains(&"--no-ui".to_owned()));
        assert!(arguments.contains(&"--offline".to_owned()));
    }

    #[test]
    fn the_memory_is_chosen_never_left_to_the_server() {
        let arguments = arguments(&served(&[]));

        for pair in [
            ["--model", "/models/a model.gguf"],
            ["--ctx-size", "4096"],
            ["--parallel", "1"],
            ["--cache-ram", "2048"],
        ] {
            assert!(arguments.windows(2).any(|given| given == pair), "{pair:?}");
        }
    }

    #[test]
    fn the_key_is_in_the_environment_not_on_the_command_line() {
        let command = served(&[]);

        // Any user of the machine can read a program's arguments; only its
        // owner can read its environment.
        assert_eq!(
            variable(&command, "LLAMA_API_KEY"),
            Some(Some("secret".to_owned()))
        );
        assert!(!arguments(&command).iter().any(|a| a.contains("secret")));
    }

    #[test]
    fn settings_of_llama_cpp_in_the_user_s_environment_are_not_passed_on() {
        let command = served(&[
            ("LLAMA_ARG_HOST", "0.0.0.0"),
            ("AIP_HTTP_PORT", "80"),
            ("GGML_BACKEND_PATH", "/tmp/other.so"),
            ("GGML_VK_VISIBLE_DEVICES", "1"),
            ("HOME", "/home/someone"),
        ]);

        for name in ["LLAMA_ARG_HOST", "AIP_HTTP_PORT", "GGML_BACKEND_PATH"] {
            assert_eq!(variable(&command, name), Some(None), "{name}");
        }
        // The choice of a GPU is the user's own.
        assert_eq!(variable(&command, "GGML_VK_VISIBLE_DEVICES"), None);
        assert_eq!(variable(&command, "HOME"), None);
    }

    #[test]
    fn a_crash_does_not_start_a_debugger() {
        let command = served(&[]);

        assert_eq!(
            variable(&command, "GGML_NO_BACKTRACE"),
            Some(Some("1".to_owned()))
        );
    }

    // Windows looks in the executable's folder first by itself.
    #[cfg(unix)]
    #[test]
    fn the_engine_s_own_libraries_come_before_the_user_s() {
        let command = served(&[("LD_LIBRARY_PATH", "/opt/other:/opt/gpu")]);

        assert_eq!(
            variable(&command, "LD_LIBRARY_PATH"),
            Some(Some("/engine:/opt/other:/opt/gpu".to_owned()))
        );
        assert_eq!(variable(&served(&[]), "LD_LIBRARY_PATH"), None);
    }

    #[test]
    fn two_keys_are_never_the_same_and_never_shown() {
        let first = ApiKey::random().unwrap();
        let second = ApiKey::random().unwrap();

        assert_ne!(first.0, second.0);
        assert_eq!(first.0.len(), 64);
        assert!(!format!("{first:?}").contains(&first.0));
    }

    #[test]
    fn a_template_is_judged_without_a_model_nor_a_port() {
        let inherited = [(OsString::from("LLAMA_ARG_MODEL"), OsString::from("/m.gguf"))];

        let command = judge_template(&program(), inherited.into_iter(), Path::new("/t.jinja"));

        assert_eq!(
            arguments(&command),
            ["--chat-template-file", "/t.jinja", "--help"]
        );
        assert_eq!(variable(&command, "LLAMA_ARG_MODEL"), Some(None));
    }
}
