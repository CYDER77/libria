//! Builds the pinned llama.cpp from its sources, for a machine no archive
//! fits: another CUDA version, an older C library.

use crate::error::EngineToolError;
use crate::pins::{LlamaCpp, Pins};

/// The variants that can be built, with the CMake option each needs.
const VARIANTS: [(&str, Option<&str>); 3] = [
    ("cpu", None),
    ("vulkan", Some("-DGGML_VULKAN=ON")),
    ("cuda", Some("-DGGML_CUDA=ON")),
];

const COMMON_OPTIONS: [&str; 11] = [
    "-DCMAKE_BUILD_TYPE=Release",
    // Libraries are looked for beside the program, wherever it is put.
    "-DCMAKE_INSTALL_RPATH=$ORIGIN",
    "-DCMAKE_BUILD_WITH_INSTALL_RPATH=ON",
    // Backends are plugins, with one CPU plugin per kind of processor.
    "-DGGML_BACKEND_DL=ON",
    "-DGGML_NATIVE=OFF",
    "-DGGML_CPU_ALL_VARIANTS=ON",
    // LibrIA talks to the server on this machine only: no HTTPS.
    "-DLLAMA_OPENSSL=OFF",
    // The web page is turned off; without this, the build downloads it.
    "-DLLAMA_USE_PREBUILT_UI=OFF",
    "-DLLAMA_BUILD_TESTS=OFF",
    "-DLLAMA_BUILD_EXAMPLES=OFF",
    "-DLLAMA_BUILD_APP=OFF",
];

/// The options CMake configures the build of `variant` with: those of
/// llama.cpp's own releases, without what LibrIA has no use for.
pub fn cmake_options(llama_cpp: &LlamaCpp, variant: &str) -> Result<Vec<String>, EngineToolError> {
    let (_, backend) = VARIANTS
        .iter()
        .find(|(name, _)| *name == variant)
        .ok_or_else(|| {
            let known: Vec<&str> = VARIANTS.iter().map(|(name, _)| *name).collect();
            EngineToolError::Usage(format!(
                "{variant} cannot be built from source: known are {}",
                known.join(", ")
            ))
        })?;
    let number = llama_cpp.build.trim_start_matches('b');
    let commit = llama_cpp.commit.get(..9).unwrap_or(&llama_cpp.commit);
    let mut options: Vec<String> = COMMON_OPTIONS
        .iter()
        .map(|option| (*option).to_owned())
        .collect();
    // The sources are fetched without their history, from which CMake
    // would otherwise count the build's number.
    options.push(format!("-DLLAMA_BUILD_NUMBER={number}"));
    options.push(format!("-DLLAMA_BUILD_COMMIT={commit}"));
    options.extend(backend.map(str::to_owned));
    Ok(options)
}

/// The names of the files to take from the build of `variant`: those the
/// pin takes from llama.cpp's own archive for `platform`. The libraries of
/// the other archives (CUDA's) are the machine's own.
pub fn files(pins: &Pins, platform: &str, variant: &str) -> Result<Vec<String>, EngineToolError> {
    let engine = pins.engine(platform, Some(variant))?;
    let archive = engine
        .archives
        .first()
        .ok_or_else(|| EngineToolError::Invalid(format!("{variant} has no archive")))?;
    Ok(archive.files.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pins() -> Pins {
        Pins::parse(include_str!("../../../engines/llama-server.toml")).unwrap()
    }

    #[test]
    fn a_variant_turns_its_backend_on_and_no_other() {
        let llama_cpp = pins().llama_cpp;
        let has = |variant: &str, option: &str| {
            cmake_options(&llama_cpp, variant)
                .unwrap()
                .contains(&option.to_owned())
        };

        assert!(has("cuda", "-DGGML_CUDA=ON"));
        assert!(has("vulkan", "-DGGML_VULKAN=ON"));
        assert!(!has("cpu", "-DGGML_CUDA=ON") && !has("cpu", "-DGGML_VULKAN=ON"));
    }

    #[test]
    fn every_build_runs_from_any_folder_on_any_processor_and_needs_no_openssl() {
        let options = cmake_options(&pins().llama_cpp, "cpu").unwrap();

        for option in [
            "-DCMAKE_INSTALL_RPATH=$ORIGIN",
            "-DGGML_BACKEND_DL=ON",
            "-DGGML_CPU_ALL_VARIANTS=ON",
            "-DGGML_NATIVE=OFF",
            "-DLLAMA_OPENSSL=OFF",
            "-DLLAMA_USE_PREBUILT_UI=OFF",
        ] {
            assert!(
                options.contains(&option.to_owned()),
                "{option}: {options:?}"
            );
        }
    }

    #[test]
    fn the_build_names_itself_as_the_pinned_one() {
        let options = cmake_options(&pins().llama_cpp, "cpu").unwrap();

        assert!(options.contains(&"-DLLAMA_BUILD_NUMBER=13368".to_owned()));
        assert!(options.contains(&"-DLLAMA_BUILD_COMMIT=7b923e60a".to_owned()));
    }

    #[test]
    fn a_variant_that_cannot_be_built_is_refused_with_those_that_can() {
        let refused = cmake_options(&pins().llama_cpp, "rocm").unwrap_err();

        assert!(
            refused.to_string().contains("cpu, vulkan, cuda"),
            "{refused}"
        );
    }

    #[test]
    fn the_files_are_those_of_llama_cpp_s_archive_without_cuda_s_libraries() {
        let files = files(&pins(), "linux-x86_64", "cuda").unwrap();

        assert!(files.contains(&"llama-server".to_owned()));
        assert!(files.contains(&"libggml-cuda.so".to_owned()));
        assert!(!files.contains(&"libcudart.so.13".to_owned()));
    }
}
