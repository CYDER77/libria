//! The Content Security Policy of the window, read from tauri.conf.json.
//!
//! The model's replies are untrusted. They are sanitized before they reach
//! the page (src/lib/markdown.ts); the CSP is the barrier behind that one:
//! even if hostile markup got through, the webview would run no inline
//! script and fetch nothing from outside the app.

// Clippy treats only `#[test]` functions as test code, not the helpers
// below; but this whole file is tests, where failing loudly is the point.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::Value;

/// The sources a directive may name: the app's own files, nothing at all,
/// or the channel through which the page calls the Rust commands.
const ALLOWED_SOURCES: [&str; 4] = ["'self'", "'none'", "ipc:", "http://ipc.localhost"];

/// The CSP of the built app, as directive name and its sources.
fn csp() -> Vec<(String, Vec<String>)> {
    // Read at compile time, so this test is rebuilt when the file changes.
    let config: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    let csp = &config["app"]["security"]["csp"];
    let directives = csp
        .as_object()
        .unwrap_or_else(|| panic!("the window needs a CSP, written as an object; found {csp}"));
    directives
        .iter()
        .map(|(name, sources)| (name.clone(), sources_of(sources)))
        .collect()
}

/// The sources of one directive, written as one string or as a list.
fn sources_of(value: &Value) -> Vec<String> {
    match value {
        Value::String(sources) => sources.split_whitespace().map(str::to_owned).collect(),
        Value::Array(list) => list
            .iter()
            .map(|source| source.as_str().unwrap().to_owned())
            .collect(),
        other => panic!("unexpected CSP sources: {other}"),
    }
}

fn directive(name: &str) -> Vec<String> {
    csp()
        .into_iter()
        .find(|(directive, _)| directive == name)
        .map(|(_, sources)| sources)
        .unwrap_or_else(|| panic!("the CSP has no {name} directive"))
}

#[test]
fn by_default_the_window_loads_only_the_app_s_own_files() {
    assert_eq!(directive("default-src"), ["'self'"]);
}

#[test]
fn no_directive_lets_in_a_remote_origin_or_inline_code() {
    for (name, sources) in csp() {
        for source in sources {
            assert!(
                ALLOWED_SOURCES.contains(&source.as_str()),
                "{name} allows {source}, which can run inline code or reach outside the app"
            );
        }
    }
}

#[test]
fn the_page_can_still_call_the_rust_commands() {
    assert_eq!(directive("connect-src"), ["ipc:", "http://ipc.localhost"]);
}

#[test]
fn plugins_frames_and_forms_are_refused() {
    for name in ["object-src", "frame-src", "form-action", "base-uri"] {
        assert_eq!(directive(name), ["'none'"], "for {name}");
    }
}
