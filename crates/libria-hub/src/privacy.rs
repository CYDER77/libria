/// The environment variables, as `(name, value)`, that keep the hub
/// client from sending more than LibrIA asks it to. `hf-hub` and `hf-xet`
/// read these settings only from the environment, so the app sets them
/// first thing in `main`, before any thread starts: changing the
/// environment once another thread may read it is unsound.
///
/// - `HF_HUB_DISABLE_TELEMETRY`: `hf-xet`, which fetches most model files,
///   would otherwise report transfer statistics to the hub.
/// - `HF_HUB_DISABLE_IMPLICIT_TOKEN`: `hf-hub` would otherwise send the
///   token of a Hugging Face login the user made for other tools (`HF_TOKEN`,
///   or the token file in `~/.cache/huggingface`), tying LibrIA's searches
///   and downloads to their account.
pub const PRIVATE_ENVIRONMENT: [(&str, &str); 2] = [
    ("HF_HUB_DISABLE_TELEMETRY", "1"),
    ("HF_HUB_DISABLE_IMPLICIT_TOKEN", "1"),
];
