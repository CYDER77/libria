//! Build script required by Tauri: it reads tauri.conf.json and the
//! capabilities, checks them, and prepares what `generate_context!` embeds.

fn main() {
    tauri_build::build()
}
