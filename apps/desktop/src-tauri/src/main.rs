//! The `libria` executable: starts the desktop app.

// Without this line, Windows opens a console window next to the app in
// release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> tauri::Result<()> {
    libria_desktop::run()
}
