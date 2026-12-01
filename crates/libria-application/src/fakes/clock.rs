use std::cell::Cell;

use libria_domain::Timestamp;

use crate::ports::Clock;

/// A clock that tells the time a test set, so recorded times are known in
/// advance. Set at the Unix epoch by default.
#[derive(Debug)]
pub struct FakeClock {
    // A `Cell` lets the test move the time through a shared reference,
    // while a use case is also holding the clock (`now` takes `&self`).
    now: Cell<Timestamp>,
}

impl FakeClock {
    /// A clock stopped at `time`.
    pub fn at(time: Timestamp) -> Self {
        Self {
            now: Cell::new(time),
        }
    }

    /// Moves the clock to `time`, forward or back.
    pub fn set(&self, time: Timestamp) {
        self.now.set(time);
    }
}

impl Default for FakeClock {
    fn default() -> Self {
        Self::at(Timestamp::from_unix_millis(0))
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Timestamp {
        self.now.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_tells_the_time_it_was_set_to() {
        let clock = FakeClock::at(Timestamp::from_unix_millis(1_000));

        assert_eq!(clock.now(), Timestamp::from_unix_millis(1_000));
    }

    #[test]
    fn it_can_be_moved_through_a_shared_reference() {
        let clock = FakeClock::at(Timestamp::from_unix_millis(1_000));
        let shared = &clock;

        shared.set(Timestamp::from_unix_millis(2_000));

        assert_eq!(clock.now(), Timestamp::from_unix_millis(2_000));
    }
}
