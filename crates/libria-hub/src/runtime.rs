use std::future::Future;
use std::io;
use std::sync::mpsc;
use std::thread;

use tokio::runtime::{Builder, Handle, Runtime};

/// The async runtime that runs `hf-hub`'s requests for the blocking ports.
///
/// An async function does not run when called: it gives a future, a task
/// that a runtime moves forward as the network answers. `block_on` waits
/// for one future to finish, which turns each async call into a blocking
/// one, as the ports want. `hf-hub`'s own blocking API does exactly that,
/// but only for whole calls: a download could then neither be resumed nor
/// cancelled. Owning the runtime lets the downloader read a file one piece
/// at a time instead.
///
/// The runtime is owned by a small thread of its own, which shuts it down
/// once this value is dropped. Dropping a tokio runtime directly blocks
/// until its threads end, which tokio forbids (it panics) when the drop
/// happens inside async code, as it could in the desktop app.
pub(crate) struct AsyncRuntime {
    handle: Handle,
    // Never sent on: dropping it is the signal to shut the runtime down.
    _stop: mpsc::Sender<()>,
}

impl AsyncRuntime {
    /// Starts the runtime. Multi-threaded, because the Xet transfers of
    /// `hf-hub` need such a runtime; two workers are plenty for one
    /// request at a time.
    pub(crate) fn start() -> io::Result<Self> {
        let runtime = Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("libria-hub")
            .enable_all()
            .build()?;
        let handle = runtime.handle().clone();
        let (stop, stopped) = mpsc::channel::<()>();
        thread::Builder::new()
            .name("libria-hub-owner".to_owned())
            .spawn(move || keep_until_stopped(runtime, &stopped))?;
        Ok(Self {
            handle,
            _stop: stop,
        })
    }

    /// Runs `future` to its end and gives its output, blocking the calling
    /// thread meanwhile. Must not be called from async code: tokio panics
    /// when a runtime thread blocks.
    pub(crate) fn block_on<F: Future>(&self, future: F) -> F::Output {
        // On a multi-threaded runtime the workers drive the network and the
        // timers, so a handle can wait for a future from any thread.
        self.handle.block_on(future)
    }
}

/// Holds `runtime` until the sender of `stopped` is dropped, then shuts it
/// down without waiting for its threads.
fn keep_until_stopped(runtime: Runtime, stopped: &mpsc::Receiver<()>) {
    // Only an error can come: nothing is ever sent.
    let _ = stopped.recv();
    runtime.shutdown_background();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_future_runs_to_its_end() {
        let runtime = AsyncRuntime::start().unwrap();

        let answer = runtime.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            42
        });

        assert_eq!(answer, 42);
    }

    #[test]
    fn the_runtime_can_be_dropped_inside_async_code() {
        let runtime = AsyncRuntime::start().unwrap();
        let outer = Builder::new_current_thread().build().unwrap();

        // Dropping a tokio runtime here would panic.
        outer.block_on(async move { drop(runtime) });
    }
}
