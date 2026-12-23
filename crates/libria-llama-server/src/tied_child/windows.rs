//! Windows ends the processes of a Job Object when the last handle to it
//! is closed, which the system does itself for an app that ends, however
//! it ends.
//!
//! Compiled, but never run yet: the maintainers develop on Linux.

use std::io;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};

use win32job::{ExtendedLimitInfo, Job};

/// The job the server is in, open for as long as the server should run.
#[derive(Debug)]
pub(super) struct Tie {
    _job: Job,
}

/// `CREATE_NO_WINDOW`: no console window opens beside the app.
const NO_WINDOW: u32 = 0x0800_0000;

pub(super) fn spawn(command: &mut Command) -> io::Result<(Child, Tie)> {
    let mut limits = ExtendedLimitInfo::new();
    limits.limit_kill_on_job_close();
    let job = Job::create_with_limit_info(&limits).map_err(io::Error::other)?;
    let mut child = command.creation_flags(NO_WINDOW).spawn()?;
    // Between the two, for a moment, an app that ends leaves the server
    // behind: the standard library cannot start a process in a job.
    if let Err(error) = job.assign_process(child.as_raw_handle() as isize) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(io::Error::other(error));
    }
    Ok((child, Tie { _job: job }))
}

/// Windows has no SIGTERM, and the server has no window to close: it is
/// ended at once. It writes no file, so nothing is lost.
pub(super) fn ask_to_stop(child: &mut Child) -> io::Result<()> {
    child.kill()
}
