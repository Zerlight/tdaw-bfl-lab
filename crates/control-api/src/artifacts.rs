//! Read-only queries over bounded experiment artifacts.
//!
//! PostgreSQL owns lifecycle metadata. This module deliberately reads metrics,
//! client decisions, and display-only samples from a run's artifact directory
//! without copying those records into the control database.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use jsonschema::Validator;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const EVENTS_ARTIFACT: &str = "events.jsonl";
const PARTITION_MANIFEST_ARTIFACT: &str = "partition-manifest.json";
const SAMPLES_ARTIFACT: &str = "samples.json";
const EVENT_SCHEMA_VERSION: &str = "2.0.0";
const SAMPLE_SCHEMA_VERSION: &str = "1.0.0";
const MAX_JSON_ARTIFACT_BYTES: u64 = 2 * 1024 * 1024;
const MAX_EVENT_LINE_BYTES: usize = 1024 * 1024;
const MAX_SAMPLES_PER_CLIENT: usize = 3;
const MAX_SAMPLE_DIMENSION: u16 = 28;
const EVENT_SCHEMA: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../schemas/event.schema.json"
));

const PUBLIC_ARTIFACTS: &[(&str, &str)] = &[
    ("environment.json", "application/json"),
    (EVENTS_ARTIFACT, "application/x-ndjson"),
    ("flower-node-manifest.json", "application/json"),
    ("input-config.json", "application/json"),
    ("malicious-clients.json", "application/json"),
    (PARTITION_MANIFEST_ARTIFACT, "application/json"),
    ("resolved-config.json", "application/json"),
    (SAMPLES_ARTIFACT, "application/json"),
    ("stderr.log", "text/plain; charset=utf-8"),
    ("stdout.log", "text/plain; charset=utf-8"),
    ("summary.json", "application/json"),
];

/// A read-only, path-confined view of one experiment run directory.
#[derive(Clone, Debug)]
pub struct RunArtifacts {
    run_dir: PathBuf,
}

impl RunArtifacts {
    /// Opens a run directory after proving that it is a real directory below `data_root`.
    pub fn open(data_root: &Path, run_dir: &Path) -> Result<Self, ArtifactError> {
        let root = canonicalize_directory(data_root, "data root")?;
        let run_metadata = fs::symlink_metadata(run_dir)
            .map_err(|source| map_open_error("run directory", source))?;
        if run_metadata.file_type().is_symlink() {
            return Err(ArtifactError::UnsafePath {
                context: "run directory must not be a symbolic link",
            });
        }
        let resolved_run = canonicalize_directory(run_dir, "run directory")?;
        if resolved_run == root || !resolved_run.starts_with(&root) {
            return Err(ArtifactError::UnsafePath {
                context: "run directory is outside the configured data root",
            });
        }
        Ok(Self {
            run_dir: resolved_run,
        })
    }

    /// Returns complete per-round metrics with `round > after_round`.
    ///
    /// Each result joins a `round_aggregated` event with the same round's test
    /// evaluation. A currently-appending final round is withheld until both
    /// events exist.
    pub fn metrics(&self, after_round: u32) -> Result<Vec<RoundMetric>, ArtifactError> {
        let mut rounds = BTreeMap::<u32, MetricParts>::new();
        self.for_each_event(|line, event| {
            match event.event_type.as_str() {
                "round_aggregated" => {
                    let round = required_round(line, &event, "round_aggregated")?;
                    let aggregate: RoundAggregatedPayload =
                        decode_payload(line, event.payload, "round_aggregated")?;
                    let parts = rounds.entry(round).or_default();
                    if parts.aggregate.replace(aggregate).is_some() {
                        return Err(invalid_event(
                            line,
                            "joining round metrics",
                            format!("duplicate round_aggregated event for round {round}"),
                        ));
                    }
                }
                "evaluation" => {
                    let round = required_round(line, &event, "evaluation")?;
                    let evaluation: EvaluationPayload =
                        decode_payload(line, event.payload, "evaluation")?;
                    if evaluation.split == EvaluationSplit::Test {
                        let parts = rounds.entry(round).or_default();
                        if parts.test.replace(evaluation).is_some() {
                            return Err(invalid_event(
                                line,
                                "joining round metrics",
                                format!("duplicate test evaluation event for round {round}"),
                            ));
                        }
                    }
                }
                _ => {}
            }
            Ok(())
        })?;

        rounds
            .into_iter()
            .filter(|(round, _)| *round > after_round)
            .filter_map(|(round, parts)| match (parts.aggregate, parts.test) {
                (Some(aggregate), Some(test)) => Some(Ok(RoundMetric {
                    round,
                    test_accuracy: test.accuracy,
                    test_loss: test.loss,
                    aggregation_method: aggregate.aggregation_method,
                    aggregation_variant: aggregate.aggregation_variant,
                    aggregation_backend: aggregate.aggregation_backend,
                    detector: aggregate.detector,
                    oracle_honest_mean_distance: aggregate.oracle_honest_mean_distance,
                    timing_ms: aggregate.timing_ms,
                    approximate_communication_bytes: aggregate.approximate_communication_bytes,
                })),
                _ => None,
            })
            .collect()
    }

    /// Returns the approved derived client decisions for one round.
    ///
    /// Unknown event payload fields, including any accidentally emitted model
    /// tensors, are not represented by [`ClientDecision`] and cannot reach the
    /// response.
    pub fn clients(&self, requested_round: u32) -> Result<Vec<ClientDecision>, ArtifactError> {
        if requested_round == 0 {
            return Err(ArtifactError::InvalidData {
                artifact: EVENTS_ARTIFACT,
                line: None,
                context: "validating client query",
                message: "round must be at least 1".to_owned(),
            });
        }

        let mut decisions = BTreeMap::<String, ClientDecision>::new();
        self.for_each_event(|line, event| {
            if event.event_type != "client_decision" {
                return Ok(());
            }
            let round = required_round(line, &event, "client_decision")?;
            if round != requested_round {
                return Ok(());
            }
            let decision: ClientDecision = decode_payload(line, event.payload, "client_decision")?;
            validate_client_decision(line, &decision)?;
            let client_id = decision.client_id.clone();
            if decisions.insert(client_id.clone(), decision).is_some() {
                return Err(invalid_event(
                    line,
                    "collecting client decisions",
                    format!("duplicate decision for {client_id:?} in round {requested_round}"),
                ));
            }
            Ok(())
        })?;
        Ok(decisions.into_values().collect())
    }

    /// Reads the curated display samples and joins them with partition summaries.
    ///
    /// The runner does not currently emit `samples.json`; callers therefore get
    /// an explicit [`ArtifactError::NotFound`] until a bounded sample artifact is
    /// produced. This method never reads the MNIST cache or reconstructs client
    /// partitions from dataset indices.
    pub fn samples(&self) -> Result<SampleCatalog, ArtifactError> {
        let stored: StoredSamples = self.read_bounded_json(SAMPLES_ARTIFACT)?;
        if stored.schema_version != SAMPLE_SCHEMA_VERSION {
            return Err(ArtifactError::InvalidData {
                artifact: SAMPLES_ARTIFACT,
                line: None,
                context: "validating sample artifact version",
                message: format!(
                    "unsupported schema version {:?}; expected {SAMPLE_SCHEMA_VERSION:?}",
                    stored.schema_version
                ),
            });
        }
        let manifest: PartitionManifest = self.read_bounded_json(PARTITION_MANIFEST_ARTIFACT)?;
        validate_samples(&stored.samples, &manifest.clients)?;
        let clients = manifest
            .clients
            .into_iter()
            .map(|(client_id, client)| ClientSampleSummary {
                client_id,
                sample_count: client.sample_count,
                label_histogram: client.label_histogram,
            })
            .collect();
        Ok(SampleCatalog {
            schema_version: stored.schema_version,
            clients,
            samples: stored.samples,
        })
    }

    /// Lists metadata for explicitly approved regular-file artifacts.
    ///
    /// The listing never returns filesystem paths or file contents. Unknown
    /// files are omitted, and an approved filename implemented as a symlink is
    /// rejected rather than followed.
    pub fn artifacts(&self) -> Result<Vec<ArtifactMetadata>, ArtifactError> {
        let mut artifacts = Vec::new();
        for &(name, media_type) in PUBLIC_ARTIFACTS {
            let path = self.run_dir.join(name);
            let metadata = match fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(source) => {
                    return Err(ArtifactError::Io {
                        artifact: name,
                        line: None,
                        source,
                    });
                }
            };
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                return Err(ArtifactError::UnsafePath {
                    context: "approved artifacts must be regular files inside the run directory",
                });
            }
            artifacts.push(ArtifactMetadata {
                name: name.to_owned(),
                media_type: media_type.to_owned(),
                size_bytes: metadata.len(),
            });
        }
        Ok(artifacts)
    }

    fn for_each_event(
        &self,
        mut visit: impl FnMut(usize, EventEnvelope) -> Result<(), ArtifactError>,
    ) -> Result<(), ArtifactError> {
        let file = self.open_file(EVENTS_ARTIFACT)?;
        let validator = event_validator()?;
        let mut reader = BufReader::new(file);
        let mut buffer = String::new();
        let mut line_number = 0_usize;
        loop {
            buffer.clear();
            line_number += 1;
            let bytes_read = Read::by_ref(&mut reader)
                .take((MAX_EVENT_LINE_BYTES + 1) as u64)
                .read_line(&mut buffer)
                .map_err(|source| ArtifactError::Io {
                    artifact: EVENTS_ARTIFACT,
                    line: Some(line_number),
                    source,
                })?;
            if bytes_read == 0 {
                break;
            }
            if bytes_read > MAX_EVENT_LINE_BYTES {
                return Err(invalid_event(
                    line_number,
                    "reading event envelope",
                    format!("event exceeds the {MAX_EVENT_LINE_BYTES}-byte line limit"),
                ));
            }
            let line = buffer.trim_end_matches(['\r', '\n']);
            if line.trim().is_empty() {
                return Err(invalid_event(
                    line_number,
                    "reading event envelope",
                    "blank JSONL lines are not allowed",
                ));
            }
            let value: Value =
                serde_json::from_str(line).map_err(|error| ArtifactError::MalformedJson {
                    artifact: EVENTS_ARTIFACT,
                    line: line_number,
                    column: error.column(),
                    context: "decoding event envelope",
                    message: error.to_string(),
                })?;
            if let Some(error) = validator.iter_errors(&value).next() {
                return Err(invalid_event(
                    line_number,
                    "validating event schema",
                    format!("event violates the schema at {}", error.instance_path()),
                ));
            }
            let event: EventEnvelope = serde_json::from_value(value).map_err(|error| {
                invalid_event(line_number, "decoding event envelope", error.to_string())
            })?;
            if event.schema_version != EVENT_SCHEMA_VERSION {
                return Err(invalid_event(
                    line_number,
                    "validating event schema version",
                    format!(
                        "unsupported schema version {:?}; expected {EVENT_SCHEMA_VERSION:?}",
                        event.schema_version
                    ),
                ));
            }
            visit(line_number, event)?;
        }
        Ok(())
    }

    fn read_bounded_json<T: for<'de> Deserialize<'de>>(
        &self,
        artifact: &'static str,
    ) -> Result<T, ArtifactError> {
        let file = self.open_file(artifact)?;
        let metadata = file.metadata().map_err(|source| ArtifactError::Io {
            artifact,
            line: None,
            source,
        })?;
        if metadata.len() > MAX_JSON_ARTIFACT_BYTES {
            return Err(ArtifactError::InvalidData {
                artifact,
                line: None,
                context: "reading bounded JSON artifact",
                message: format!("file exceeds the {MAX_JSON_ARTIFACT_BYTES}-byte limit"),
            });
        }
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        file.take(MAX_JSON_ARTIFACT_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|source| ArtifactError::Io {
                artifact,
                line: None,
                source,
            })?;
        if bytes.len() as u64 > MAX_JSON_ARTIFACT_BYTES {
            return Err(ArtifactError::InvalidData {
                artifact,
                line: None,
                context: "reading bounded JSON artifact",
                message: format!("file exceeds the {MAX_JSON_ARTIFACT_BYTES}-byte limit"),
            });
        }
        serde_json::from_slice(&bytes).map_err(|error| ArtifactError::MalformedJson {
            artifact,
            line: error.line(),
            column: error.column(),
            context: "decoding bounded JSON artifact",
            message: error.to_string(),
        })
    }

    fn open_file(&self, artifact: &'static str) -> Result<File, ArtifactError> {
        let path = self.run_dir.join(artifact);
        let metadata =
            fs::symlink_metadata(&path).map_err(|source| map_open_error(artifact, source))?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(ArtifactError::UnsafePath {
                context: "queried artifacts must be regular files inside the run directory",
            });
        }
        File::open(path).map_err(|source| map_open_error(artifact, source))
    }
}

/// A stable category for mapping artifact failures to HTTP responses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArtifactErrorKind {
    /// The requested run artifact has not been produced.
    NotFound,
    /// Artifact bytes or typed event data violate the read contract.
    InvalidData,
    /// A path could escape the configured artifact root.
    UnsafePath,
    /// A filesystem operation failed for another reason.
    Io,
}

/// A contextual error produced while opening or querying run artifacts.
#[derive(Debug)]
pub enum ArtifactError {
    /// An expected artifact does not exist.
    NotFound {
        /// Stable artifact filename or boundary label.
        artifact: &'static str,
    },
    /// A path failed confinement or regular-file checks.
    UnsafePath {
        /// Operation during which confinement failed.
        context: &'static str,
    },
    /// A filesystem read failed.
    Io {
        /// Stable artifact filename or boundary label.
        artifact: &'static str,
        /// JSONL line being read, when applicable.
        line: Option<usize>,
        /// Underlying filesystem error.
        source: io::Error,
    },
    /// JSON syntax was malformed.
    MalformedJson {
        /// Stable artifact filename.
        artifact: &'static str,
        /// One-based line containing the malformed JSON.
        line: usize,
        /// One-based column reported by the JSON decoder.
        column: usize,
        /// Operation during which decoding failed.
        context: &'static str,
        /// Decoder detail suitable for an actionable API error.
        message: String,
    },
    /// JSON was valid but did not satisfy the artifact/event contract.
    InvalidData {
        /// Stable artifact filename.
        artifact: &'static str,
        /// JSONL line containing invalid data, when applicable.
        line: Option<usize>,
        /// Operation during which validation failed.
        context: &'static str,
        /// Contract violation detail.
        message: String,
    },
}

impl ArtifactError {
    /// Returns the stable error category suitable for HTTP status mapping.
    pub fn kind(&self) -> ArtifactErrorKind {
        match self {
            Self::NotFound { .. } => ArtifactErrorKind::NotFound,
            Self::MalformedJson { .. } | Self::InvalidData { .. } => ArtifactErrorKind::InvalidData,
            Self::UnsafePath { .. } => ArtifactErrorKind::UnsafePath,
            Self::Io { .. } => ArtifactErrorKind::Io,
        }
    }
}

impl fmt::Display for ArtifactError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound { artifact } => write!(formatter, "{artifact} is not available"),
            Self::UnsafePath { context } => write!(formatter, "unsafe artifact path: {context}"),
            Self::Io {
                artifact,
                line,
                source,
            } => match line {
                Some(line) => write!(formatter, "unable to read {artifact} line {line}: {source}"),
                None => write!(formatter, "unable to read {artifact}: {source}"),
            },
            Self::MalformedJson {
                artifact,
                line,
                column,
                context,
                message,
            } => write!(
                formatter,
                "{artifact} line {line}, column {column}: malformed JSON while {context}: {message}"
            ),
            Self::InvalidData {
                artifact,
                line,
                context,
                message,
            } => match line {
                Some(line) => write!(
                    formatter,
                    "{artifact} line {line}: invalid data while {context}: {message}"
                ),
                None => write!(
                    formatter,
                    "{artifact}: invalid data while {context}: {message}"
                ),
            },
        }
    }
}

impl Error for ArtifactError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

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
    pub model_training: f64,
    /// Simulator attack-injection time.
    pub attack_injection: f64,
    /// Sum of server validation evaluation wall times.
    pub server_validation: f64,
    /// End-to-end selected aggregation path wall time.
    pub aggregation_wall: f64,
    /// Global test-set evaluation time.
    pub test_evaluation: f64,
    /// Round wall time through client-decision emission.
    pub round_wall: f64,
    /// Python contiguous-array conversion time.
    pub python_array_conversion: f64,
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
    /// Detector metrics derived using simulator ground truth only for evaluation.
    pub detector: DetectorMetrics,
    /// Distance from the aggregate to the honest-only oracle mean.
    pub oracle_honest_mean_distance: Option<f64>,
    /// Named timing phases in milliseconds.
    pub timing_ms: TimingBreakdown,
    /// Paired model-payload communication estimate.
    pub approximate_communication_bytes: u64,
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

#[derive(Debug, Deserialize)]
struct EventEnvelope {
    schema_version: String,
    event_type: String,
    round: Option<u32>,
    payload: Value,
}

#[derive(Debug, Deserialize)]
struct RoundAggregatedPayload {
    aggregation_method: AggregationMethod,
    aggregation_variant: Option<AggregationVariant>,
    aggregation_backend: AggregationBackend,
    detector: DetectorMetrics,
    oracle_honest_mean_distance: Option<f64>,
    timing_ms: TimingBreakdown,
    approximate_communication_bytes: u64,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
enum EvaluationSplit {
    Test,
    ValidationBeforeRound,
}

#[derive(Debug, Deserialize)]
struct EvaluationPayload {
    split: EvaluationSplit,
    loss: f64,
    accuracy: f64,
}

#[derive(Default)]
struct MetricParts {
    aggregate: Option<RoundAggregatedPayload>,
    test: Option<EvaluationPayload>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredSamples {
    schema_version: String,
    samples: Vec<DigitSample>,
}

#[derive(Debug, Deserialize)]
struct PartitionManifest {
    clients: BTreeMap<String, PartitionClient>,
}

#[derive(Debug, Deserialize)]
struct PartitionClient {
    sample_count: u64,
    label_histogram: [u64; 10],
}

fn canonicalize_directory(path: &Path, artifact: &'static str) -> Result<PathBuf, ArtifactError> {
    let resolved = fs::canonicalize(path).map_err(|source| map_open_error(artifact, source))?;
    if !resolved.is_dir() {
        return Err(ArtifactError::UnsafePath {
            context: "artifact root and run paths must be directories",
        });
    }
    Ok(resolved)
}

fn event_validator() -> Result<&'static Validator, ArtifactError> {
    static VALIDATOR: OnceLock<Result<Validator, String>> = OnceLock::new();
    match VALIDATOR.get_or_init(|| {
        let schema: Value =
            serde_json::from_str(EVENT_SCHEMA).map_err(|error| error.to_string())?;
        jsonschema::validator_for(&schema).map_err(|error| error.to_string())
    }) {
        Ok(validator) => Ok(validator),
        Err(message) => Err(ArtifactError::InvalidData {
            artifact: EVENTS_ARTIFACT,
            line: None,
            context: "compiling embedded event schema",
            message: message.clone(),
        }),
    }
}

fn map_open_error(artifact: &'static str, source: io::Error) -> ArtifactError {
    if source.kind() == io::ErrorKind::NotFound {
        ArtifactError::NotFound { artifact }
    } else {
        ArtifactError::Io {
            artifact,
            line: None,
            source,
        }
    }
}

fn required_round(
    line: usize,
    event: &EventEnvelope,
    event_type: &'static str,
) -> Result<u32, ArtifactError> {
    match event.round {
        Some(round) if round > 0 => Ok(round),
        _ => Err(invalid_event(
            line,
            "validating event envelope",
            format!("{event_type} requires an integer round of at least 1"),
        )),
    }
}

fn decode_payload<T: for<'de> Deserialize<'de>>(
    line: usize,
    payload: Value,
    event_type: &'static str,
) -> Result<T, ArtifactError> {
    serde_json::from_value(payload).map_err(|error| {
        invalid_event(
            line,
            "decoding typed event payload",
            format!("invalid {event_type} payload: {error}"),
        )
    })
}

fn invalid_event(line: usize, context: &'static str, message: impl Into<String>) -> ArtifactError {
    ArtifactError::InvalidData {
        artifact: EVENTS_ARTIFACT,
        line: Some(line),
        context,
        message: message.into(),
    }
}

fn validate_client_decision(line: usize, decision: &ClientDecision) -> Result<(), ArtifactError> {
    let components = [
        ("norm", decision.component_scores.norm),
        ("direction", decision.component_scores.direction),
        ("sign", decision.component_scores.sign),
        ("temporal", decision.component_scores.temporal),
        ("validation", decision.component_scores.validation),
    ];
    if let Some((name, value)) = components
        .into_iter()
        .find(|(_, value)| !(0.0..=1.0).contains(value))
    {
        return Err(invalid_event(
            line,
            "validating client decision projection",
            format!("component_scores.{name} must be in [0, 1], found {value}"),
        ));
    }

    let Some(fingerprint) = &decision.fingerprint else {
        return Ok(());
    };
    let nonnegative = [
        ("l2_norm", fingerprint.l2_norm),
        ("mean_abs", fingerprint.mean_abs),
        ("max_abs", fingerprint.max_abs),
        ("temporal_distance", fingerprint.temporal_distance),
    ];
    if let Some((name, value)) = nonnegative.into_iter().find_map(|(name, value)| {
        value
            .filter(|value| *value < 0.0)
            .map(|value| (name, value))
    }) {
        return Err(invalid_event(
            line,
            "validating client decision projection",
            format!("fingerprint.{name} must be non-negative, found {value}"),
        ));
    }
    let bounded = [
        (
            "cosine_to_reference",
            fingerprint.cosine_to_reference,
            -1.0,
            1.0,
        ),
        ("sign_agreement", fingerprint.sign_agreement, 0.0, 1.0),
        ("finite_ratio", fingerprint.finite_ratio, 0.0, 1.0),
    ];
    if let Some((name, value, minimum, maximum)) =
        bounded
            .into_iter()
            .find_map(|(name, value, minimum, maximum)| {
                value
                    .filter(|value| !(minimum..=maximum).contains(value))
                    .map(|value| (name, value, minimum, maximum))
            })
    {
        return Err(invalid_event(
            line,
            "validating client decision projection",
            format!("fingerprint.{name} must be in [{minimum}, {maximum}], found {value}"),
        ));
    }
    Ok(())
}

fn validate_samples(
    samples: &[DigitSample],
    clients: &BTreeMap<String, PartitionClient>,
) -> Result<(), ArtifactError> {
    let mut ids = BTreeSet::new();
    let mut client_counts = BTreeMap::<&str, usize>::new();
    for sample in samples {
        if sample.id.is_empty() {
            return Err(invalid_samples("sample id must not be empty"));
        }
        if !ids.insert(sample.id.as_str()) {
            return Err(invalid_samples(format!(
                "duplicate sample id {:?}",
                sample.id
            )));
        }
        if sample.client_id.is_empty() {
            return Err(invalid_samples(format!(
                "sample {:?} client_id must not be empty",
                sample.id
            )));
        }
        if !clients.contains_key(&sample.client_id) {
            return Err(invalid_samples(format!(
                "sample {:?} references unknown client {:?}",
                sample.id, sample.client_id
            )));
        }
        let client_count = client_counts.entry(&sample.client_id).or_default();
        *client_count += 1;
        if *client_count > MAX_SAMPLES_PER_CLIENT {
            return Err(invalid_samples(format!(
                "client {:?} has more than {MAX_SAMPLES_PER_CLIENT} display samples",
                sample.client_id
            )));
        }
        if sample.label > 9 {
            return Err(invalid_samples(format!(
                "sample {:?} has non-MNIST label {}",
                sample.id, sample.label
            )));
        }
        if sample.width == 0
            || sample.height == 0
            || sample.width > MAX_SAMPLE_DIMENSION
            || sample.height > MAX_SAMPLE_DIMENSION
        {
            return Err(invalid_samples(format!(
                "sample {:?} dimensions must each be between 1 and {MAX_SAMPLE_DIMENSION}",
                sample.id
            )));
        }
        let expected_pixels = usize::from(sample.width) * usize::from(sample.height);
        if sample.pixels.len() != expected_pixels {
            return Err(invalid_samples(format!(
                "sample {:?} has {} pixels but dimensions require {expected_pixels}",
                sample.id,
                sample.pixels.len()
            )));
        }
        if sample
            .pixels
            .iter()
            .any(|pixel| !(0.0..=1.0).contains(pixel))
        {
            return Err(invalid_samples(format!(
                "sample {:?} pixels must be finite values in [0, 1]",
                sample.id
            )));
        }
    }
    Ok(())
}

fn invalid_samples(message: impl Into<String>) -> ArtifactError {
    ArtifactError::InvalidData {
        artifact: SAMPLES_ARTIFACT,
        line: None,
        context: "validating curated display samples",
        message: message.into(),
    }
}

#[cfg(test)]
mod tests;
