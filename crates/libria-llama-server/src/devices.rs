//! The memory of the graphics cards the engine would use, which it lists
//! itself: LibrIA needs no library of its own for it.

use std::env;
use std::io::{self, Read};
use std::process::Stdio;
use std::time::Duration;

use crate::tied_child::TiedChild;
use crate::{ServerProgram, command};

/// How long the engine has to list its devices: it takes a fifth of a
/// second.
const LIST_TIME: Duration = Duration::from_secs(5);

/// More than any list takes, in bytes.
const LONGEST_LIST: u64 = 64 * 1024;

/// The first line of the list, which is there even when it is empty.
const TITLE: &str = "Available devices:";

/// The memory free on the graphics cards `program`, already checked, would
/// use, in bytes; 0 when it would use none, `None` when it does not say.
///
/// A graphics chip that shares the computer's memory is not told from a card
/// with its own: its free memory is part of the computer's.
pub(crate) fn free_memory(program: &ServerProgram) -> Option<u64> {
    match list(program) {
        Ok(list) => {
            let free = free_in(&list);
            if free.is_none() {
                tracing::warn!("llama-server's list of devices is not understood: {list:?}");
            }
            free
        }
        Err(error) => {
            tracing::warn!("llama-server does not list its devices: {error}");
            None
        }
    }
}

/// What the program answers when asked for its devices.
fn list(program: &ServerProgram) -> io::Result<String> {
    let mut command = command::list_devices(program, env::vars_os());
    let (output, program_output) = io::pipe()?;
    command
        .stdin(Stdio::null())
        .stdout(program_output)
        .stderr(Stdio::null());
    let mut process = TiedChild::spawn(command)?;
    // Some lines, which the pipe holds until they are read below.
    let status = process
        .status_within(LIST_TIME)
        .ok_or(io::ErrorKind::TimedOut)?;
    if !status.success() {
        return Err(io::Error::other(status.to_string()));
    }
    let mut list = String::new();
    output.take(LONGEST_LIST).read_to_string(&mut list)?;
    Ok(list)
}

/// The free memory in `list`, the devices' lines added up. A line ends with
/// the memory of the device: `(32297 MiB, 30250 MiB free)`.
fn free_in(list: &str) -> Option<u64> {
    let (_, devices) = list.split_once(TITLE)?;
    let mut free_mib: u64 = 0;
    for device in devices.lines().map(str::trim) {
        if device.is_empty() || device == "(none)" {
            continue;
        }
        let (_, free) = device.strip_suffix(" MiB free)")?.rsplit_once(", ")?;
        free_mib = free_mib.saturating_add(free.parse().ok()?);
    }
    Some(free_mib.saturating_mul(1024 * 1024))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1024 * 1024;

    #[test]
    fn the_free_memory_of_every_device_adds_up() {
        let list = "Available devices:\n  \
                    Vulkan0: AMD Radeon 890M Graphics (RADV STRIX1) (32297 MiB, 30250 MiB free)\n  \
                    Vulkan1: NVIDIA GeForce RTX 4080 SUPER (16376 MiB, 15000 MiB free)\n";

        assert_eq!(free_in(list), Some((30_250 + 15_000) * MIB));
    }

    #[test]
    fn an_engine_without_a_device_has_no_graphics_memory() {
        assert_eq!(free_in("Available devices:\n  (none)\n"), Some(0));
    }

    #[test]
    fn a_list_that_is_not_understood_tells_nothing() {
        for list in [
            "",
            "error: invalid argument: --list-devices",
            "Available devices:\n  Vulkan0: Some card (a lot of memory)\n",
        ] {
            assert_eq!(free_in(list), None, "{list:?}");
        }
    }
}
