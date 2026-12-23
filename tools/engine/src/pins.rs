//! The pin: which build of llama.cpp LibrIA runs, and where its archives
//! are for each platform and variant (engines/llama-server.toml).

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::error::EngineToolError;

/// The whole pin.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pins {
    /// The one build of llama.cpp, whatever the platform.
    pub llama_cpp: LlamaCpp,
    /// The licence of each piece of software the archives contain, by name.
    pub licences: BTreeMap<String, String>,
    /// The engines, one per platform and variant.
    pub engines: Vec<Engine>,
}

/// A build of llama.cpp.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LlamaCpp {
    /// The versioned release that names the build.
    pub release: String,
    /// The build's tag, such as `b13368`.
    pub build: String,
    /// The Git commit it was built from.
    pub commit: String,
    /// The Git repository of the sources.
    pub repository: String,
}

/// The engine of one platform and variant.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Engine {
    /// The operating system and processor, such as `linux-x86_64`.
    pub platform: String,
    /// What it computes on besides the CPU, such as `vulkan`.
    pub variant: String,
    /// The SHA-256 of the list of its files (SHA256SUMS): one number that
    /// stands for them all.
    pub checksum: String,
    /// The software its files contain, named as in [`Pins::licences`].
    pub contains: Vec<String>,
    /// Where its files come from: llama.cpp's archive first, then those of
    /// the libraries it needs.
    pub archives: Vec<Archive>,
}

/// One archive to download.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Archive {
    /// Where it is.
    pub url: String,
    /// The SHA-256 of the archive itself.
    pub sha256: String,
    /// The names of the files to take from it, where one `*` stands for
    /// any text. Every name must be there.
    pub files: Vec<String>,
}

impl Pins {
    /// Reads the pin's text, and checks that it holds together.
    pub fn parse(text: &str) -> Result<Self, EngineToolError> {
        let pins: Self =
            toml::from_str(text).map_err(|error| EngineToolError::Invalid(error.to_string()))?;
        for engine in &pins.engines {
            pins.check(engine)?;
        }
        Ok(pins)
    }

    /// Checks that `engine` can be trusted once fetched: over HTTPS, with
    /// real checksums, every licence known.
    fn check(&self, engine: &Engine) -> Result<(), EngineToolError> {
        let name = format!("{}/{}", engine.platform, engine.variant);
        let refuse = |what: String| Err(EngineToolError::Invalid(format!("{name}: {what}")));
        for software in &engine.contains {
            if !self.licences.contains_key(software) {
                return refuse(format!("no licence is given for {software}"));
            }
        }
        for archive in &engine.archives {
            if !archive.url.starts_with("https://") {
                return refuse(format!("{} is not an https address", archive.url));
            }
        }
        let archives = engine.archives.iter().map(|archive| &archive.sha256);
        for checksum in archives.chain([&engine.checksum]) {
            if !is_sha256(checksum) {
                return refuse(format!("{checksum:?} is not a SHA-256"));
            }
        }
        Ok(())
    }

    /// The engine of `platform` in `variant`, or, with no variant, the
    /// first one listed for the platform.
    pub fn engine(
        &self,
        platform: &str,
        variant: Option<&str>,
    ) -> Result<&Engine, EngineToolError> {
        self.engines
            .iter()
            .filter(|engine| engine.platform == platform)
            .find(|engine| variant.is_none_or(|variant| engine.variant == variant))
            .ok_or_else(|| EngineToolError::NotPinned {
                platform: platform.to_owned(),
                variant: variant.unwrap_or("any").to_owned(),
                known: self.known(),
            })
    }

    /// The engines pinned, for a message.
    fn known(&self) -> String {
        let names: Vec<String> = self
            .engines
            .iter()
            .map(|engine| format!("{}/{}", engine.platform, engine.variant))
            .collect();
        names.join(", ")
    }
}

/// Whether `text` is a SHA-256 as `sha256sum` writes it.
fn is_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// This machine's platform, as the pin names it.
pub fn this_platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIN: &str = r#"
        [llama_cpp]
        release = "v1.2.0"
        build = "b13368"
        commit = "7b923e60af99239b876f33c192b736623ab573cf"
        repository = "https://github.com/ggml-org/llama.cpp"

        [licences]
        "llama.cpp" = "MIT"

        [[engines]]
        platform = "linux-x86_64"
        variant = "vulkan"
        checksum = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"
        contains = ["llama.cpp"]
        [[engines.archives]]
        url = "https://example.org/vulkan.tar.gz"
        sha256 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
        files = ["llama-server"]

        [[engines]]
        platform = "linux-x86_64"
        variant = "cpu"
        checksum = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd"
        contains = ["llama.cpp"]
        [[engines.archives]]
        url = "https://example.org/cpu.tar.gz"
        sha256 = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
        files = ["llama-server"]
    "#;

    fn refusal(text: &str) -> String {
        Pins::parse(text).unwrap_err().to_string()
    }

    #[test]
    fn a_pin_gives_the_build_and_the_engine_of_a_platform_and_variant() {
        let pins = Pins::parse(PIN).unwrap();

        assert_eq!(pins.llama_cpp.build, "b13368");
        let cpu = pins.engine("linux-x86_64", Some("cpu")).unwrap();
        assert_eq!(cpu.archives[0].url, "https://example.org/cpu.tar.gz");
    }

    #[test]
    fn without_a_variant_the_first_engine_of_the_platform_is_given() {
        let pins = Pins::parse(PIN).unwrap();

        assert_eq!(pins.engine("linux-x86_64", None).unwrap().variant, "vulkan");
    }

    #[test]
    fn an_engine_not_pinned_is_refused_with_those_that_are() {
        let pins = Pins::parse(PIN).unwrap();

        let refusal = pins.engine("linux-x86_64", Some("rocm")).unwrap_err();

        assert_eq!(
            refusal.to_string(),
            "no engine is pinned for linux-x86_64, variant rocm: known are \
             linux-x86_64/vulkan, linux-x86_64/cpu"
        );
    }

    #[test]
    fn software_without_a_licence_is_refused() {
        let text = PIN.replace(
            r#"contains = ["llama.cpp"]"#,
            r#"contains = ["llama.cpp", "zlib"]"#,
        );

        assert!(refusal(&text).contains("zlib"), "{}", refusal(&text));
    }

    #[test]
    fn an_address_that_is_not_https_or_a_checksum_that_is_not_one_is_refused() {
        let plain = PIN.replace("https://example.org/cpu", "http://example.org/cpu");
        let short = PIN.replace(&"b".repeat(64), "bbbb");

        assert!(refusal(&plain).contains("https"), "{}", refusal(&plain));
        assert!(refusal(&short).contains("bbbb"), "{}", refusal(&short));
    }

    #[test]
    fn the_pin_of_the_repository_is_valid() {
        let pins = Pins::parse(include_str!("../../../engines/llama-server.toml")).unwrap();

        for (platform, variant) in [
            ("linux-x86_64", "cpu"),
            ("linux-x86_64", "vulkan"),
            ("linux-x86_64", "cuda"),
            ("windows-x86_64", "vulkan"),
            ("macos-aarch64", "metal"),
        ] {
            assert!(
                pins.engine(platform, Some(variant)).is_ok(),
                "{platform}/{variant}"
            );
        }
    }
}
