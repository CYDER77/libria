//! The real time, the real random ids and the real memory, behind the
//! application's [`Clock`], [`IdGenerator`] and [`SystemMemory`] ports.

use std::time::{SystemTime, UNIX_EPOCH};

use libria_application::ports::{Clock, IdGenerator, SystemMemory};
use libria_domain::{ConversationId, Timestamp};
use sysinfo::{MemoryRefreshKind, System};
use uuid::Uuid;

/// Reads the operating system's clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_unix_millis(unix_millis(SystemTime::now()))
    }
}

/// Makes random (version 4) UUIDs, which are unique in practice without
/// asking anyone.
#[derive(Debug, Clone, Copy, Default)]
pub struct RandomIds;

impl IdGenerator for RandomIds {
    fn new_conversation_id(&mut self) -> ConversationId {
        ConversationId::from_uuid(Uuid::new_v4())
    }
}

/// Reads how much memory the computer has to spare, through the `sysinfo`
/// crate, which knows how to ask Linux, macOS and Windows.
#[derive(Debug, Clone, Copy, Default)]
pub struct MachineMemory;

impl SystemMemory for MachineMemory {
    fn available_bytes(&self) -> Option<u64> {
        // A fresh reading each time: the port is asked rarely (when a
        // repository's files are listed), and reading only the RAM is
        // quick.
        let mut system = System::new();
        system.refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());
        // 0 is what sysinfo gives when the system did not tell.
        Some(system.available_memory()).filter(|&bytes| bytes > 0)
    }
}

/// The milliseconds between the Unix epoch and `time`, negative before it.
/// A clock set some 292 million years away saturates rather than wraps.
fn unix_millis(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_millis()).unwrap_or(i64::MAX),
        Err(before) => i64::try_from(before.duration().as_millis())
            .map(|millis| -millis)
            .unwrap_or(i64::MIN),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_time_after_the_epoch_counts_the_milliseconds_since() {
        let time = UNIX_EPOCH + Duration::from_millis(1_500);

        assert_eq!(unix_millis(time), 1_500);
    }

    #[test]
    fn a_time_before_the_epoch_counts_negative_milliseconds() {
        let time = UNIX_EPOCH - Duration::from_millis(2_000);

        assert_eq!(unix_millis(time), -2_000);
    }

    #[test]
    fn the_system_clock_reads_the_current_time() {
        // 2026-01-01 00:00 UTC, before this code was written.
        let past = Timestamp::from_unix_millis(1_767_225_600_000);

        assert!(SystemClock.now() > past);
    }

    #[test]
    fn the_machine_has_some_memory_to_spare() {
        let available = MachineMemory.available_bytes();

        assert!(available.is_some_and(|bytes| bytes > 0), "{available:?}");
    }

    #[test]
    fn random_ids_are_version_4_uuids_and_differ() {
        let mut ids = RandomIds;

        let first = ids.new_conversation_id().as_uuid();
        let second = ids.new_conversation_id().as_uuid();

        assert_eq!(first.get_version_num(), 4);
        assert_ne!(first, second);
    }
}
