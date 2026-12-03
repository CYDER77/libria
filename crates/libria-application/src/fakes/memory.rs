use crate::ports::SystemMemory;

/// A computer with as much memory to spare as a test says, or one that
/// does not say.
#[derive(Debug, Clone, Copy, Default)]
pub struct FakeSystemMemory {
    available_bytes: Option<u64>,
}

impl FakeSystemMemory {
    /// A computer with `bytes` of memory to spare.
    pub fn with_available(bytes: u64) -> Self {
        Self {
            available_bytes: Some(bytes),
        }
    }

    /// A computer that does not say how much memory it has to spare.
    pub fn unknown() -> Self {
        Self::default()
    }
}

impl SystemMemory for FakeSystemMemory {
    fn available_bytes(&self) -> Option<u64> {
        self.available_bytes
    }
}
