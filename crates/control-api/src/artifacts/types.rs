use serde::{Deserialize, Serialize};

/// Aggregation method reported for a round.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AggregationMethod {
    /// Sample-count-weighted averaging.
    Fedavg,
    /// Coordinate-wise median aggregation.
    CoordinateMedian,
    /// Coordinate-wise trimmed-mean aggregation.
    TrimmedMean,
    /// Temporal-difference adaptive weighting.
    Tdaw,
}

/// Named TDAW ablation reported for a round.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AggregationVariant {
    /// Full temporal-difference hysteresis.
    Full,
    /// Current-fingerprint-only weighting.
    FingerprintOnly,
    /// Temporal exponential-moving-average weighting.
    TemporalEma,
}

/// Runtime backend that produced an aggregate.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AggregationBackend {
    /// Authoritative Rust TDAW implementation.
    RustTdaw,
    /// NumPy baseline implementation.
    Numpy,
    /// Rust robust-baseline bridge.
    RustBridge,
    /// Explicitly enabled NumPy fallback.
    NumpyFallback,
    /// Flower's aggregate-only SecAgg+ workflow.
    FlowerSecaggplus,
}

/// Server observability available for an aggregation round.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AggregationObservability {
    /// The server receives individual client model updates.
    IndividualUpdates,
    /// The server receives only the unmasked aggregate.
    AggregateOnly,
}

/// Provenance of per-node timing telemetry.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeTimingSource {
    /// Durations measured and reported by the logical client process.
    ClientReported,
}

/// Fixed logical-client phase durations, measured in milliseconds.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct NodeTimingPhases {
    /// Client preparation before the complete local-training call.
    pub startup: f64,
    /// Complete local-training call wall time.
    pub training: f64,
    /// Post-training experiment-harness attack transformation.
    pub attack_injection: f64,
    /// Application result serialization, excluding transport and TLS.
    pub serialization: f64,
    /// Client handler wall containing the four leaf phases.
    pub total: f64,
}

/// Client-reported operational timing telemetry for one logical node.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct NodeTiming {
    /// Measurement provenance; this telemetry is not trusted detector evidence.
    pub source: NodeTimingSource,
    /// Fixed phase durations in milliseconds.
    pub phases_ms: NodeTimingPhases,
}

/// Server-observed Flower record payload sizes for one SecAgg+ round.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct SecaggplusCommunication {
    /// Measurement method used for the payload estimate.
    pub measurement: String,
    /// Whether transport framing and protocol headers are included.
    pub transport_framing_included: bool,
    /// Paired plain-FedAvg model payload estimate.
    pub baseline_model_payload_bytes: u64,
    /// Flower record bytes sent by the server during the secure workflow.
    pub protocol_payload_bytes_sent: u64,
    /// Flower record bytes received by the server during the secure workflow.
    pub protocol_payload_bytes_received: u64,
    /// Sum of sent and received Flower record bytes.
    pub protocol_payload_bytes_total: u64,
    /// Difference from the paired plain-model payload estimate.
    pub payload_overhead_bytes: i64,
    /// Signed fractional overhead relative to the paired plain-model payload estimate.
    pub payload_overhead_ratio: f64,
}

/// Aggregate-only SecAgg+ protocol metadata observable by the server.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct SecureAggregationMetrics {
    /// Protocol label reported by the Flower workflow.
    pub protocol: String,
    /// Official Flower workflow implementation used by the run.
    pub workflow: String,
    /// Actual number of shares used for this round.
    pub num_shares: u64,
    /// Actual reconstruction threshold used for this round.
    pub threshold: u64,
    /// Number of clients sampled before the secure protocol began.
    pub sampled_client_count: u64,
    /// Number of masked vectors included in the recovered aggregate.
    pub contributing_client_count: u64,
    /// Sampled clients whose masked vectors did not contribute.
    pub dropout_count: u64,
    /// Server-observed application payload estimate.
    pub communication: SecaggplusCommunication,
}

/// Derived detector metrics for one aggregation round.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct DetectorMetrics {
    /// Whether contribution-weight-dependent detector metrics are defined.
    pub available: bool,
    /// Reason metrics are unavailable, or `None` when available.
    pub reason: Option<String>,
    /// Maximum weight counted as a detector-positive low weight.
    pub low_weight_threshold: f64,
    /// Number of currently malicious selected clients.
    pub malicious_support: u64,
    /// Number of currently honest selected clients.
    pub honest_support: u64,
    /// Fraction of honest clients that were strictly rejected.
    pub honest_rejection_rate: Option<f64>,
    /// Number of accepted client updates.
    pub accepted_count: u64,
    /// Detector true-positive rate when malicious support exists.
    pub tpr: Option<f64>,
    /// Detector false-positive rate when honest support exists.
    pub fpr: Option<f64>,
    /// Detector precision when at least one positive prediction exists.
    pub precision: Option<f64>,
    /// Detector F1 score when precision and recall are defined.
    pub f1: Option<f64>,
    /// Total normalized weight assigned to currently malicious clients.
    pub malicious_weight_mass: Option<f64>,
    /// Entropy of meaningful client contribution weights.
    pub weight_entropy: Option<f64>,
}

/// Named round timing phases, all measured in milliseconds.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct TimingBreakdown {
    /// Sum of complete per-client training wall times.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_training: Option<f64>,
    /// Simulator attack-injection time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attack_injection: Option<f64>,
    /// Sum of server validation evaluation wall times.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_validation: Option<f64>,
    /// End-to-end selected aggregation path wall time.
    pub aggregation_wall: f64,
    /// Global test-set evaluation time.
    pub test_evaluation: f64,
    /// Round wall time through mode-specific aggregate bookkeeping.
    pub round_wall: f64,
    /// Python contiguous-array conversion time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub python_array_conversion: Option<f64>,
    /// Python input JSON serialization time for TDAW.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub python_input_json_serialization: Option<f64>,
    /// Python output JSON deserialization time for TDAW.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub python_output_json_deserialization: Option<f64>,
    /// Wall time inside the Rust bridge call.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bridge_call_wall: Option<f64>,
    /// Total Python/Rust bridge wall time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bridge_total_wall: Option<f64>,
    /// Rust input-array copy time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rust_input_copy: Option<f64>,
    /// Rust input JSON deserialization time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rust_input_json_deserialization: Option<f64>,
    /// Rust fingerprint extraction time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rust_fingerprinting: Option<f64>,
    /// Rust anomaly scoring and weighting time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rust_scoring_weighting: Option<f64>,
    /// Rust clipping and aggregation time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rust_aggregation: Option<f64>,
    /// Rust aggregate-array response conversion time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rust_output_array_conversion: Option<f64>,
    /// Rust response JSON serialization time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rust_output_json_serialization: Option<f64>,
    /// Baseline aggregation implementation time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baseline_aggregation: Option<f64>,
    /// Total baseline aggregation path wall time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baseline_total_wall: Option<f64>,
    /// Server-observed Flower round wall through completed aggregation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flower_round_through_aggregation: Option<f64>,
    /// Maximum client-reported total wall among contributing visible-update nodes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flower_client_total_max: Option<f64>,
    /// Server-derived orchestration estimate that partly depends on an untrusted
    /// client-reported total; it is not pure network latency.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flower_transport_and_scheduling_residual: Option<f64>,
    /// SecAgg+ setup-stage wall time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secaggplus_setup: Option<f64>,
    /// SecAgg+ key-sharing-stage wall time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secaggplus_share_keys: Option<f64>,
    /// SecAgg+ masked-vector-collection wall time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secaggplus_collect_masked_vectors: Option<f64>,
    /// SecAgg+ unmask-stage wall time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secaggplus_unmask: Option<f64>,
    /// Total SecAgg+ workflow wall time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secaggplus_protocol: Option<f64>,
}

/// Public metric response assembled from version 2 JSONL events.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RoundMetric {
    /// One-based training round.
    pub round: u32,
    /// Global test accuracy after aggregation.
    pub test_accuracy: f64,
    /// Global test loss after aggregation.
    pub test_loss: f64,
    /// Configured aggregation method.
    pub aggregation_method: AggregationMethod,
    /// Named TDAW ablation, or `None` for a baseline.
    pub aggregation_variant: Option<AggregationVariant>,
    /// Implementation backend that produced the aggregate.
    pub aggregation_backend: AggregationBackend,
    /// Server observability declared by the aggregation path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observability: Option<AggregationObservability>,
    /// Detector metrics derived using simulator ground truth only for evaluation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detector: Option<DetectorMetrics>,
    /// Distance from the aggregate to the honest-only oracle mean.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oracle_honest_mean_distance: Option<f64>,
    /// Named timing phases in milliseconds.
    pub timing_ms: TimingBreakdown,
    /// Paired model-payload communication estimate.
    pub approximate_communication_bytes: u64,
    /// SecAgg+ protocol metadata, present only for aggregate-only rounds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secure_aggregation: Option<SecureAggregationMetrics>,
}

/// Approved, scalar anomaly components for one client decision.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ComponentScores {
    /// Robust update-norm anomaly component.
    pub norm: f64,
    /// Direction-similarity anomaly component.
    pub direction: f64,
    /// Sign-agreement anomaly component.
    pub sign: f64,
    /// Temporal-drift anomaly component.
    pub temporal: f64,
    /// Server-validation anomaly component.
    pub validation: f64,
}

/// Approved, scalar model-update fingerprint fields.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Fingerprint {
    /// Euclidean norm of the update.
    pub l2_norm: Option<f64>,
    /// Natural log of the stabilized update norm.
    pub log_l2_norm: Option<f64>,
    /// Mean absolute update value.
    pub mean_abs: Option<f64>,
    /// Maximum absolute update value.
    pub max_abs: Option<f64>,
    /// Cosine similarity to the trusted direction, when available.
    pub cosine_to_reference: Option<f64>,
    /// Sign agreement with the trusted direction, when available.
    pub sign_agreement: Option<f64>,
    /// Distance from the client's previous fingerprint, when available.
    pub temporal_distance: Option<f64>,
    /// Candidate validation-loss change, when available.
    pub validation_loss_delta: Option<f64>,
    /// Fraction of finite submitted update coordinates.
    pub finite_ratio: Option<f64>,
}

/// Public per-client decision response projected from a JSONL event.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ClientDecision {
    /// Manifest-derived logical client ID.
    pub client_id: String,
    /// Number of local examples represented by the update.
    pub sample_count: u64,
    /// Whether this client's configured attack was active in this round.
    pub is_malicious_ground_truth: bool,
    /// Whether this client belongs to the run's persistent attacker set.
    pub is_configured_malicious_client: bool,
    /// Active simulator attack label, or `none` when currently honest.
    pub attack_type_ground_truth: String,
    /// Whether the submitted model update was accepted.
    pub accepted: bool,
    /// Explainable hard-gate or soft-rejection reason codes.
    pub reason_codes: Vec<String>,
    /// Named bounded anomaly component scores.
    pub component_scores: ComponentScores,
    /// Current-round anomaly score.
    pub anomaly_score: f64,
    /// Change from the client's previous observed anomaly score.
    pub anomaly_innovation: f64,
    /// Updated temporal trust value.
    pub trust: f64,
    /// Contribution weight or diagnostic placeholder.
    pub weight: f64,
    /// Whether `weight` is a meaningful contribution weight.
    pub weight_is_defined: bool,
    /// Optional client-reported operational timing telemetry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_timing: Option<NodeTiming>,
    /// Bounded update fingerprint values, when fingerprinting is available.
    pub fingerprint: Option<Fingerprint>,
}

/// Metadata for a safe, publicly listable run artifact.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ArtifactMetadata {
    /// Approved artifact basename, never a filesystem path.
    pub name: String,
    /// Static media type for the approved artifact.
    pub media_type: String,
    /// Current regular-file size in bytes.
    pub size_bytes: u64,
}

/// Bounded display samples and their manifest-backed client distributions.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SampleCatalog {
    /// Display-sample artifact schema version.
    pub schema_version: String,
    /// Manifest-backed partition summaries for clients in the run.
    pub clients: Vec<ClientSampleSummary>,
    /// Explicitly curated, bounded browser-display samples.
    pub samples: Vec<DigitSample>,
}

/// Manifest-backed sample count and label distribution for one client.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ClientSampleSummary {
    /// Manifest-derived logical client ID.
    pub client_id: String,
    /// Size of the client's training partition.
    pub sample_count: u64,
    /// Counts for MNIST labels `0` through `9`.
    pub label_histogram: [u64; 10],
}

/// One explicitly curated MNIST image approved for browser display.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DigitSample {
    /// Stable identifier unique within the sample artifact.
    pub id: String,
    /// Manifest-derived logical client that owns the sample.
    pub client_id: String,
    /// Displayed MNIST label in the range `0..=9`.
    pub label: u8,
    /// Pixel-array width, at most 28.
    pub width: u16,
    /// Pixel-array height, at most 28.
    pub height: u16,
    /// Row-major pixel intensities in the inclusive range `[0, 1]`.
    pub pixels: Vec<f32>,
    /// Optional configured transformation applied for display.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transformation: Option<String>,
}
