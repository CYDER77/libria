//! On the other systems, macOS among them, no way to end the server with
//! the app was found yet: none is started, rather than one that may stay
//! behind with gigabytes of memory.

use std::io;
use std::process::{Child, Command};

#[derive(Debug)]
pub(super) struct Tie;

pub(super) fn spawn(_: &mut Command) -> io::Result<(Child, Tie)> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "the engine cannot be tied to the app on this system",
    ))
}

pub(super) fn ask_to_stop(child: &mut Child) -> io::Result<()> {
    child.kill()
}
