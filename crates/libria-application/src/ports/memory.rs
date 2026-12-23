/// The port through which the application learns how much memory the
/// computer has, to tell the user whether a model file is likely to fit
/// before they download it.
pub trait SystemMemory {
    /// How many bytes of memory the computer has in all, used or not, or
    /// `None` when the system does not say. A model larger than that never
    /// runs on it.
    fn total_bytes(&self) -> Option<u64>;

    /// How many bytes of memory a new program could take now without the
    /// system having to push others out to disk, or `None` when the system
    /// does not say. It changes as other programs run: read it when needed,
    /// never keep it.
    fn available_bytes(&self) -> Option<u64>;
}
