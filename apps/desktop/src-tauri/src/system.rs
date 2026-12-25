//! The real time, the real random ids and the real memory, behind the
//! application's [`Clock`], [`IdGenerator`] and [`SystemMemory`] ports,
//! the inference engines for this computer, with their settings, and the
//! environment the app gives itself before any thread starts.

use std::num::NonZeroU32;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use libria_application::engines::EngineRegistry;
use libria_application::ports::{Clock, IdGenerator, SystemMemory};
use libria_candle::{CandleEngine, CandleSettings};
use libria_domain::{ConversationId, ModelFormat, Timestamp};
use libria_llama_server::{LlamaServerEngine, LlamaServerSettings, ServerProgram};
use sysinfo::{MemoryRefreshKind, System};
use uuid::Uuid;

/// Reads the operating system's clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_millis(unix_millis(SystemTime::now()))
    }
}

/// Makes random (version 4) UUIDs, which are unique in practice without
/// asking anyone.
#[derive(Debug, Clone, Copy, Default)]
pub struct RandomIds;

impl IdGenerator for RandomIds {
    fn new_conversation_id(&mut self) -> ConversationId {
        ConversationId::from_uuid(Uuid::new_v4())
    }
}

/// Reads how much memory the computer has, through the `sysinfo` crate, which knows how to ask Linux, macOS and Windows.
#[derive(Debug, Clone, Copy, Default)]
pub struct MachineMemory;

impl SystemMemory for MachineMemory {
    fn total_bytes(&self) -> Option<u64> {
        read_memory(System::total_memory)
    }

    fn available_bytes(&self) -> Option<u64> {
        read_memory(System::available_memory)
    }
}

/// What `read` finds in a fresh reading of the memory: the port is asked
/// rarely (when a repository's files are listed, when a header is judged,
/// before a model loads), and reading only the RAM is quick.
fn read_memory(read: impl Fn(&System) -> u64) -> Option<u64> {
    let mut system = System::new();
    system.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());
    // 0 is what sysinfo gives when the system did not tell.
    Some(read(&system)).filter(|&bytes| bytes > 0)
}

/// The engines that run the models on this computer, one per format:
/// llama.cpp's server, `server`, for GGUF models (ADR 0002), and candle for
/// safetensors models (ADR 0001). Both check the memory to spare before
/// they load one. Public so that the real-model tests run the app's own
/// engines.
pub fn engines(server: ServerProgram) -> EngineRegistry {
    let mut engines = EngineRegistry::default();
    engines.register(
        ModelFormat::Gguf,
        Box::new(LlamaServerEngine::new(
            server,
            LlamaServerSettings::default(),
            Box::new(MachineMemory),
        )),
    );
    engines.register(
        ModelFormat::Safetensors,
        Box::new(CandleEngine::new(
            CandleSettings::default(),
            Box::new(MachineMemory),
            Box::new(SystemClock),
        )),
    );
    engines
}

/// Where `just fetch-engine` installs llama.cpp's server: the folder of the
/// sources this program was built from. Until the installers carry the
/// server (milestone 5), the app runs GGUF models only on the machine that
/// built it.
const INSTALLED_ENGINES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../engines/installed");

/// The variable that names another variant of the server than the usual
/// one, such as `cpu`, among those installed.
const ENGINE_VARIANT: &str = "LIBRIA_ENGINE";

/// The llama.cpp server that runs GGUF models on this computer. Public so
/// that the real-model tests run the app's own.
pub fn server_program() -> ServerProgram {
    let variant = std::env::var(ENGINE_VARIANT).ok();
    installed_server(Path::new(INSTALLED_ENGINES), variant.as_deref())
}

/// The server installed in `engines` in this variant, the usual one when
/// `None`. When there is none the app opens all the same, for the
/// conversations and the safetensors models: only loading a GGUF model
/// fails.
fn installed_server(engines: &Path, variant: Option<&str>) -> ServerProgram {
    let variant = variant.unwrap_or(ServerProgram::DEFAULT_VARIANT);
    ServerProgram::installed(engines, variant).unwrap_or_else(|error| {
        tracing::warn!(
            "no GGUF model can be loaded, llama-server is not installed: \
             run `just fetch-engine` ({error})"
        );
        ServerProgram {
            executable: engines.join(variant),
            checksum: String::new(),
        }
    })
}

/// The variable that sets how many threads candle computes on. Without
/// it, candle 0.11.1 counts the cores again before every matrix product,
/// and writes at half speed (see libria-candle's README).
const RAYON_NUM_THREADS: &str = "RAYON_NUM_THREADS";

/// The environment variables the app sets for itself, which must be set
/// before any thread starts: the hub's privacy settings
/// ([`libria_hub::PRIVATE_ENVIRONMENT`]), and candle's thread count, one
/// per physical core, unless `already_set` says the user chose one.
pub fn startup_environment(already_set: impl Fn(&str) -> bool) -> Vec<(&'static str, String)> {
    let mut variables: Vec<(&'static str, String)> = libria_hub::PRIVATE_ENVIRONMENT
        .iter()
        .map(|(name, value)| (*name, (*value).to_owned()))
        .collect();
    if !already_set(RAYON_NUM_THREADS) {
        let threads = threads_for(System::physical_core_count());
        variables.push((RAYON_NUM_THREADS, threads.to_string()));
    }
    variables
}

/// Threads used when the system does not count its cores.
const DEFAULT_THREADS: NonZeroU32 = match NonZeroU32::new(4) {
    Some(threads) => threads,
    // Never taken, as 4 is not zero; spelled out because the code rules
    // forbid `unwrap`, even in a constant.
    None => NonZeroU32::MIN,
};

/// One thread per physical core: more, on the logical cores that share
/// them, only slow the writing down. llama.cpp's server counts them itself.
fn threads_for(physical_cores: Option<usize>) -> NonZeroU32 {
    physical_cores
        .and_then(|cores| u32::try_from(cores).ok())
        .and_then(NonZeroU32::new)
        .unwrap_or(DEFAULT_THREADS)
}

/// The milliseconds between the Unix epoch and `time`, negative before it.
/// A clock set some 292 million years away saturates rather than wraps.
fn unix_millis(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_millis()).unwrap_or(i64::MAX),
        Err(before) => i64::try_from(before.duration().as_millis())
            .map(|millis| -millis)
            .unwrap_or(i64::MIN),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use libria_application::fakes::gguf_chat_header;
    use libria_application::ports::{InferenceEngine, InferenceError};
    use libria_domain::{ModelDescriptor, ModelFormat};
    use libria_gguf::test_support::GgufBytes;
    use tempfile::TempDir;

    use super::*;
    use crate::logging::capture::log_of;

    #[test]
    fn a_time_after_the_epoch_counts_the_milliseconds_since() {
        let time = UNIX_EPOCH + Duration::from_millis(1_500);

        assert_eq!(unix_millis(time), 1_500);
    }

    #[test]
    fn a_time_before_the_epoch_counts_negative_milliseconds() {
        let time = UNIX_EPOCH - Duration::from_millis(2_000);

        assert_eq!(unix_millis(time), -2_000);
    }

    #[test]
    fn the_system_clock_reads_the_current_time() {
        // 2026-01-01 00:00 UTC, before this code was written.
        let past = Timestamp::from_unix_millis(1_767_225_600_000);

        assert!(SystemClock.now() > past);
    }

    #[test]
    fn the_machine_has_some_memory_to_spare() {
        let available = MachineMemory.available_bytes();

        assert!(available.is_some_and(|bytes| bytes > 0), "{available:?}");
    }

    #[test]
    fn the_machine_has_more_memory_in_all_than_to_spare() {
        let total = MachineMemory.total_bytes();

        assert!(total > MachineMemory.available_bytes(), "{total:?}");
    }

    #[test]
    fn candle_runs_on_one_thread_per_physical_core() {
        assert_eq!(threads_for(Some(12)).get(), 12);
    }

    #[test]
    fn without_a_core_count_candle_runs_on_four_threads() {
        assert_eq!(threads_for(None).get(), 4);
        assert_eq!(threads_for(Some(0)).get(), 4);
    }

    #[test]
    fn the_server_is_the_one_installed_in_the_usual_variant_or_the_one_asked_for() {
        let engines = TempDir::new().unwrap();
        let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
        let platform = engines.path().join(platform);
        std::fs::create_dir(&platform).unwrap();
        for variant in [ServerProgram::DEFAULT_VARIANT, "cpu"] {
            let checksum = platform.join(format!("{variant}.sha256"));
            std::fs::write(checksum, variant).unwrap();
        }

        let usual = installed_server(engines.path(), None);
        let asked_for = installed_server(engines.path(), Some("cpu"));

        assert_eq!(usual.checksum, ServerProgram::DEFAULT_VARIANT);
        assert_eq!(asked_for.checksum, "cpu");
    }

    #[test]
    fn without_a_server_the_log_says_how_to_get_one_and_no_gguf_model_loads() {
        let engines = TempDir::new().unwrap();
        let model = engines.path().join("model.gguf");
        std::fs::write(&model, GgufBytes::saying(&gguf_chat_header()).build_file()).unwrap();
        let model = ModelDescriptor::new("Model", model, ModelFormat::Gguf).unwrap();

        let mut server = None;
        let log = log_of(|| server = Some(installed_server(engines.path(), None)));
        let loaded = super::engines(server.unwrap()).load_model(&model);

        assert!(log.contains("just fetch-engine"), "log: {log:?}");
        assert!(
            matches!(loaded, Err(InferenceError::EngineFailure(_))),
            "{loaded:?}"
        );
    }

    #[test]
    fn the_app_runs_gguf_models_with_llama_cpp_and_safetensors_models_with_candle() {
        let mut engines = engines(server_program());
        let gguf =
            ModelDescriptor::new("Missing", "/no/such/model.gguf", ModelFormat::Gguf).unwrap();
        let safetensors =
            ModelDescriptor::new("Folder", "/no/such/folder", ModelFormat::Safetensors).unwrap();

        // Not found, rather than refused: an engine looked for the model.
        assert_eq!(
            engines.load_model(&gguf),
            Err(InferenceError::ModelNotFound)
        );
        assert_eq!(
            engines.load_model(&safetensors),
            Err(InferenceError::ModelNotFound)
        );
    }

    #[test]
    fn the_app_sets_candle_s_threads_to_the_physical_cores_and_keeps_the_hub_private() {
        let variables = startup_environment(|_| false);

        let threads = threads_for(System::physical_core_count()).to_string();
        assert!(
            variables.contains(&(RAYON_NUM_THREADS, threads)),
            "{variables:?}"
        );
        for (name, value) in libria_hub::PRIVATE_ENVIRONMENT {
            assert!(variables.contains(&(name, value.to_owned())), "{name}");
        }
    }

    #[test]
    fn a_thread_count_the_user_set_for_candle_is_kept() {
        let variables = startup_environment(|name| name == RAYON_NUM_THREADS);

        assert!(variables.iter().all(|(name, _)| *name != RAYON_NUM_THREADS));
        assert_eq!(variables.len(), libria_hub::PRIVATE_ENVIRONMENT.len());
    }

    #[test]
    fn random_ids_are_version_4_uuids_and_differ() {
        let mut ids = RandomIds;

        let first = ids.new_conversation_id().as_uuid();
        let second = ids.new_conversation_id().as_uuid();

        assert_eq!(first.get_version_num(), 4);
        assert_ne!(first, second);
    }
}
