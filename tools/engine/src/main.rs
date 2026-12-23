//! LibrIA's engine tool: fetches the pinned build of llama.cpp for this
//! machine, builds it from source, and reads in its sources what it can
//! run. A developers' tool, never shipped; see README.md.

mod capabilities;
mod error;
mod from_source;
mod install;
mod manifest;
mod options;
mod pins;
mod programs;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use error::EngineToolError;
use options::Command;
use pins::{Pins, this_platform};
use tracing_subscriber::EnvFilter;

fn main() -> ExitCode {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .without_time()
        .with_target(false)
        .init();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match Command::parse(&arguments).and_then(|command| run(&command)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: &Command) -> Result<(), EngineToolError> {
    let engines = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../engines");
    let engines = fs::canonicalize(&engines).map_err(|e| EngineToolError::file(&engines, &e))?;
    let tool = Tool {
        pins: Pins::parse(&read(&engines.join("llama-server.toml"))?)?,
        engines,
    };
    match command {
        Command::Fetch { variant, platform } => tool.fetch(variant.as_deref(), platform.as_deref()),
        Command::Build { variant } => tool.build(variant),
        Command::Capabilities => tool.capabilities(),
    }
}

/// The pin and the folder it is in, where everything the tool writes goes.
struct Tool {
    pins: Pins,
    engines: PathBuf,
}

impl Tool {
    fn fetch(&self, variant: Option<&str>, platform: Option<&str>) -> Result<(), EngineToolError> {
        let here = this_platform();
        let engine = self.pins.engine(platform.unwrap_or(&here), variant)?;
        let target = self.installed(&engine.platform, &engine.variant);
        let checksum = install::install(
            engine,
            &self.engines.join("downloads"),
            &target,
            &programs::download,
            &programs::unpack,
        )?;
        self.finish(&engine.platform, &target, &checksum)
    }

    fn build(&self, variant: &str) -> Result<(), EngineToolError> {
        let platform = this_platform();
        let llama_cpp = &self.pins.llama_cpp;
        let options = from_source::cmake_options(llama_cpp, variant)?;
        let files = from_source::files(&self.pins, &platform, variant)?;
        let source = self.sources()?;
        let build = self.engines.join("build").join(variant);
        programs::build(&source, &build, &options)?;

        let target = self.installed(&platform, variant);
        let parent = install::parent_of(&target)?;
        let staging =
            tempfile::tempdir_in(parent).map_err(|e| EngineToolError::file(parent, &e))?;
        let gathered = staging.path().join("files");
        fs::create_dir(&gathered).map_err(|e| EngineToolError::file(&gathered, &e))?;
        // llama.cpp's build does not put its licence beside its programs.
        let bin = build.join("bin");
        let licence = bin.join("LICENSE");
        fs::copy(source.join("LICENSE"), &licence)
            .map_err(|e| EngineToolError::file(&licence, &e))?;
        install::gather(&bin, &files, &gathered)?;
        let checksum = manifest::write(&gathered)?;
        install::put_in_place(&gathered, &target)?;
        self.finish(&platform, &target, &checksum)
    }

    fn capabilities(&self) -> Result<(), EngineToolError> {
        let source = self.sources()?;
        let extracted = capabilities::extract(
            &read(&source.join("src/llama-arch.cpp"))?,
            &read(&source.join("ggml/include/ggml.h"))?,
        )?;
        let path = self.engines.join("llama-server-capabilities.toml");
        let sorted = if path.exists() {
            capabilities::sorting(&read(&path)?)?
        } else {
            capabilities::Sorting::default()
        };
        let text = capabilities::render(&self.pins.llama_cpp, &extracted, &sorted);
        fs::write(&path, text).map_err(|error| EngineToolError::file(&path, &error))?;
        tracing::info!(
            "{}: {} architectures, {} tensor types",
            path.display(),
            extracted.architectures.len(),
            extracted.tensor_types.len()
        );
        Ok(())
    }

    /// The folder of llama.cpp's sources at the pinned commit.
    fn sources(&self) -> Result<PathBuf, EngineToolError> {
        let folder = self.engines.join("source");
        let llama_cpp = &self.pins.llama_cpp;
        programs::checkout(&llama_cpp.repository, &llama_cpp.commit, &folder)?;
        Ok(folder)
    }

    fn installed(&self, platform: &str, variant: &str) -> PathBuf {
        self.engines.join("installed").join(platform).join(variant)
    }

    /// Checks that the engine installed in `target` starts, if it is one of
    /// this machine, and writes its checksum beside it: the adapter needs
    /// one, and that of a build from source is in no pin.
    fn finish(&self, platform: &str, target: &Path, checksum: &str) -> Result<(), EngineToolError> {
        if platform == this_platform() {
            let server = target.join(format!("llama-server{}", std::env::consts::EXE_SUFFIX));
            let version = programs::version(&server)?;
            let number = self.pins.llama_cpp.build.trim_start_matches('b');
            if !version.contains(number) {
                return Err(EngineToolError::Invalid(format!(
                    "{} is not build {number}: {version}",
                    server.display()
                )));
            }
        }
        let beside = target.with_extension("sha256");
        fs::write(&beside, format!("{checksum}\n"))
            .map_err(|error| EngineToolError::file(&beside, &error))?;
        tracing::info!("installed in {}, checksum {checksum}", target.display());
        Ok(())
    }
}

fn read(path: &Path) -> Result<String, EngineToolError> {
    fs::read_to_string(path).map_err(|error| EngineToolError::file(path, &error))
}
