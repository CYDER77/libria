//! The programs of the system the tool relies on, rather than on crates
//! for work a developer's machine already does: curl, tar, git, cmake.

use std::ffi::OsStr;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::error::EngineToolError;

/// Downloads what is at `url` into the file `to`, which is there only if
/// the download is complete.
pub fn download(url: &str, to: &Path) -> Result<(), EngineToolError> {
    tracing::info!("downloading {url}");
    // HTTPS only, redirects included.
    let options = [
        "--fail",
        "--location",
        "--proto",
        "=https",
        "--remove-on-error",
        "--progress-bar",
        "--output",
    ];
    run(Command::new("curl").args(options).arg(to).arg(url))
}

/// Unpacks `archive` into the folder `into`. Both GNU tar and the bsdtar
/// of Windows and macOS refuse names that lead out of it; only the second
/// reads the .zip archives, which are those of Windows.
pub fn unpack(archive: &Path, into: &Path) -> Result<(), EngineToolError> {
    let zip = archive.extension() == Some(OsStr::new("zip"));
    let tar = if zip && !cfg!(windows) {
        "bsdtar"
    } else {
        "tar"
    };
    run(Command::new(tar)
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(into))
}

/// Puts the files of one commit of `repository` into `folder`, without the
/// history. A commit's name is a checksum of its content, which Git
/// verifies: nothing else can come under it.
pub fn checkout(repository: &str, commit: &str, folder: &Path) -> Result<(), EngineToolError> {
    let git = || {
        let mut git = Command::new("git");
        git.arg("-C").arg(folder);
        git
    };
    if !folder.join(".git").exists() {
        std::fs::create_dir_all(folder).map_err(|error| EngineToolError::file(folder, &error))?;
        run(git().args(["init", "--quiet"]))?;
    }
    // Asked in silence: that the commit is not there yet is no failure.
    let known = git()
        .args(["cat-file", "-e", &format!("{commit}^{{commit}}")])
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !known {
        tracing::info!("fetching the sources of {commit}");
        run(git().args(["fetch", "--depth", "1", repository, commit]))?;
    }
    run(git().args(["checkout", "--quiet", "--force", "--detach", commit]))
}

/// Configures and builds llama-server from `source` into `build`.
pub fn build(source: &Path, build: &Path, options: &[String]) -> Result<(), EngineToolError> {
    run(Command::new("cmake")
        .arg("-S")
        .arg(source)
        .arg("-B")
        .arg(build)
        .args(options))?;
    // Said, as Make would otherwise start every compilation at once.
    let jobs = std::thread::available_parallelism().map_or(1, usize::from);
    run(Command::new("cmake")
        .arg("--build")
        .arg(build)
        .args(["--config", "Release", "--target", "llama-server"])
        .args(["--parallel", &jobs.to_string()]))
}

/// What `llama-server --version` answers: proof that it starts here, with
/// all its libraries.
pub fn version(server: &Path) -> Result<String, EngineToolError> {
    let output = Command::new(server)
        .arg("--version")
        .output()
        .map_err(|error| failure(&server.display().to_string(), error.to_string()))?;
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    if output.status.success() {
        Ok(text)
    } else {
        let reason = format!("{}: {}", output.status, text.trim());
        Err(failure(&server.display().to_string(), reason))
    }
}

/// Runs a program to its end, its own output shown to the developer.
fn run(command: &mut Command) -> Result<(), EngineToolError> {
    let program = command.get_program().to_string_lossy().into_owned();
    let status = command
        .status()
        .map_err(|error| failure(&program, error.to_string()))?;
    if status.success() {
        Ok(())
    } else {
        Err(failure(&program, status.to_string()))
    }
}

fn failure(program: &str, reason: String) -> EngineToolError {
    EngineToolError::Program {
        program: program.to_owned(),
        reason,
    }
}
