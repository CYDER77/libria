//! A child process that ends with the app, however the app ends. A server
//! left behind would hold gigabytes of memory, and no one would know it.
//! Each system has its own way, in a module of its own.

use std::io;
use std::process::{Child, Command, ExitStatus};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
#[path = "tied_child/linux.rs"]
mod system;
#[cfg(windows)]
#[path = "tied_child/windows.rs"]
mod system;
#[cfg(not(any(target_os = "linux", windows)))]
#[path = "tied_child/unsupported.rs"]
mod system;

/// How often a process that is to end is looked at.
const POLL: Duration = Duration::from_millis(5);

/// A running program that ends with the app, or when this is dropped.
#[derive(Debug)]
pub(crate) struct TiedChild {
    child: Child,
    /// What ties it to the app, where that is a thing to hold.
    _tie: system::Tie,
}

impl TiedChild {
    /// Starts `command`. On Linux the program also ends with the thread that
    /// calls this, so that thread must last as long as the program should.
    // Takes the command whole: it holds the other end of the program's
    // output, which would never end while this process keeps it open.
    pub(crate) fn spawn(mut command: Command) -> io::Result<Self> {
        let (child, tie) = system::spawn(&mut command)?;
        Ok(Self { child, _tie: tie })
    }

    /// How the program ended, or `None` while it runs.
    pub(crate) fn status(&mut self) -> Option<ExitStatus> {
        self.child.try_wait().ok().flatten()
    }

    /// How the program ended, given `limit` to do so.
    pub(crate) fn status_within(&mut self, limit: Duration) -> Option<ExitStatus> {
        let asked = Instant::now();
        loop {
            let status = self.status();
            if status.is_some() || asked.elapsed() >= limit {
                return status;
            }
            thread::sleep(POLL);
        }
    }

    /// Asks the program to end, and kills it if it has not after `limit`.
    pub(crate) fn stop(&mut self, limit: Duration) -> Option<ExitStatus> {
        if let Some(status) = self.status() {
            return Some(status);
        }
        if let Err(error) = system::ask_to_stop(&mut self.child) {
            tracing::warn!("cannot ask the server to stop: {error}");
        } else if let Some(status) = self.status_within(limit) {
            return Some(status);
        }
        self.kill()
    }

    fn kill(&mut self) -> Option<ExitStatus> {
        // Both fail only when the program has ended already.
        let _ = self.child.kill();
        self.child.wait().ok()
    }
}

impl Drop for TiedChild {
    fn drop(&mut self) {
        if self.status().is_none() {
            self.kill();
        }
    }
}

#[cfg(test)]
#[cfg(target_os = "linux")]
mod tests {
    use std::os::unix::process::ExitStatusExt;

    use super::*;

    const LONG: Duration = Duration::from_secs(10);

    fn shell(script: &str) -> TiedChild {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        TiedChild::spawn(command).unwrap()
    }

    #[test]
    fn a_program_that_ends_gives_its_status() {
        let mut child = shell("exit 3");

        assert_eq!(child.status_within(LONG).unwrap().code(), Some(3));
        // Asking again, or stopping it, gives the same.
        assert_eq!(child.stop(LONG).unwrap().code(), Some(3));
    }

    #[test]
    fn a_program_is_asked_to_stop_before_it_is_killed() {
        let (mut ready, started) = io::pipe().unwrap();
        let mut command = Command::new("/bin/sh");
        command
            .args([
                "-c",
                "trap 'exit 7' TERM; echo; while :; do sleep 0.01; done",
            ])
            .stdout(started);
        let mut child = TiedChild::spawn(command).unwrap();
        io::Read::read_exact(&mut ready, &mut [0]).unwrap();

        assert_eq!(child.stop(LONG).unwrap().code(), Some(7));
    }

    #[test]
    fn a_program_runs_until_its_time_is_up() {
        let mut child = shell("sleep 30");

        assert_eq!(child.status_within(Duration::from_millis(20)), None);
        assert_eq!(child.stop(LONG).unwrap().signal(), Some(15));
    }

    #[test]
    fn a_program_ends_with_the_thread_that_started_it() {
        let mut child = thread::spawn(|| shell("sleep 30")).join().unwrap();

        assert_eq!(child.status_within(LONG).unwrap().signal(), Some(9));
    }
}
