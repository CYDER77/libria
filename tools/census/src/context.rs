//! What a census is run in: the day, the code, the machine's memory.

use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use libria_application::ports::SystemMemory;

/// A day's worth of seconds.
const DAY: u64 = 24 * 60 * 60;

/// Today, in UTC, as "YYYY-MM-DD".
pub(crate) fn today() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    date_of(now)
}

/// The day `unix_seconds` after 1970-01-01 00:00 UTC falls on, as
/// "YYYY-MM-DD", in the proleptic Gregorian calendar.
pub(crate) fn date_of(unix_seconds: u64) -> String {
    // Howard Hinnant's `civil_from_days`, for days on or after the epoch:
    // counted from 0000-03-01, so that a leap day ends its year, in eras of
    // 400 years, which all have as many days.
    let shifted = unix_seconds / DAY + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = if month_from_march < 10 {
        month_from_march + 3
    } else {
        month_from_march - 9
    };
    let year = era * 400 + year_of_era + u64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// The commit the working tree is at, shortened, and whether it has
/// changes not committed besides the census's own output: what produced a
/// census. "unknown" outside a Git repository.
pub(crate) fn commit() -> String {
    let Some(commit) = git(&["rev-parse", "--short", "HEAD"]) else {
        return "unknown".to_owned();
    };
    let changes = git(&[
        "status",
        "--porcelain",
        "--",
        ".",
        ":(exclude)docs/compat",
        ":(exclude)compat/cache",
    ]);
    match changes {
        Some(changes) if changes.is_empty() => commit,
        _ => format!("{commit}, with changes not committed"),
    }
}

/// What `git` writes when run with `arguments`, trimmed, or `None` when it
/// fails.
fn git(arguments: &[&str]) -> Option<String> {
    let output = Command::new("git").args(arguments).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// The whole memory of the machine the census runs on, in bytes.
pub(crate) fn machine_memory() -> u64 {
    let mut system = sysinfo::System::new();
    system.refresh_memory();
    system.total_memory()
}

/// A memory of a set size, which the census judges every model against,
/// whatever the machine has free at the moment.
pub(crate) struct FixedMemory(pub u64);

impl SystemMemory for FixedMemory {
    fn total_bytes(&self) -> Option<u64> {
        Some(self.0)
    }

    fn available_bytes(&self) -> Option<u64> {
        Some(self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moment_is_dated_by_its_day_in_utc() {
        assert_eq!(date_of(0), "1970-01-01");
        assert_eq!(date_of(DAY - 1), "1970-01-01");
        assert_eq!(date_of(951_782_400), "2000-02-29");
        assert_eq!(date_of(1_700_000_000), "2023-11-14");
        assert_eq!(date_of(1_797_465_600), "2026-12-17");
        assert_eq!(date_of(4_107_542_400), "2100-03-01");
    }

    #[test]
    fn a_fixed_memory_is_always_the_same() {
        assert_eq!(FixedMemory(42).total_bytes(), Some(42));
        assert_eq!(FixedMemory(42).available_bytes(), Some(42));
    }
}
