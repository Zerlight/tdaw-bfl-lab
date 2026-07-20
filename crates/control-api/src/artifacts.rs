//! Read-only queries over bounded experiment artifacts.
//!
//! PostgreSQL owns lifecycle metadata. This module deliberately reads metrics,
//! client decisions, and display-only samples from a run's artifact directory
//! without copying those records into the control database.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use chrono::{DateTime, Utc};
use jsonschema::Validator;
use serde::Deserialize;
use serde_json::Value;

use crate::store::MAX_FAILURE_DIAGNOSTIC_CHARS;

mod types;

pub use self::types::{
    AggregationBackend, AggregationMethod, AggregationObservability, AggregationVariant,
    ArtifactMetadata, ClientDecision, ClientSampleSummary, ComponentScores, DetectorMetrics,
    DigitSample, Fingerprint, NodeTiming, NodeTimingPhases, NodeTimingSource, RoundMetric,
    SampleCatalog, SecaggplusCommunication, SecureAggregationMetrics, TimingBreakdown,
};

const EVENTS_ARTIFACT: &str = "events.jsonl";
const PARTITION_MANIFEST_ARTIFACT: &str = "partition-manifest.json";
const SAMPLES_ARTIFACT: &str = "samples.json";
const EVENT_SCHEMA_VERSION: &str = "2.0.0";
const SAMPLE_SCHEMA_VERSION: &str = "1.0.0";
const MAX_JSON_ARTIFACT_BYTES: u64 = 2 * 1024 * 1024;
const MAX_EVENT_LINE_BYTES: usize = 1024 * 1024;
const MAX_FAILURE_LOG_TAIL_BYTES: u64 = 16 * 1024;
const MAX_SAMPLES_PER_CLIENT: usize = 3;
const MAX_SAMPLE_DIMENSION: u16 = 28;
const MAX_LIVE_CLIENTS: usize = 500;
const EVENT_TAIL_SCAN_CHUNK_BYTES: usize = 8 * 1024;
const NODE_TIMING_ARITHMETIC_RELATIVE_TOLERANCE: f64 = 1e-9;
const EVENT_SCHEMA: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../schemas/event.schema.json"
));

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EventTail {
    /// Every event record must be complete and valid.
    Complete,
    /// An unterminated final record may still be in progress.
    MayBeIncomplete,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RunArtifactRevisionEntry {
    pub(crate) name: &'static str,
    pub(crate) size_bytes: u64,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct RunArtifactRevision {
    pub(crate) entries: Vec<RunArtifactRevisionEntry>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LiveClientObservation {
    pub(crate) decision: ClientDecision,
    pub(crate) observed_at_utc: DateTime<Utc>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LiveRoundObservation {
    pub(crate) round: u32,
    pub(crate) started_at_utc: DateTime<Utc>,
    pub(crate) updated_at_utc: DateTime<Utc>,
    pub(crate) selected_client_ids: Option<Vec<String>>,
    pub(crate) selected_client_count: usize,
    pub(crate) client_observations: BTreeMap<String, LiveClientObservation>,
    pub(crate) aggregated_at_utc: Option<DateTime<Utc>>,
    pub(crate) test_evaluated_at_utc: Option<DateTime<Utc>>,
}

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
    event_tail: EventTail,
}

impl RunArtifacts {
    /// Opens a run directory after proving that it is a real directory below `data_root`.
    pub fn open(data_root: &Path, run_dir: &Path) -> Result<Self, ArtifactError> {
        Self::open_with_event_tail(data_root, run_dir, EventTail::Complete)
    }

    /// Opens an active run while withholding an unterminated final event record.
    pub(crate) fn open_live(data_root: &Path, run_dir: &Path) -> Result<Self, ArtifactError> {
        Self::open_with_event_tail(data_root, run_dir, EventTail::MayBeIncomplete)
    }

    fn open_with_event_tail(
        data_root: &Path,
        run_dir: &Path,
        event_tail: EventTail,
    ) -> Result<Self, ArtifactError> {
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
            event_tail,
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
                    validate_round_aggregated(line, &aggregate)?;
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
                    observability: aggregate.observability,
                    detector: aggregate.detector,
                    oracle_honest_mean_distance: aggregate.oracle_honest_mean_distance,
                    timing_ms: aggregate.timing_ms,
                    approximate_communication_bytes: aggregate.approximate_communication_bytes,
                    secure_aggregation: aggregate.secure_aggregation,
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

    /// Projects the latest started round from committed event records.
    pub(crate) fn live_round(
        &self,
        include_client_evidence: bool,
    ) -> Result<Option<LiveRoundObservation>, ArtifactError> {
        let mut rounds = BTreeMap::<u32, LiveRoundParts>::new();
        self.for_each_event(|line, event| {
            let timestamp = event.timestamp_utc;
            match event.event_type.as_str() {
                "round_started" => {
                    let round = required_round(line, &event, "round_started")?;
                    let payload: RoundStartedPayload =
                        decode_payload(line, event.payload, "round_started")?;
                    let (selected_client_ids, selected_client_count) =
                        match (payload.selected_client_ids, payload.selected_client_count) {
                            (Some(client_ids), None) => {
                                if client_ids
                                    .iter()
                                    .any(|client_id| !is_logical_client_id(client_id))
                                {
                                    return Err(invalid_event(
                                        line,
                                        "projecting live round state",
                                        "selected client IDs must use client- followed by at least two digits",
                                    ));
                                }
                                let count = client_ids.len();
                                (Some(client_ids), count)
                            }
                            (None, Some(count)) => (None, count),
                            _ => {
                                return Err(invalid_event(
                                    line,
                                    "projecting live round state",
                                    "round_started must declare exactly one selected-client shape",
                                ));
                            }
                        };
                    if !(2..=MAX_LIVE_CLIENTS).contains(&selected_client_count) {
                        return Err(invalid_event(
                            line,
                            "projecting live round state",
                            format!(
                                "selected client count must be between 2 and {MAX_LIVE_CLIENTS}"
                            ),
                        ));
                    }
                    let parts = rounds.entry(round).or_default();
                    if parts
                        .started
                        .replace(LiveRoundStart {
                            timestamp,
                            selected_client_ids,
                            selected_client_count,
                        })
                        .is_some()
                    {
                        return Err(invalid_event(
                            line,
                            "projecting live round state",
                            format!("duplicate round_started event for round {round}"),
                        ));
                    }
                }
                "client_decision" => {
                    if !include_client_evidence {
                        return Ok(());
                    }
                    let round = required_round(line, &event, "client_decision")?;
                    let decision: ClientDecision =
                        decode_payload(line, event.payload, "client_decision")?;
                    validate_client_decision(line, &decision)?;
                    let client_id = decision.client_id.clone();
                    if rounds
                        .entry(round)
                        .or_default()
                        .client_observations
                        .insert(
                            client_id.clone(),
                            LiveClientObservation {
                                decision,
                                observed_at_utc: timestamp,
                            },
                        )
                        .is_some()
                    {
                        return Err(invalid_event(
                            line,
                            "projecting live round state",
                            format!("duplicate decision for {client_id:?} in round {round}"),
                        ));
                    }
                }
                "round_aggregated" => {
                    let round = required_round(line, &event, "round_aggregated")?;
                    let aggregate: RoundAggregatedPayload =
                        decode_payload(line, event.payload, "round_aggregated")?;
                    validate_round_aggregated(line, &aggregate)?;
                    if rounds
                        .entry(round)
                        .or_default()
                        .aggregated_at_utc
                        .replace(timestamp)
                        .is_some()
                    {
                        return Err(invalid_event(
                            line,
                            "projecting live round state",
                            format!("duplicate round_aggregated event for round {round}"),
                        ));
                    }
                }
                "evaluation" => {
                    let round = required_round(line, &event, "evaluation")?;
                    let evaluation: EvaluationPayload =
                        decode_payload(line, event.payload, "evaluation")?;
                    if evaluation.split == EvaluationSplit::Test
                        && rounds
                            .entry(round)
                            .or_default()
                            .test_evaluated_at_utc
                            .replace(timestamp)
                            .is_some()
                    {
                        return Err(invalid_event(
                            line,
                            "projecting live round state",
                            format!("duplicate test evaluation event for round {round}"),
                        ));
                    }
                }
                _ => {}
            }
            Ok(())
        })?;

        let Some((round, parts)) = rounds
            .into_iter()
            .rev()
            .find(|(_, parts)| parts.started.is_some())
        else {
            return Ok(None);
        };
        let started = parts
            .started
            .expect("the latest round was selected only when round_started exists");
        let mut updated_at_utc = started.timestamp;
        for observation in parts.client_observations.values() {
            updated_at_utc = updated_at_utc.max(observation.observed_at_utc);
        }
        if let Some(timestamp) = parts.aggregated_at_utc {
            updated_at_utc = updated_at_utc.max(timestamp);
        }
        if let Some(timestamp) = parts.test_evaluated_at_utc {
            updated_at_utc = updated_at_utc.max(timestamp);
        }

        Ok(Some(LiveRoundObservation {
            round,
            started_at_utc: started.timestamp,
            updated_at_utc,
            selected_client_ids: started.selected_client_ids,
            selected_client_count: started.selected_client_count,
            client_observations: parts.client_observations,
            aggregated_at_utc: parts.aggregated_at_utc,
            test_evaluated_at_utc: parts.test_evaluated_at_utc,
        }))
    }

    /// Returns a bounded metadata-only revision for update-stream invalidation.
    pub(crate) fn revision(&self) -> Result<RunArtifactRevision, ArtifactError> {
        let mut entries = Vec::new();
        for &(name, _) in PUBLIC_ARTIFACTS {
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
            let size_bytes = if name == EVENTS_ARTIFACT {
                self.committed_event_bytes(metadata.len())?
            } else {
                metadata.len()
            };
            entries.push(RunArtifactRevisionEntry { name, size_bytes });
        }
        Ok(RunArtifactRevision { entries })
    }

    fn committed_event_bytes(&self, file_length: u64) -> Result<u64, ArtifactError> {
        if self.event_tail == EventTail::Complete || file_length == 0 {
            return Ok(file_length);
        }
        let max_scan_length = file_length.min(MAX_EVENT_LINE_BYTES as u64 + 1);
        let mut file = self.open_file(EVENTS_ARTIFACT)?;
        let mut buffer = [0_u8; EVENT_TAIL_SCAN_CHUNK_BYTES];
        let mut scanned = 0_u64;
        while scanned < max_scan_length {
            let chunk_length =
                (max_scan_length - scanned).min(EVENT_TAIL_SCAN_CHUNK_BYTES as u64) as usize;
            let chunk_start = file_length - scanned - chunk_length as u64;
            file.seek(SeekFrom::Start(chunk_start))
                .map_err(|source| ArtifactError::Io {
                    artifact: EVENTS_ARTIFACT,
                    line: None,
                    source,
                })?;
            file.read_exact(&mut buffer[..chunk_length])
                .map_err(|source| ArtifactError::Io {
                    artifact: EVENTS_ARTIFACT,
                    line: None,
                    source,
                })?;
            if let Some(position) = buffer[..chunk_length]
                .iter()
                .rposition(|byte| *byte == b'\n')
            {
                return Ok(chunk_start + position as u64 + 1);
            }
            scanned += chunk_length as u64;
        }
        if file_length > MAX_EVENT_LINE_BYTES as u64 {
            return Err(ArtifactError::InvalidData {
                artifact: EVENTS_ARTIFACT,
                line: None,
                context: "reading committed event tail",
                message: format!("event exceeds the {MAX_EVENT_LINE_BYTES}-byte line limit"),
            });
        }
        Ok(0)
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

    /// Extracts a bounded failure excerpt from approved per-run artifacts.
    pub(crate) fn failure_diagnostic(&self) -> Result<Option<String>, ArtifactError> {
        let summary_error = match self.read_bounded_json::<Value>("summary.json") {
            Ok(summary) => {
                let fields = ["error_type", "error_message", "traceback"]
                    .into_iter()
                    .filter_map(|field| summary.get(field).and_then(Value::as_str))
                    .collect::<Vec<_>>();
                if let Some(diagnostic) = bounded_diagnostic(&fields.join("\n")) {
                    return Ok(Some(diagnostic));
                }
                None
            }
            Err(error) if error.kind() == ArtifactErrorKind::NotFound => None,
            Err(error) => Some(error),
        };

        match self.read_log_tail(STDERR_ARTIFACT) {
            Ok(text) => Ok(bounded_tail_diagnostic(&text)),
            Err(error) if error.kind() == ArtifactErrorKind::NotFound => match summary_error {
                Some(error) => Err(error),
                None => Ok(None),
            },
            Err(error) => Err(error),
        }
    }

    fn read_log_tail(&self, artifact: &'static str) -> Result<String, ArtifactError> {
        let mut file = self.open_file(artifact)?;
        let length = file
            .metadata()
            .map_err(|source| ArtifactError::Io {
                artifact,
                line: None,
                source,
            })?
            .len();
        let start = length.saturating_sub(MAX_FAILURE_LOG_TAIL_BYTES);
        file.seek(SeekFrom::Start(start))
            .map_err(|source| ArtifactError::Io {
                artifact,
                line: None,
                source,
            })?;
        let mut bytes = Vec::with_capacity((length - start) as usize);
        file.take(MAX_FAILURE_LOG_TAIL_BYTES)
            .read_to_end(&mut bytes)
            .map_err(|source| ArtifactError::Io {
                artifact,
                line: None,
                source,
            })?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn for_each_event(
        &self,
        mut visit: impl FnMut(usize, EventEnvelope) -> Result<(), ArtifactError>,
    ) -> Result<(), ArtifactError> {
        let file = self.open_file(EVENTS_ARTIFACT)?;
        let validator = event_validator()?;
        let mut reader = BufReader::new(file);
        let mut buffer = Vec::new();
        let mut line_number = 0_usize;
        loop {
            buffer.clear();
            line_number += 1;
            let bytes_read = Read::by_ref(&mut reader)
                .take((MAX_EVENT_LINE_BYTES + 1) as u64)
                .read_until(b'\n', &mut buffer)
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
            if self.event_tail == EventTail::MayBeIncomplete && !buffer.ends_with(b"\n") {
                break;
            }
            while matches!(buffer.last(), Some(b'\r' | b'\n')) {
                buffer.pop();
            }
            let line = std::str::from_utf8(&buffer).map_err(|error| {
                invalid_event(
                    line_number,
                    "decoding event envelope",
                    format!("event is not valid UTF-8: {error}"),
                )
            })?;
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

const STDERR_ARTIFACT: &str = "stderr.log";

pub(crate) fn bounded_diagnostic(value: &str) -> Option<String> {
    let sanitized = sanitize_diagnostic(value);
    let sanitized = sanitized.trim();
    if sanitized.is_empty() {
        return None;
    }
    let mut diagnostic = sanitized
        .chars()
        .take(MAX_FAILURE_DIAGNOSTIC_CHARS)
        .collect::<String>();
    if sanitized.chars().count() > MAX_FAILURE_DIAGNOSTIC_CHARS {
        diagnostic.pop();
        diagnostic.push('…');
    }
    Some(diagnostic)
}

fn bounded_tail_diagnostic(value: &str) -> Option<String> {
    let sanitized = sanitize_diagnostic(value);
    let sanitized = sanitized.trim();
    if sanitized.is_empty() {
        return None;
    }
    let character_count = sanitized.chars().count();
    if character_count <= MAX_FAILURE_DIAGNOSTIC_CHARS {
        return Some(sanitized.to_owned());
    }
    let mut diagnostic = String::from('…');
    diagnostic.extend(
        sanitized
            .chars()
            .skip(character_count - (MAX_FAILURE_DIAGNOSTIC_CHARS - 1)),
    );
    Some(diagnostic)
}

fn sanitize_diagnostic(value: &str) -> String {
    value
        .chars()
        .filter(|character| !character.is_control() || matches!(character, '\n' | '\r' | '\t'))
        .collect()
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

#[derive(Debug, Deserialize)]
struct EventEnvelope {
    schema_version: String,
    timestamp_utc: DateTime<Utc>,
    event_type: String,
    round: Option<u32>,
    payload: Value,
}

#[derive(Debug, Deserialize)]
struct RoundStartedPayload {
    #[serde(default)]
    selected_client_ids: Option<Vec<String>>,
    #[serde(default)]
    selected_client_count: Option<usize>,
}

struct LiveRoundStart {
    timestamp: DateTime<Utc>,
    selected_client_ids: Option<Vec<String>>,
    selected_client_count: usize,
}

#[derive(Default)]
struct LiveRoundParts {
    started: Option<LiveRoundStart>,
    client_observations: BTreeMap<String, LiveClientObservation>,
    aggregated_at_utc: Option<DateTime<Utc>>,
    test_evaluated_at_utc: Option<DateTime<Utc>>,
}

#[derive(Debug, Deserialize)]
struct RoundAggregatedPayload {
    aggregation_method: AggregationMethod,
    aggregation_variant: Option<AggregationVariant>,
    aggregation_backend: AggregationBackend,
    #[serde(default)]
    observability: Option<AggregationObservability>,
    #[serde(default)]
    detector: Option<DetectorMetrics>,
    oracle_honest_mean_distance: Option<f64>,
    timing_ms: TimingBreakdown,
    approximate_communication_bytes: u64,
    #[serde(default)]
    secure_aggregation: Option<SecureAggregationMetrics>,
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

fn invalid_secagg_metric(line: usize, message: impl Into<String>) -> ArtifactError {
    invalid_event(line, "validating SecAgg+ metric arithmetic", message)
}

fn validate_round_aggregated(
    line: usize,
    aggregate: &RoundAggregatedPayload,
) -> Result<(), ArtifactError> {
    let Some(secure) = &aggregate.secure_aggregation else {
        return Ok(());
    };
    let communication = &secure.communication;

    let expected_dropout = secure
        .sampled_client_count
        .checked_sub(secure.contributing_client_count)
        .ok_or_else(|| {
            invalid_secagg_metric(
                line,
                "contributing_client_count must not exceed sampled_client_count",
            )
        })?;
    if secure.dropout_count != expected_dropout {
        return Err(invalid_secagg_metric(
            line,
            format!(
                "dropout_count must equal sampled_client_count - contributing_client_count; \
             expected {expected_dropout}, found {}",
                secure.dropout_count
            ),
        ));
    }

    let expected_total = communication
        .protocol_payload_bytes_sent
        .checked_add(communication.protocol_payload_bytes_received)
        .ok_or_else(|| {
            invalid_secagg_metric(
                line,
                "sent and received protocol payload bytes overflow u64",
            )
        })?;
    if communication.protocol_payload_bytes_total != expected_total {
        return Err(invalid_secagg_metric(
            line,
            format!(
                "protocol_payload_bytes_total must equal sent + received; expected \
                 {expected_total}, found {}",
                communication.protocol_payload_bytes_total
            ),
        ));
    }

    if communication.baseline_model_payload_bytes != aggregate.approximate_communication_bytes {
        return Err(invalid_secagg_metric(
            line,
            format!(
                "baseline_model_payload_bytes must equal approximate_communication_bytes; \
                 expected {}, found {}",
                aggregate.approximate_communication_bytes,
                communication.baseline_model_payload_bytes
            ),
        ));
    }
    if communication.baseline_model_payload_bytes == 0 {
        return Err(invalid_secagg_metric(
            line,
            "baseline_model_payload_bytes must be positive",
        ));
    }

    let expected_overhead = i128::from(communication.protocol_payload_bytes_total)
        - i128::from(communication.baseline_model_payload_bytes);
    if i128::from(communication.payload_overhead_bytes) != expected_overhead {
        return Err(invalid_secagg_metric(
            line,
            format!(
                "payload_overhead_bytes must equal protocol total - baseline; expected \
                 {expected_overhead}, found {}",
                communication.payload_overhead_bytes
            ),
        ));
    }

    let expected_ratio = communication.payload_overhead_bytes as f64
        / communication.baseline_model_payload_bytes as f64;
    let ratio_tolerance = 1e-12_f64.max(expected_ratio.abs() * 1e-12);
    if !communication.payload_overhead_ratio.is_finite()
        || (communication.payload_overhead_ratio - expected_ratio).abs() > ratio_tolerance
    {
        return Err(invalid_secagg_metric(
            line,
            format!(
                "payload_overhead_ratio must equal payload overhead / baseline; expected \
                 {expected_ratio}, found {}",
                communication.payload_overhead_ratio
            ),
        ));
    }

    Ok(())
}

fn validate_client_decision(line: usize, decision: &ClientDecision) -> Result<(), ArtifactError> {
    if let Some(node_timing) = &decision.node_timing {
        let phases = &node_timing.phases_ms;
        let leaf_sum =
            phases.startup + phases.training + phases.attack_injection + phases.serialization;
        if !leaf_sum.is_finite() {
            return Err(invalid_event(
                line,
                "validating client node timing arithmetic",
                "node_timing.phases_ms leaf sum must be finite",
            ));
        }
        let tolerance = leaf_sum.abs().max(phases.total.abs()).max(1.0)
            * NODE_TIMING_ARITHMETIC_RELATIVE_TOLERANCE;
        if phases.total + tolerance < leaf_sum {
            return Err(invalid_event(
                line,
                "validating client node timing arithmetic",
                format!(
                    "node_timing.phases_ms.total must contain the four leaf phases; \
                     leaf sum is {leaf_sum}, total is {}",
                    phases.total
                ),
            ));
        }
    }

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

fn is_logical_client_id(value: &str) -> bool {
    let Some(digits) = value.strip_prefix("client-") else {
        return false;
    };
    digits.len() >= 2 && digits.bytes().all(|byte| byte.is_ascii_digit())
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
