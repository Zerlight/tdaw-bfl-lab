use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Compact, interpretable evidence extracted from one client model update.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Fingerprint {
    pub l2_norm: f64,
    pub log_l2_norm: f64,
    pub mean_abs: f64,
    pub max_abs: f64,
    pub cosine_to_reference: Option<f64>,
    pub sign_agreement: Option<f64>,
    pub temporal_distance: Option<f64>,
    pub validation_loss_delta: Option<f64>,
    pub finite_ratio: f64,
}

/// Evidence supplied to round-level scoring for one client.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ClientEvidence {
    pub client_id: String,
    pub sample_count: u64,
    pub fingerprint: Fingerprint,
}

/// Persistent trust state for one client.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ClientHistory {
    pub trust: f64,
    pub last_anomaly: f64,
    pub anomaly_ema: f64,
    pub rounds_seen: u64,
}

impl Default for ClientHistory {
    fn default() -> Self {
        Self {
            trust: 0.7,
            last_anomaly: 0.0,
            anomaly_ema: 0.0,
            rounds_seen: 0,
        }
    }
}

/// Individual anomaly components, each normalized to `[0, 1]`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ComponentScores {
    pub norm: f64,
    pub direction: f64,
    pub sign: f64,
    pub temporal: f64,
    pub validation: f64,
}

/// Round-level feature thresholds and component weights.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ScoringConfig {
    pub epsilon: f64,
    pub min_finite_ratio: f64,
    pub absolute_max_norm: f64,
    pub reject_zero_norm: bool,
    pub min_rounds_before_zero_reject: u64,
    pub norm_z_soft: f64,
    pub norm_z_scale: f64,
    pub min_cosine: f64,
    pub cosine_span: f64,
    pub min_sign_agreement: f64,
    pub sign_span: f64,
    pub temporal_soft: f64,
    pub temporal_scale: f64,
    pub validation_loss_soft: f64,
    pub validation_loss_scale: f64,
    pub norm_weight: f64,
    pub direction_weight: f64,
    pub sign_weight: f64,
    pub temporal_weight: f64,
    pub validation_weight: f64,
    pub reject_threshold: f64,
    pub min_rounds_before_soft_reject: u64,
}

impl Default for ScoringConfig {
    fn default() -> Self {
        Self {
            epsilon: 1.0e-12,
            min_finite_ratio: 1.0,
            absolute_max_norm: 1.0e6,
            reject_zero_norm: false,
            min_rounds_before_zero_reject: 1,
            norm_z_soft: 2.5,
            norm_z_scale: 1.5,
            min_cosine: 0.0,
            cosine_span: 1.0,
            min_sign_agreement: 0.45,
            sign_span: 0.45,
            temporal_soft: 0.75,
            temporal_scale: 1.0,
            validation_loss_soft: 0.0,
            validation_loss_scale: 0.1,
            norm_weight: 1.0,
            direction_weight: 1.0,
            sign_weight: 1.0,
            temporal_weight: 0.75,
            validation_weight: 1.25,
            reject_threshold: 0.8,
            min_rounds_before_soft_reject: 1,
        }
    }
}

/// Cross-round trust update parameters.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TemporalConfig {
    pub rho: f64,
    pub worsening_penalty: f64,
    pub recovery_bonus: f64,
    pub initial_trust: f64,
}

impl Default for TemporalConfig {
    fn default() -> Self {
        Self {
            rho: 0.8,
            worsening_penalty: 0.25,
            recovery_bonus: 0.05,
            initial_trust: 0.7,
        }
    }
}

/// Converts trust/anomaly/sample count into normalized client weights.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WeightingConfig {
    pub sample_power: f64,
    pub trust_weight: f64,
    pub anomaly_weight: f64,
    pub temperature: f64,
    pub max_weight: f64,
    pub fallback_keep_best: bool,
}

impl Default for WeightingConfig {
    fn default() -> Self {
        Self {
            sample_power: 1.0,
            trust_weight: 2.0,
            anomaly_weight: 3.0,
            temperature: 1.0,
            max_weight: 0.4,
            fallback_keep_best: true,
        }
    }
}

/// Post-decision aggregation parameters.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AggregateConfig {
    pub clip_factor: f64,
    pub epsilon: f64,
    pub trimmed_fraction: f64,
}

impl Default for AggregateConfig {
    fn default() -> Self {
        Self {
            clip_factor: 2.0,
            epsilon: 1.0e-12,
            trimmed_fraction: 0.2,
        }
    }
}

/// Complete configuration for scoring, temporal trust, weighting, and aggregation.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TdawConfig {
    pub scoring: ScoringConfig,
    pub temporal: TemporalConfig,
    pub weighting: WeightingConfig,
    pub aggregate: AggregateConfig,
}

/// Explainable decision for one client in one round.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct WeightDecision {
    pub client_id: String,
    pub sample_count: u64,
    pub component_scores: ComponentScores,
    pub anomaly_score: f64,
    pub anomaly_innovation: f64,
    pub trust: f64,
    pub accepted: bool,
    pub reason_codes: Vec<String>,
    pub raw_weight: f64,
    pub normalized_weight: f64,
}

/// Result of scoring all clients in one round.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct RoundOutcome {
    pub decisions: Vec<WeightDecision>,
    pub next_histories: BTreeMap<String, ClientHistory>,
    pub used_fallback: bool,
}

/// One update vector identified by client ID.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ClientUpdate {
    pub client_id: String,
    pub values: Vec<f64>,
}

/// Weighted aggregate plus clipping diagnostics.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AggregationResult {
    pub aggregate: Vec<f64>,
    pub clipping_radius: f64,
    pub clipped_client_ids: Vec<String>,
    pub accepted_client_count: usize,
}
