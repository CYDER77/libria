use std::time::Duration;

/// A moment in time, as milliseconds since the Unix epoch
/// (1970-01-01 00:00 UTC), for example when a conversation was created.
///
/// The domain never reads the clock itself, since that is I/O: the caller
/// provides the time. A plain count of milliseconds needs no date library,
/// orders correctly, and is stored as one integer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Timestamp(i64);

impl Timestamp {
    /// The moment `millis` milliseconds after the Unix epoch (before it,
    /// when negative).
    pub const fn from_unix_millis(millis: i64) -> Self {
        Self(millis)
    }

    /// The milliseconds since the Unix epoch, for adapters that store or
    /// display the time.
    pub fn as_unix_millis(self) -> i64 {
        self.0
    }

    /// The moment `duration` before this one, or the earliest moment a
    /// timestamp can hold when that is further back.
    pub fn earlier_by(self, duration: Duration) -> Self {
        let earlier = i64::try_from(duration.as_millis())
            .ok()
            .and_then(|millis| self.0.checked_sub(millis));
        Self(earlier.unwrap_or(i64::MIN))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_timestamp_gives_back_the_milliseconds_it_was_made_from() {
        assert_eq!(
            Timestamp::from_unix_millis(1_764_547_200_000).as_unix_millis(),
            1_764_547_200_000
        );
    }

    #[test]
    fn a_timestamp_earlier_by_a_duration_is_that_many_milliseconds_before() {
        let now = Timestamp::from_unix_millis(1_000_000);

        assert_eq!(
            now.earlier_by(Duration::from_secs(60)),
            Timestamp::from_unix_millis(940_000)
        );
    }

    #[test]
    fn going_back_further_than_the_earliest_moment_stops_there() {
        let earliest = Timestamp::from_unix_millis(i64::MIN);

        assert_eq!(earliest.earlier_by(Duration::from_secs(1)), earliest);
        assert_eq!(
            Timestamp::from_unix_millis(0).earlier_by(Duration::MAX),
            earliest
        );
    }

    #[test]
    fn a_later_timestamp_compares_greater() {
        let earlier = Timestamp::from_unix_millis(1_000);
        let later = Timestamp::from_unix_millis(2_000);

        assert!(earlier < later);
    }
}
