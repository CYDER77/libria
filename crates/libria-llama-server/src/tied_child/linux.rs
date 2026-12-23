//! Linux sends a signal of our choice to a process when the thread that
//! started it ends, be it with the whole app and by `kill -9`.

use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command};

use rustix::io::Errno;
use rustix::process::{
    Pid, Signal, getpid, getppid, kill_process, set_parent_process_death_signal,
};

/// Nothing to hold: the kernel remembers.
#[derive(Debug)]
pub(super) struct Tie;

#[allow(unsafe_code)]
pub(super) fn spawn(command: &mut Command) -> io::Result<(Child, Tie)> {
    let app = getpid();
    let end_with_the_app = move || {
        set_parent_process_death_signal(Some(Signal::KILL))?;
        // The app may have ended just before: no signal would come.
        if getppid() == Some(app) {
            Ok(())
        } else {
            Err(Errno::SRCH.into())
        }
    };
    // SAFETY: the closure runs in the child between `fork` and `exec`,
    // where another thread of the app may have held a lock when it was
    // copied, so it must neither allocate nor lock. It makes two system
    // calls, compares two numbers, and makes an error out of a number,
    // which takes no memory.
    unsafe { command.pre_exec(end_with_the_app) };
    Ok((command.spawn()?, Tie))
}

/// SIGTERM, on which the server frees the model and exits.
pub(super) fn ask_to_stop(child: &mut Child) -> io::Result<()> {
    Ok(kill_process(Pid::from_child(child), Signal::TERM)?)
}
