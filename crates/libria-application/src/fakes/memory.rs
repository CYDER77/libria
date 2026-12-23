use crate::ports::SystemMemory;

/// A computer with as much memory as a test says, or one that does not
/// say.
#[derive(Debug, Clone, Copy, Default)]
pub struct FakeSystemMemory {
    total_bytes: Option<u64>,
    available_bytes: Option<u64>,
}

impl FakeSystemMemory {
    /// A computer with `bytes` of memory, all of it to spare.
    pub fn with_available(bytes: u64) -> Self {
        Self {
            total_bytes: Some(bytes),
            available_bytes: Some(bytes),
        }
    }

    /// The same computer, with `bytes` of memory in all.
    pub fn out_of(self, bytes: u64) -> Self {
        Self {
            total_bytes: Some(bytes),
            ..self
        }
    }

    /// A computer that does not say how much memory it has.
    pub fn unknown() -> Self {
        Self::default()
    }
}

impl SystemMemory for FakeSystemMemory {
    fn total_bytes(&self) -> Option<u64> {
        self.total_bytes
    }

    fn available_bytes(&self) -> Option<u64> {
        self.available_bytes
    }
}
