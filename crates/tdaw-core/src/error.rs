use thiserror::Error;

/// Result type used by the TDAW algorithm core.
pub type Result<T> = std::result::Result<T, TdawError>;

/// Typed failures returned by the algorithm instead of panicking.
#[derive(Debug, Error, PartialEq)]
pub enum TdawError {
    #[error("an update vector must not be empty")]
    EmptyUpdate,

    #[error("the client evidence list must not be empty")]
    EmptyEvidence,

    #[error("dimension mismatch: expected {expected}, got {actual}")]
    DimensionMismatch { expected: usize, actual: usize },

    #[error("missing weight decision for client {0}")]
    MissingDecision(String),

    #[error("no accepted client update is available for aggregation")]
    NoAcceptedUpdates,

    #[error("trim fraction must be in [0, 0.5), got {0}")]
    InvalidTrimFraction(f64),

    #[error("invalid configuration: {0}")]
    InvalidConfig(String),

    #[error("a robust statistic requires at least one finite value")]
    NoFiniteValues,

    #[error("non-finite value found in an update selected for aggregation")]
    NonFiniteAcceptedUpdate,
}
