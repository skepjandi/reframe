//! How much the device can take.

/// Nothing the user asked for is ever left out because of it; only work ahead of time waits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Strain {
    #[default]
    Calm,
    /// Warm, or the user saves power.
    Warm,
    /// The system slows things down already.
    Hot,
}
