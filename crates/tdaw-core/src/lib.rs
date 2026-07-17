//! Pure algorithmic core for the TDAW-BFL workshop project.
//!
//! The crate intentionally has no runtime, Python, or machine-learning framework
//! dependencies. It computes compact update fingerprints, robust round scores,
//! temporal client trust, normalized weights, and robust aggregate vectors.

mod aggregate;
mod error;
mod fingerprint;
mod statistics;
mod types;
mod weighting;

pub use aggregate::{aggregate_weighted, coordinate_median, trimmed_mean};
pub use error::{Result, TdawError};
pub use fingerprint::compute_fingerprint;
pub use statistics::{median, median_absolute_deviation};
pub use types::{
    AggregateConfig, AggregationResult, ClientEvidence, ClientHistory, ClientUpdate,
    ComponentScores, Fingerprint, RoundOutcome, ScoringConfig, TdawConfig, TemporalConfig,
    WeightDecision, WeightingConfig,
};
pub use weighting::score_round;
