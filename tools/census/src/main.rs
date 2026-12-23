//! LibrIA's compatibility census: judges the hub's most downloaded GGUF
//! and safetensors repositories, as Discover lists them, and those of a
//! watch list, with the verdict the app uses, and writes how many LibrIA
//! can run. A developers' tool, never shipped; see README.md.

mod cache;
mod census;
mod context;
mod error;
mod hub;
mod kept_header;
mod options;
mod report;
mod survey;
mod watchlist;

use std::fs;
use std::path::Path;
use std::process::ExitCode;

use libria_application::ports::EngineDescription;
use libria_candle::CandleDescription;
use libria_llama_server::{LlamaServerDescription, ServerProgram};
use tracing_subscriber::EnvFilter;

use crate::cache::Cache;
use crate::census::Census;
use crate::context::{FixedMemory, commit, machine_memory, today};
use crate::error::CensusError;
use crate::hub::Hub;
use crate::options::Options;
use crate::survey::{Extent, Judges, survey};

/// What the log shows when RUST_LOG does not say: the census's progress.
const DEFAULT_LOG: &str = "libria_census=info";

fn main() -> ExitCode {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT_LOG));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// Runs the census as its command line asks, and writes its report and
/// its table.
fn run() -> Result<(), CensusError> {
    let arguments = std::env::args_os()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned());
    let options = Options::parse(arguments)?;
    let watchlist = watchlist::parse(&read(&options.watchlist)?)?;
    let memory_bytes = options.memory_bytes.unwrap_or_else(machine_memory);
    let memory = FixedMemory(memory_bytes);
    let hub = Hub::new(Cache::new(&options.cache, options.mode))?;
    let llama = LlamaServerDescription::new(installed_server()?);
    let candle = CandleDescription::new();
    let judges = Judges {
        gguf: &llama,
        safetensors: &candle,
        memory: &memory,
    };
    let extent = Extent {
        top: options.top,
        deep: options.deep,
    };
    let (rows, unread) = survey(&hub, &judges, extent, &watchlist)?;
    let census = Census {
        date: today(),
        commit: commit(),
        engines: vec![llama.abilities(), candle.abilities()],
        memory_bytes,
        memory_is_the_machine_s: options.memory_bytes.is_none(),
        top: options.top,
        deep: options.deep,
        rows,
        unread,
    };
    write_out(&census, &options.output)
}

/// The llama.cpp server `just fetch-engine` installed, which the app runs
/// too. An error when there is none: it judges the chat templates, and none
/// would pass.
fn installed_server() -> Result<ServerProgram, CensusError> {
    let engines = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../engines/installed");
    ServerProgram::installed(&engines, ServerProgram::DEFAULT_VARIANT)
        .map_err(|error| CensusError::file(&engines, &error))
}

/// The text of the file at `path`.
fn read(path: &Path) -> Result<String, CensusError> {
    fs::read_to_string(path).map_err(|error| CensusError::file(path, &error))
}

/// Writes `census`'s report and table into `folder`, named after its day.
fn write_out(census: &Census, folder: &Path) -> Result<(), CensusError> {
    fs::create_dir_all(folder).map_err(|error| CensusError::file(folder, &error))?;
    let name = census.file_name();
    for (extension, text) in [
        ("md", report::markdown(census)),
        ("csv", report::csv(census)),
    ] {
        let path = folder.join(format!("{name}.{extension}"));
        fs::write(&path, text).map_err(|error| CensusError::file(&path, &error))?;
        tracing::info!("written {}", path.display());
    }
    Ok(())
}
