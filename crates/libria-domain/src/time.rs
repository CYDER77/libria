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
    pub fn from_unix_millis(millis: i64) -> Self {
        Self(millis)
    }

    /// The milliseconds since the Unix epoch, for adapters that store or
    /// display the time.
    pub fn as_unix_millis(self) -> i64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timestamp_gives_back_the_milliseconds_it_was_made_from() {
        assert_eq!(
            Timestamp::from_unix_millis(1_764_547_200_000).as_unix_millis(),
            1_764_547_200_000
        );
    }

    #[test]
    fn a_later_timestamp_compares_greater() {
        let earlier = Timestamp::from_unix_millis(1_000);
        let later = Timestamp::from_unix_millis(2_000);

        assert!(earlier < later);
    }
}
