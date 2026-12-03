//! [`ProgressPacer`]: lets a download's progress through to the window at
//! a steady pace. The downloader reports it after each piece received,
//! which can be hundreds of times a second; the window needs a few.

use std::time::{Duration, Instant};

use libria_domain::DownloadProgress;

/// How often a download's progress reaches the window, at most.
pub(crate) const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);

/// Decides which progress reports to pass on: the first at once, then at
/// most one per interval. The latest one held back is kept, to be given
/// once the download stops, so the last word is always the true count.
#[derive(Debug)]
pub(crate) struct ProgressPacer {
    interval: Duration,
    last_sent: Option<Instant>,
    held: Option<DownloadProgress>,
}

impl ProgressPacer {
    /// A pacer passing at most one report per `interval`.
    pub(crate) fn every(interval: Duration) -> Self {
        Self {
            interval,
            last_sent: None,
            held: None,
        }
    }

    /// The report to pass on now, if any, given `progress` arriving at
    /// `now`. One not passed on is held instead.
    pub(crate) fn offer(
        &mut self,
        progress: DownloadProgress,
        now: Instant,
    ) -> Option<DownloadProgress> {
        let due = self
            .last_sent
            .is_none_or(|last| now.duration_since(last) >= self.interval);
        if due {
            self.last_sent = Some(now);
            self.held = None;
            Some(progress)
        } else {
            self.held = Some(progress);
            None
        }
    }

    /// The latest report held back, if any, to pass on once the download
    /// has stopped.
    pub(crate) fn take_held(&mut self) -> Option<DownloadProgress> {
        self.held.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn progress(bytes: u64) -> DownloadProgress {
        DownloadProgress::new(bytes, 10_000).unwrap()
    }

    fn pacer() -> (ProgressPacer, Instant) {
        (
            ProgressPacer::every(Duration::from_millis(250)),
            Instant::now(),
        )
    }

    fn after(start: Instant, millis: u64) -> Instant {
        start + Duration::from_millis(millis)
    }

    #[test]
    fn the_first_report_passes_at_once() {
        let (mut pacer, start) = pacer();

        assert_eq!(pacer.offer(progress(100), start), Some(progress(100)));
        assert_eq!(pacer.take_held(), None);
    }

    #[test]
    fn reports_within_the_interval_are_held_and_the_next_one_after_it_passes() {
        let (mut pacer, start) = pacer();
        pacer.offer(progress(100), start);

        let early = pacer.offer(progress(200), after(start, 100));
        let still_early = pacer.offer(progress(300), after(start, 249));
        let on_time = pacer.offer(progress(400), after(start, 250));

        assert_eq!(early, None);
        assert_eq!(still_early, None);
        assert_eq!(on_time, Some(progress(400)));
        assert_eq!(
            pacer.take_held(),
            None,
            "the report passed replaces those held"
        );
    }

    #[test]
    fn the_interval_counts_from_the_last_report_passed() {
        let (mut pacer, start) = pacer();
        pacer.offer(progress(100), start);
        pacer.offer(progress(200), after(start, 300));

        assert_eq!(pacer.offer(progress(300), after(start, 400)), None);
        assert_eq!(
            pacer.offer(progress(400), after(start, 550)),
            Some(progress(400))
        );
    }

    #[test]
    fn the_latest_report_held_is_given_once_and_only_once() {
        let (mut pacer, start) = pacer();
        pacer.offer(progress(100), start);
        pacer.offer(progress(200), after(start, 10));
        pacer.offer(progress(300), after(start, 20));

        assert_eq!(pacer.take_held(), Some(progress(300)));
        assert_eq!(pacer.take_held(), None);
    }
}
