//! The `libria` executable: starts the desktop app.

// Without this line, Windows opens a console window next to the app in
// release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

fn main() -> ExitCode {
    match libria_desktop::run() {
        Ok(()) => ExitCode::SUCCESS,
        // `run` has already written the reason to the log.
        Err(_) => ExitCode::FAILURE,
    }
}
