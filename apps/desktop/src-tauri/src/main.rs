//! The `libria` executable: starts the desktop app.

// Without this line, Windows opens a console window next to the app in
// release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

fn main() -> ExitCode {
    set_environment();
    match libria_desktop::run() {
        Ok(()) => ExitCode::SUCCESS,
        // `run` has already written the reason to the log.
        Err(_) => ExitCode::FAILURE,
    }
}

/// Sets the environment the app's libraries read their settings from
/// (see `libria_desktop::startup_environment`): the hub client sends no
/// telemetry and no token of the user's own Hugging Face login, and candle
/// computes on one thread per physical core.
fn set_environment() {
    let variables = libria_desktop::startup_environment(|name| std::env::var_os(name).is_some());
    for (name, value) in variables {
        // The one way to give these settings; see the SAFETY comment.
        #[allow(unsafe_code)]
        // SAFETY: changing the environment is unsound only while another
        // thread may read it. This runs first in `main`, before Tauri, the
        // worker, the hub client or candle start any thread; counting the
        // cores starts none.
        unsafe {
            std::env::set_var(name, value);
        }
    }
}
