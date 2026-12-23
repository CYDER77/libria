//! What the server's own errors say of a model it did not load.
//!
//! LibrIA checks a file before the server starts (see `model_file`), so this
//! only completes those checks: a reason that shows once the weights are
//! read. The words are llama.cpp's and may change with a build; the tests of
//! tests/real_server.rs keep the main ones in step with the pinned one.

use libria_domain::Reason;

/// The reason `errors`, the server's error lines, give for not loading a
/// model, by the first line that is understood. `None` when none is: the
/// failure is then told as it is, with the lines.
pub(crate) fn reason_in(errors: &str) -> Option<Reason> {
    errors.lines().find_map(|line| {
        MEANINGS
            .iter()
            .find(|(words, _)| words.iter().all(|word| line.contains(word)))
            .map(|(_, reason)| reason.clone())
    })
}

/// The words that all are in a line, and the reason it then gives.
const MEANINGS: [(&[&str], Reason); 9] = [
    (
        &["chat template parsing error"],
        Reason::UnsupportedChatTemplate,
    ),
    (&["not within the file bounds"], Reason::DamagedFile),
    (&["corrupted model"], Reason::DamagedFile),
    (&["tensor '", "' not found"], Reason::MissingFiles(None)),
    (&["failed to load GGUF split"], Reason::MissingFiles(None)),
    (&["failed to allocate"], Reason::TooLarge(None)),
    (&["unable to allocate"], Reason::TooLarge(None)),
    (&["Cannot allocate memory"], Reason::TooLarge(None)),
    // Vulkan's names for the memory of the card and of the computer:
    // ErrorOutOfDeviceMemory and ErrorOutOfHostMemory.
    (&["ErrorOutOf", "Memory"], Reason::TooLarge(None)),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines of the pinned build, for files made to fail and memory made to
    /// lack.
    #[test]
    fn the_errors_of_the_pinned_build_are_understood() {
        let cases = [
            (
                "srv    load_model: chat template parsing error: unknown filter",
                Reason::UnsupportedChatTemplate,
            ),
            (
                "llama_model_load: error loading model: tensor 'blk.9.ffn_up.weight' data is not \
                 within the file bounds, model is corrupted or incomplete",
                Reason::DamagedFile,
            ),
            (
                "llama_model_load: error loading model: check_tensor_dims: tensor \
                 'blk.5.attn_q.weight' not found",
                Reason::MissingFiles(None),
            ),
            (
                "llama_model_load: error loading model: llama_model_loader: failed to load GGUF \
                 split from m-00002-of-00002.gguf",
                Reason::MissingFiles(None),
            ),
            (
                "llama_model_load: error loading model: mmap failed: Cannot allocate memory",
                Reason::TooLarge(None),
            ),
            (
                "llama_model_load: error loading model: unable to allocate CPU_REPACK buffer",
                Reason::TooLarge(None),
            ),
            (
                "cmn  common_init_: failed to initialize the context: failed to allocate buffer \
                 for kv cache",
                Reason::TooLarge(None),
            ),
            (
                "graph_reserve: failed to allocate compute buffers",
                Reason::TooLarge(None),
            ),
            (
                "ggml_vulkan: vk::Device::allocateMemory: ErrorOutOfDeviceMemory",
                Reason::TooLarge(None),
            ),
        ];

        for (line, reason) in cases {
            assert_eq!(reason_in(line), Some(reason), "{line}");
        }
    }

    #[test]
    fn the_first_error_understood_gives_the_reason() {
        let errors = "llama_model_load: tensor 'blk.5.attn_q.weight' not found\n\
                      srv    load_model: failed to allocate compute buffers\n\
                      srv  server_run_i: exiting due to model loading error";

        assert_eq!(reason_in(errors), Some(Reason::MissingFiles(None)));
    }

    #[test]
    fn errors_that_are_not_understood_give_no_reason() {
        for errors in [
            "",
            "srv  server_run_i: exiting due to model loading error",
            "llama_model_load: error loading model: invalid vector subscript",
            "load_backend: device not found",
        ] {
            assert_eq!(reason_in(errors), None, "{errors}");
        }
    }
}
