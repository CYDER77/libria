use libria_domain::Timestamp;

/// The port through which the application reads the current time. Use
/// cases never read the system clock directly, so tests can set the time
/// and check what was recorded.
pub trait Clock {
    /// The current time.
    fn now(&self) -> Timestamp;
}
