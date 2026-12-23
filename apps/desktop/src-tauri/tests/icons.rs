//! The app's icons, listed in tauri.conf.json and made from
//! apps/desktop/app-icon.png by `npm run tauri icon`.

// Clippy treats only `#[test]` functions as test code, not the helpers
// below; here too, failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::Path;

use serde_json::Value;

/// The icons tauri.conf.json lists, as path and content.
fn icons() -> Vec<(String, Vec<u8>)> {
    // Read at compile time, so this test is rebuilt when the file changes.
    let config: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    let listed = config["bundle"]["icon"].as_array().unwrap();
    listed
        .iter()
        .map(|path| {
            let path = path.as_str().unwrap().to_owned();
            let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(&path);
            let content = fs::read(file).unwrap_or_else(|error| panic!("{path}: {error}"));
            (path, content)
        })
        .collect()
}

/// The width and height a PNG image gives in its header.
fn png_size(content: &[u8]) -> (u32, u32) {
    assert!(content.starts_with(b"\x89PNG\r\n\x1a\n"), "not a PNG image");
    let number = |at: usize| u32::from_be_bytes(content[at..at + 4].try_into().unwrap());
    (number(16), number(20))
}

#[test]
fn every_system_finds_an_icon_it_can_read() {
    let icons = icons();
    let content_of = |extension: &str| {
        icons
            .iter()
            .find(|(path, _)| path.ends_with(extension))
            .map(|(_, content)| content.as_slice())
            .unwrap_or_else(|| panic!("no {extension} icon"))
    };

    assert!(content_of(".png").starts_with(b"\x89PNG"), "for Linux");
    assert!(content_of(".ico").starts_with(&[0, 0, 1, 0]), "for Windows");
    assert!(content_of(".icns").starts_with(b"icns"), "for macOS");
}

#[test]
fn each_png_icon_has_the_size_its_name_says() {
    let sizes: Vec<(String, (u32, u32))> = icons()
        .into_iter()
        .filter(|(path, _)| path.ends_with(".png"))
        .map(|(path, content)| (path, png_size(&content)))
        .collect();

    let expected = [
        ("icons/32x32.png", 32),
        ("icons/64x64.png", 64),
        ("icons/128x128.png", 128),
        ("icons/128x128@2x.png", 256),
        ("icons/icon.png", 512),
    ]
    .map(|(path, side)| (path.to_owned(), (side, side)));
    assert_eq!(sizes, expected);
}
