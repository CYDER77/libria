//! The `libria` executable: starts the desktop app.

// Without this line, Windows opens a console window next to the app in
// release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

fn main() -> ExitCode {
    keep_hub_private();
    match libria_desktop::run() {
        Ok(()) => ExitCode::SUCCESS,
        // `run` has already written the reason to the log.
        Err(_) => ExitCode::FAILURE,
    }
}

/// Tells the hub client, through the environment where it reads these
/// settings, to send no telemetry and no token of the user's own
/// Hugging Face login (see `libria_hub::PRIVATE_ENVIRONMENT`).
fn keep_hub_private() {
    for (name, value) in libria_hub::PRIVATE_ENVIRONMENT {
        // The one way to give these settings; see the SAFETY comment.
        #[allow(unsafe_code)]
        // SAFETY: changing the environment is unsound only while another
        // thread may read it. This runs first in `main`, before Tauri, the
        // worker or the hub client start any thread.
        unsafe {
            std::env::set_var(name, value);
        }
    }
}
