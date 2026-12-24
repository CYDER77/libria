//! The graphics cards the engine would use and their memory, which it lists
//! itself: LibrIA needs no library of its own for it.

use std::env;
use std::io::{self, Read};
use std::process::Stdio;
use std::time::Duration;

use crate::tied_child::TiedChild;
use crate::window::Card;
use crate::{ServerProgram, command};

/// How long the engine has to list its devices: it takes a fifth of a
/// second.
const LIST_TIME: Duration = Duration::from_secs(5);

/// More than any list, or its log, takes, in bytes.
const LONGEST_LIST: u64 = 64 * 1024;

/// The first line of the list, which is there even when it is empty.
const TITLE: &str = "Available devices:";

/// The graphics cards `program`, already checked, would use, in its order;
/// none when it would use none, `None` when it does not say.
pub(crate) fn cards(program: &ServerProgram) -> Option<Vec<Card>> {
    match list(program) {
        Ok(Listed { list, log }) => {
            let cards = cards_in(&list, &log);
            if cards.is_none() {
                tracing::warn!("llama-server's list of devices is not understood: {list:?}");
            }
            cards
        }
        Err(error) => {
            tracing::warn!("llama-server does not list its devices: {error}");
            None
        }
    }
}

/// What the program answers when asked for its devices.
struct Listed {
    list: String,
    /// What it says of them while it looks for them.
    log: String,
}

fn list(program: &ServerProgram) -> io::Result<Listed> {
    let mut command = command::list_devices(program, env::vars_os());
    let (output, program_output) = io::pipe()?;
    let (errors, program_errors) = io::pipe()?;
    command
        .stdin(Stdio::null())
        .stdout(program_output)
        .stderr(program_errors);
    let mut process = TiedChild::spawn(command)?;
    // Some lines, which the pipes hold until they are read below.
    let status = process
        .status_within(LIST_TIME)
        .ok_or(io::ErrorKind::TimedOut)?;
    if !status.success() {
        return Err(io::Error::other(status.to_string()));
    }
    let mut list = String::new();
    output.take(LONGEST_LIST).read_to_string(&mut list)?;
    let mut log = Vec::new();
    errors.take(LONGEST_LIST).read_to_end(&mut log)?;
    let log = String::from_utf8_lossy(&log).into_owned();
    Ok(Listed { list, log })
}

/// The cards in `list`, one per line, which ends with the memory of the
/// card: `Vulkan0: Some name (32297 MiB, 30250 MiB free)`. `log` tells
/// whether that memory is its own.
fn cards_in(list: &str, log: &str) -> Option<Vec<Card>> {
    let (_, lines) = list.split_once(TITLE)?;
    lines
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && *line != "(none)")
        .map(|line| {
            let (card, memory) = line.strip_suffix(" MiB free)")?.rsplit_once(" (")?;
            let (total, free) = memory.split_once(" MiB, ")?;
            let (name, _) = card.split_once(": ")?;
            Some(Card {
                total_bytes: mib(total)?,
                free_bytes: mib(free)?,
                shares_memory: shares_memory(name, log),
            })
        })
        .collect()
}

/// Whether the card the list calls `name` shares the computer's memory, by
/// the line the Vulkan backend logs for each card it finds:
/// `ggml_vulkan: 0 = Some name | uma: 1 | ...` for `Vulkan0`. The other
/// backends say nothing of it.
fn shares_memory(name: &str, log: &str) -> Option<bool> {
    let number = name.strip_prefix("Vulkan")?;
    let found = format!("ggml_vulkan: {number} = ");
    let line = log.lines().find(|line| line.contains(&found))?;
    let (_, unified) = line.split_once("| uma: ")?;
    Some(!unified.starts_with('0'))
}

fn mib(number: &str) -> Option<u64> {
    let mib: u64 = number.parse().ok()?;
    Some(mib.saturating_mul(1024 * 1024))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1024 * 1024;

    /// What the pinned build says of a laptop with a second card.
    const LIST: &str = "Available devices:\n  \
        Vulkan0: AMD Radeon 890M Graphics (RADV STRIX1) (32297 MiB, 30250 MiB free)\n  \
        Vulkan1: NVIDIA GeForce RTX 4080 SUPER (16376 MiB, 15000 MiB free)\n";
    const LOG: &str = "0.00.301.336 D ggml_vulkan: Found 2 Vulkan devices:\n\
        0.00.301.454 D ggml_vulkan: 0 = AMD Radeon 890M Graphics (RADV STRIX1) (radv) | uma: 1 \
        | rebar: 1 | fp16: dot2\n\
        0.00.301.455 D ggml_vulkan: 1 = NVIDIA GeForce RTX 4080 SUPER (NVIDIA) | uma: 0 | fp16: 1\n";

    #[test]
    fn each_card_comes_with_its_memory_and_whether_it_is_its_own() {
        assert_eq!(
            cards_in(LIST, LOG),
            Some(vec![
                Card {
                    total_bytes: 32_297 * MIB,
                    free_bytes: 30_250 * MIB,
                    shares_memory: Some(true),
                },
                Card {
                    total_bytes: 16_376 * MIB,
                    free_bytes: 15_000 * MIB,
                    shares_memory: Some(false),
                },
            ])
        );
    }

    #[test]
    fn whether_a_card_shares_the_memory_is_not_guessed() {
        let cuda = "Available devices:\n  CUDA0: NVIDIA RTX (16376 MiB, 15000 MiB free)\n";

        for (list, log) in [(LIST, ""), (cuda, LOG)] {
            let cards = cards_in(list, log).unwrap();
            assert_eq!(cards[0].shares_memory, None, "{list}");
        }
    }

    #[test]
    fn an_engine_without_a_device_has_no_card() {
        assert_eq!(cards_in("Available devices:\n  (none)\n", ""), Some(vec![]));
    }

    #[test]
    fn a_list_that_is_not_understood_tells_nothing() {
        for list in [
            "",
            "error: invalid argument: --list-devices",
            "Available devices:\n  Vulkan0: Some card (a lot of memory)\n",
        ] {
            assert_eq!(cards_in(list, ""), None, "{list:?}");
        }
    }
}
