import { z } from "zod";

const canonicalUuidPattern =
  /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const createNamePattern =
  /^[A-Za-z0-9._-](?:[A-Za-z0-9 ._-]{0,118}[A-Za-z0-9._-])?$/;
const configRunNamePattern = /^[A-Za-z0-9 ._-]+$/;
const parentPathSegmentPattern = /(^|\/)\.\.(\/|$)/;

export const experimentStatusSchema = z.enum([
  "draft",
  "queued",
  "running",
  "completed",
  "failed",
  "stopped",
]);

export type ExperimentStatus = z.infer<typeof experimentStatusSchema>;

export const executionModeSchema = z.enum([
  "local-research",
  "flower-visible",
  "flower-secaggplus",
]);

export type ExecutionMode = z.infer<typeof executionModeSchema>;

export const aggregationMethodSchema = z.enum([
  "fedavg",
  "coordinate_median",
  "trimmed_mean",
  "tdaw",
]);

export type AggregationMethod = z.infer<typeof aggregationMethodSchema>;

export const tdawVariantSchema = z.enum([
  "full",
  "fingerprint_only",
  "temporal_ema",
]);

export type TdawVariant = z.infer<typeof tdawVariantSchema>;

export const aggregationVariantSchema = tdawVariantSchema;
export type AggregationVariant = TdawVariant;

export const aggregationBackendSchema = z.enum([
  "rust_tdaw",
  "numpy",
  "rust_bridge",
  "numpy_fallback",
  "flower_secaggplus",
]);

export type AggregationBackend = z.infer<typeof aggregationBackendSchema>;

export const attackKindSchema = z.enum([
  "none",
  "sign_flip",
  "scaling",
  "gaussian",
  "label_flip",
]);

export type AttackKind = z.infer<typeof attackKindSchema>;

export const partitionKindSchema = z.enum(["iid", "dirichlet"]);

export type PartitionKind = z.infer<typeof partitionKindSchema>;

export const healthSchema = z
  .object({
    status: z.enum(["ok", "unavailable"]),
    service: z.literal("control-api"),
    persistence: z.literal("postgresql"),
  })
  .strict();

export type Health = z.infer<typeof healthSchema>;

export const deploymentModeReadinessSchema = z
  .object({
    ready: z.boolean(),
    min_clients: z.number().int().min(2),
    max_clients: z.number().int().min(2).nullable(),
    runnable_client_capacity: z.number().int().nonnegative().nullable(),
    message: z.string().min(1),
  })
  .strict();

export type DeploymentModeReadiness = z.infer<
  typeof deploymentModeReadinessSchema
>;

export const deploymentReadinessSchema = z
  .object({
    checked_at_utc: z.iso.datetime({ offset: true }),
    status: z.enum(["ready", "degraded"]),
    modes: z
      .object({
        "local-research": deploymentModeReadinessSchema,
        "flower-visible": deploymentModeReadinessSchema,
        "flower-secaggplus": deploymentModeReadinessSchema,
      })
      .strict(),
    flower: z
      .object({
        isolation_mode: z.enum(["subprocess", "process"]),
        provisioned_node_count: z.number().int().nonnegative().nullable(),
        online_node_count: z.number().int().nonnegative().nullable(),
        runnable_client_capacity: z.number().int().nonnegative().nullable(),
        issues: z
          .array(
            z
              .object({
                code: z.string().regex(/^[a-z][a-z0-9_]*$/),
                message: z.string().min(1),
              })
              .strict(),
          )
          .max(16),
      })
      .strict(),
  })
  .strict();

export type DeploymentReadiness = z.infer<typeof deploymentReadinessSchema>;

export const controlRelativePathSchema = z
  .string()
  .min(1)
  .refine((path) => !path.startsWith("/"), "path must be relative")
  .refine(
    (path) => !parentPathSegmentPattern.test(path),
    "path must not contain a parent-directory segment",
  );

const runConfigSchema = z
  .object({
    name: z.string().min(1).max(120).regex(configRunNamePattern),
    seed: z.number().int().nonnegative(),
    output_dir: controlRelativePathSchema,
  })
  .strict();

const modelConfigSchema = z
  .object({
    kind: z.literal("mlp_mnist"),
    hidden_dim: z.number().int().min(1),
  })
  .strict();

const dataConfigSchema = z
  .object({
    root: controlRelativePathSchema,
    num_clients: z.number().int().min(2).max(500),
    partition: partitionKindSchema,
    dirichlet_alpha: z.number().positive(),
    validation_size: z.number().int().min(1),
    train_subset_size: z.number().int().min(1).nullable().optional(),
    test_subset_size: z.number().int().min(1).nullable().optional(),
    min_client_samples: z.number().int().min(1),
  })
  .strict();

const trainingConfigSchema = z
  .object({
    rounds: z.number().int().min(1),
    client_fraction: z.number().positive().max(1),
    local_epochs: z.number().int().min(1),
    batch_size: z.number().int().min(1),
    learning_rate: z.number().positive(),
  })
  .strict();

const aggregationConfigSchema = z
  .object({
    method: aggregationMethodSchema,
    trim_fraction: z.number().min(0).lt(0.5),
    server_validation: z.boolean(),
    tdaw_variant: tdawVariantSchema.nullable().optional(),
    low_weight_threshold: z.number().min(0).max(1).optional(),
    tdaw: z.record(z.string(), z.unknown()).optional(),
  })
  .strict()
  .superRefine((aggregation, context) => {
    if (aggregation.method === "tdaw") {
      if (aggregation.tdaw_variant == null) {
        context.addIssue({
          code: "custom",
          message: "tdaw_variant is required when method is tdaw",
          path: ["tdaw_variant"],
        });
      }
      return;
    }

    if (aggregation.tdaw_variant != null) {
      context.addIssue({
        code: "custom",
        message: "tdaw_variant must be null or omitted for baseline methods",
        path: ["tdaw_variant"],
      });
    }
  });

const attackConfigSchema = z
  .object({
    kind: attackKindSchema,
    fraction: z.number().min(0).lt(1),
    scale: z.number().positive(),
    gaussian_std: z.number().positive(),
    label_shift: z.number().int(),
    start_round: z.number().int().min(1),
    period: z.number().int().min(1),
    active_rounds: z.number().int().nonnegative(),
  })
  .strict();

const executionConfigSchema = z
  .object({
    mode: executionModeSchema,
    device: z.string().min(1),
    allow_python_fallback: z.boolean(),
    emit_stdout_events: z.boolean(),
  })
  .strict();

export const secAggPlusConfigSchema = z
  .object({
    num_shares: z.number().int().min(3),
    reconstruction_threshold: z.number().int().min(2),
    max_weight: z.number().positive(),
    clipping_range: z.number().positive(),
    quantization_range: z.number().int().positive(),
    modulus_range: z.number().int().positive(),
    timeout_seconds: z.number().positive(),
  })
  .strict()
  .superRefine((config, context) => {
    if (
      config.num_shares > 1 &&
      config.reconstruction_threshold > 1 &&
      config.reconstruction_threshold >= config.num_shares
    ) {
      context.addIssue({
        code: "custom",
        message: "reconstruction threshold must be less than num_shares",
        path: ["reconstruction_threshold"],
      });
    }
    if (
      config.modulus_range <= config.quantization_range ||
      config.modulus_range > 2 ** 32 ||
      !Number.isInteger(Math.log2(config.modulus_range))
    ) {
      context.addIssue({
        code: "custom",
        message:
          "modulus_range must be a power of two above quantization_range and at most 2^32",
        path: ["modulus_range"],
      });
    }
  });

export type SecAggPlusConfig = z.infer<typeof secAggPlusConfigSchema>;

export const experimentConfigSchema = z
  .object({
    run: runConfigSchema,
    model: modelConfigSchema,
    data: dataConfigSchema,
    training: trainingConfigSchema,
    aggregation: aggregationConfigSchema,
    attack: attackConfigSchema,
    execution: executionConfigSchema,
    secaggplus: secAggPlusConfigSchema.optional(),
  })
  .strict()
  .superRefine((config, context) => {
    if (
      config.execution.mode !== "local-research" &&
      config.data.num_clients > 10
    ) {
      context.addIssue({
        code: "custom",
        message: "Flower modes support at most 10 logical clients",
        path: ["data", "num_clients"],
      });
    }

    const secure = config.secaggplus;
    if (config.execution.mode !== "flower-secaggplus") {
      if (secure !== undefined) {
        context.addIssue({
          code: "custom",
          message: "secaggplus is only valid in flower-secaggplus mode",
          path: ["secaggplus"],
        });
      }
      return;
    }
    if (secure === undefined) {
      context.addIssue({
        code: "custom",
        message: "flower-secaggplus mode requires protocol configuration",
        path: ["secaggplus"],
      });
      return;
    }
    if (config.aggregation.method !== "fedavg") {
      context.addIssue({
        code: "custom",
        message: "flower-secaggplus mode requires FedAvg",
        path: ["aggregation", "method"],
      });
    }
    if (config.aggregation.server_validation) {
      context.addIssue({
        code: "custom",
        message: "server validation is unavailable under secure aggregation",
        path: ["aggregation", "server_validation"],
      });
    }
    if (config.aggregation.tdaw_variant != null) {
      context.addIssue({
        code: "custom",
        message: "TDAW variants are unavailable under secure aggregation",
        path: ["aggregation", "tdaw_variant"],
      });
    }
    const selectedClients = Math.max(
      2,
      Math.min(
        config.data.num_clients,
        Math.ceil(config.training.client_fraction * config.data.num_clients),
      ),
    );
    if (selectedClients < 3) {
      context.addIssue({
        code: "custom",
        message: "SecAgg+ requires at least three selected clients per round",
        path: ["training", "client_fraction"],
      });
    }
    if (secure.num_shares > selectedClients) {
      context.addIssue({
        code: "custom",
        message: "num_shares cannot exceed selected clients per round",
        path: ["secaggplus", "num_shares"],
      });
    } else if (
      secure.num_shares < selectedClients &&
      secure.num_shares % 2 === 0
    ) {
      context.addIssue({
        code: "custom",
        message: "num_shares must be odd when below selected clients",
        path: ["secaggplus", "num_shares"],
      });
    }
    if (
      selectedClients >=
      Math.ceil(secure.modulus_range / secure.quantization_range)
    ) {
      context.addIssue({
        code: "custom",
        message: "selected clients exhaust quantization/modulus capacity",
        path: ["secaggplus", "quantization_range"],
      });
    }
  });

export type ExperimentConfig = z.infer<typeof experimentConfigSchema>;
export type ControlExperimentConfig = ExperimentConfig;

export const createExperimentRequestSchema = z
  .object({
    name: z.string().min(1).max(120).regex(createNamePattern),
    config: experimentConfigSchema,
  })
  .strict();

export type CreateExperimentRequest = z.infer<
  typeof createExperimentRequestSchema
>;
export type CreateExperiment = CreateExperimentRequest;

export const experimentFailureSchema = z
  .object({
    code: z.string().min(1),
    message: z.string().min(1),
    diagnostic: z
      .string()
      .min(1)
      .refine((value) => Array.from(value).length <= 4_096, {
        message: "Diagnostic must contain at most 4096 Unicode characters",
      })
      .nullable(),
  })
  .strict();

export type ExperimentFailure = z.infer<typeof experimentFailureSchema>;

export const experimentRecordSchema = z
  .object({
    id: z.string().uuid().regex(canonicalUuidPattern),
    name: z.string(),
    status: experimentStatusSchema,
    config: z.record(z.string(), z.unknown()),
    failure: experimentFailureSchema.nullable(),
    created_at_utc: z.iso.datetime({ offset: true }),
    updated_at_utc: z.iso.datetime({ offset: true }),
  })
  .strict()
  .superRefine((experiment, context) => {
    if (experiment.status === "failed" && experiment.failure === null) {
      context.addIssue({
        code: "custom",
        message: "failed experiments must include failure diagnostics",
        path: ["failure"],
      });
    } else if (experiment.status !== "failed" && experiment.failure !== null) {
      context.addIssue({
        code: "custom",
        message: "only failed experiments may include failure diagnostics",
        path: ["failure"],
      });
    }
  });

export type ExperimentRecord = z.infer<typeof experimentRecordSchema>;

const experimentSummaryFailureSchema = experimentFailureSchema.extend({
  diagnostic: z.null(),
});

export const experimentSummarySchema = z
  .object({
    id: z.string().uuid().regex(canonicalUuidPattern),
    name: z.string(),
    status: experimentStatusSchema,
    config: z.record(z.string(), z.unknown()),
    failure: experimentSummaryFailureSchema.nullable(),
    created_at_utc: z.iso.datetime({ offset: true }),
    updated_at_utc: z.iso.datetime({ offset: true }),
  })
  .strict()
  .superRefine((experiment, context) => {
    if (experiment.status === "failed" && experiment.failure === null) {
      context.addIssue({
        code: "custom",
        message: "failed experiment summaries must include failure details",
        path: ["failure"],
      });
    } else if (experiment.status !== "failed" && experiment.failure !== null) {
      context.addIssue({
        code: "custom",
        message: "only failed experiment summaries may include failure details",
        path: ["failure"],
      });
    }
  });

export function currentExperimentConfig(
  experiment: ExperimentRecord,
): ExperimentConfig | null {
  const parsed = experimentConfigSchema.safeParse(experiment.config);
  return parsed.success ? parsed.data : null;
}

const executionModeMetadataSchema = z
  .object({
    execution: z
      .object({
        mode: executionModeSchema,
      })
      .passthrough(),
  })
  .passthrough();

export function experimentExecutionMode(
  experiment: ExperimentRecord,
): ExecutionMode | null {
  const parsed = executionModeMetadataSchema.safeParse(experiment.config);
  return parsed.success ? parsed.data.execution.mode : null;
}

export function isAggregateOnlyExperiment(
  experiment: ExperimentRecord,
): boolean {
  return experimentExecutionMode(experiment) === "flower-secaggplus";
}

export const componentScoresSchema = z
  .object({
    norm: z.number().min(0).max(1),
    direction: z.number().min(0).max(1),
    sign: z.number().min(0).max(1),
    temporal: z.number().min(0).max(1),
    validation: z.number().min(0).max(1),
  })
  .strict();

export type ComponentScores = z.infer<typeof componentScoresSchema>;

const nullableNumber = z.number().nullable();
const nullableNonnegativeNumber = z.number().nonnegative().nullable();

export const fingerprintSchema = z
  .object({
    l2_norm: nullableNonnegativeNumber,
    log_l2_norm: nullableNumber,
    mean_abs: nullableNonnegativeNumber,
    max_abs: nullableNonnegativeNumber,
    cosine_to_reference: z.number().min(-1).max(1).nullable(),
    sign_agreement: z.number().min(0).max(1).nullable(),
    temporal_distance: nullableNonnegativeNumber,
    validation_loss_delta: nullableNumber,
    finite_ratio: z.number().min(0).max(1).nullable(),
  })
  .strict();

export type Fingerprint = z.infer<typeof fingerprintSchema>;

export const detectorMetricsSchema = z
  .object({
    available: z.boolean(),
    reason: z.string().nullable(),
    low_weight_threshold: z.number().min(0).max(1),
    malicious_support: z.number().int().nonnegative(),
    honest_support: z.number().int().nonnegative(),
    honest_rejection_rate: z.number().min(0).max(1).nullable(),
    accepted_count: z.number().int().nonnegative(),
    tpr: z.number().min(0).max(1).nullable(),
    fpr: z.number().min(0).max(1).nullable(),
    precision: z.number().min(0).max(1).nullable(),
    f1: z.number().min(0).max(1).nullable(),
    malicious_weight_mass: z.number().min(0).max(1).nullable(),
    weight_entropy: nullableNonnegativeNumber,
  })
  .strict();

export type DetectorMetrics = z.infer<typeof detectorMetricsSchema>;

export const timingBreakdownSchema = z
  .object({
    model_training: z.number().nonnegative().optional(),
    attack_injection: z.number().nonnegative().optional(),
    server_validation: z.number().nonnegative().optional(),
    aggregation_wall: z.number().nonnegative(),
    test_evaluation: z.number().nonnegative(),
    round_wall: z.number().nonnegative(),
    python_array_conversion: z.number().nonnegative().optional(),
    python_input_json_serialization: z.number().nonnegative().optional(),
    python_output_json_deserialization: z.number().nonnegative().optional(),
    bridge_call_wall: z.number().nonnegative().optional(),
    bridge_total_wall: z.number().nonnegative().optional(),
    rust_input_copy: z.number().nonnegative().optional(),
    rust_input_json_deserialization: z.number().nonnegative().optional(),
    rust_fingerprinting: z.number().nonnegative().optional(),
    rust_scoring_weighting: z.number().nonnegative().optional(),
    rust_aggregation: z.number().nonnegative().optional(),
    rust_output_array_conversion: z.number().nonnegative().optional(),
    rust_output_json_serialization: z.number().nonnegative().optional(),
    baseline_aggregation: z.number().nonnegative().optional(),
    baseline_total_wall: z.number().nonnegative().optional(),
    secaggplus_setup: z.number().nonnegative().optional(),
    secaggplus_share_keys: z.number().nonnegative().optional(),
    secaggplus_collect_masked_vectors: z.number().nonnegative().optional(),
    secaggplus_unmask: z.number().nonnegative().optional(),
    secaggplus_protocol: z.number().nonnegative().optional(),
    flower_client_total_max: z.number().nonnegative().optional(),
    flower_transport_and_scheduling_residual: z
      .number()
      .nonnegative()
      .optional(),
    flower_round_through_aggregation: z.number().nonnegative().optional(),
  })
  .strict();

export type TimingBreakdown = z.infer<typeof timingBreakdownSchema>;

export const secureAggregationCommunicationSchema = z
  .object({
    measurement: z.literal("flower_record_count_bytes"),
    transport_framing_included: z.literal(false),
    baseline_model_payload_bytes: z.number().int().nonnegative(),
    protocol_payload_bytes_sent: z.number().int().nonnegative(),
    protocol_payload_bytes_received: z.number().int().nonnegative(),
    protocol_payload_bytes_total: z.number().int().nonnegative(),
    payload_overhead_bytes: z.number().int(),
    payload_overhead_ratio: z.number(),
  })
  .strict();

export type SecureAggregationCommunication = z.infer<
  typeof secureAggregationCommunicationSchema
>;

export const secureAggregationMetricSchema = z
  .object({
    protocol: z.literal("SecAgg+"),
    workflow: z.literal("SecAggPlusWorkflow"),
    num_shares: z.number().int().min(2),
    threshold: z.number().int().min(2),
    sampled_client_count: z.number().int().min(2),
    contributing_client_count: z.number().int().min(2),
    dropout_count: z.number().int().nonnegative(),
    communication: secureAggregationCommunicationSchema,
  })
  .strict();

export type SecureAggregationMetric = z.infer<
  typeof secureAggregationMetricSchema
>;

export const observabilitySchema = z.enum([
  "individual_updates",
  "aggregate_only",
]);

export type Observability = z.infer<typeof observabilitySchema>;

export const roundMetricSchema = z
  .object({
    round: z.number().int().min(1),
    test_accuracy: z.number().min(0).max(1),
    test_loss: z.number(),
    aggregation_method: aggregationMethodSchema,
    aggregation_variant: tdawVariantSchema.nullable(),
    aggregation_backend: aggregationBackendSchema,
    observability: observabilitySchema.optional(),
    detector: detectorMetricsSchema.optional(),
    oracle_honest_mean_distance: nullableNonnegativeNumber.optional(),
    timing_ms: timingBreakdownSchema,
    approximate_communication_bytes: z.number().int().nonnegative(),
    secure_aggregation: secureAggregationMetricSchema.optional(),
  })
  .passthrough()
  .superRefine((metric, context) => {
    if (metric.aggregation_backend === "flower_secaggplus") {
      if (metric.aggregation_method !== "fedavg") {
        context.addIssue({
          code: "custom",
          message: "SecAgg+ metrics must use FedAvg",
          path: ["aggregation_method"],
        });
      }
      if (metric.aggregation_variant !== null) {
        context.addIssue({
          code: "custom",
          message: "SecAgg+ metrics cannot expose a TDAW variant",
          path: ["aggregation_variant"],
        });
      }
      if (metric.observability !== "aggregate_only") {
        context.addIssue({
          code: "custom",
          message: "SecAgg+ metrics must be aggregate-only",
          path: ["observability"],
        });
      }
      if (metric.secure_aggregation === undefined) {
        context.addIssue({
          code: "custom",
          message: "SecAgg+ metrics must include secure aggregation metadata",
          path: ["secure_aggregation"],
        });
      }
      if (metric.detector !== undefined) {
        context.addIssue({
          code: "custom",
          message: "SecAgg+ metrics cannot expose detector evidence",
          path: ["detector"],
        });
      }
      if (metric.oracle_honest_mean_distance !== undefined) {
        context.addIssue({
          code: "custom",
          message: "SecAgg+ metrics cannot expose oracle evidence",
          path: ["oracle_honest_mean_distance"],
        });
      }
      for (const timingField of [
        "secaggplus_setup",
        "secaggplus_share_keys",
        "secaggplus_collect_masked_vectors",
        "secaggplus_unmask",
        "secaggplus_protocol",
      ] as const) {
        if (metric.timing_ms[timingField] === undefined) {
          context.addIssue({
            code: "custom",
            message: `SecAgg+ metrics must include ${timingField} timing`,
            path: ["timing_ms", timingField],
          });
        }
      }
    }
  });

export type RoundMetric = z.infer<typeof roundMetricSchema>;

export const nodeTimingSchema = z
  .object({
    source: z.literal("client_reported"),
    phases_ms: z
      .object({
        startup: z.number().nonnegative(),
        training: z.number().nonnegative(),
        attack_injection: z.number().nonnegative(),
        serialization: z.number().nonnegative(),
        total: z.number().nonnegative(),
      })
      .strict(),
  })
  .strict();

export type NodeTiming = z.infer<typeof nodeTimingSchema>;

export const clientDecisionSchema = z
  .object({
    client_id: z.string(),
    sample_count: z.number().int().nonnegative(),
    is_malicious_ground_truth: z.boolean(),
    is_configured_malicious_client: z.boolean(),
    attack_type_ground_truth: z.string(),
    accepted: z.boolean(),
    reason_codes: z.array(z.string()),
    component_scores: componentScoresSchema,
    anomaly_score: z.number().min(0).max(1),
    anomaly_innovation: z.number(),
    trust: z.number().min(0).max(1),
    weight: z.number().min(0).max(1),
    weight_is_defined: z.boolean(),
    fingerprint: fingerprintSchema.nullable(),
    node_timing: nodeTimingSchema.optional(),
  })
  .strict();

export type ClientDecision = z.infer<typeof clientDecisionSchema>;

export const artifactMetadataSchema = z
  .object({
    name: z.string(),
    media_type: z.string(),
    size_bytes: z.number().int().nonnegative(),
  })
  .strict();

export type ArtifactMetadata = z.infer<typeof artifactMetadataSchema>;

export const clientSampleSummarySchema = z
  .object({
    client_id: z.string(),
    sample_count: z.number().int().nonnegative(),
    label_histogram: z.array(z.number().int().nonnegative()).length(10),
  })
  .strict();

export type ClientSampleSummary = z.infer<typeof clientSampleSummarySchema>;

export const digitSampleSchema = z
  .object({
    id: z.string().min(1),
    client_id: z.string().min(1),
    label: z.number().int().min(0).max(9),
    width: z.number().int().min(1).max(28),
    height: z.number().int().min(1).max(28),
    pixels: z.array(z.number().min(0).max(1)).max(784),
    transformation: z.string().optional(),
  })
  .strict()
  .superRefine((sample, context) => {
    if (sample.pixels.length !== sample.width * sample.height) {
      context.addIssue({
        code: "custom",
        message:
          "pixels must contain exactly width multiplied by height values",
        path: ["pixels"],
      });
    }
  });

export type DigitSample = z.infer<typeof digitSampleSchema>;

export const sampleCatalogSchema = z
  .object({
    schema_version: z.literal("1.0.0"),
    clients: z.array(clientSampleSummarySchema),
    samples: z.array(digitSampleSchema),
  })
  .strict()
  .superRefine((catalog, context) => {
    const clientIds = new Set<string>();
    for (const [index, client] of catalog.clients.entries()) {
      if (clientIds.has(client.client_id)) {
        context.addIssue({
          code: "custom",
          message: "client IDs must be unique",
          path: ["clients", index, "client_id"],
        });
      }
      clientIds.add(client.client_id);
    }

    const sampleIds = new Set<string>();
    const sampleCounts = new Map<string, number>();
    for (const [index, sample] of catalog.samples.entries()) {
      if (sampleIds.has(sample.id)) {
        context.addIssue({
          code: "custom",
          message: "sample IDs must be unique",
          path: ["samples", index, "id"],
        });
      }
      sampleIds.add(sample.id);

      if (!clientIds.has(sample.client_id)) {
        context.addIssue({
          code: "custom",
          message: "sample client_id must exist in the client catalog",
          path: ["samples", index, "client_id"],
        });
      }

      const count = (sampleCounts.get(sample.client_id) ?? 0) + 1;
      sampleCounts.set(sample.client_id, count);
      if (count > 3) {
        context.addIssue({
          code: "custom",
          message: "a client may expose at most three display samples",
          path: ["samples", index, "client_id"],
        });
      }
    }
  });

export type SampleCatalog = z.infer<typeof sampleCatalogSchema>;

export const errorEnvelopeSchema = z
  .object({
    error: z
      .object({
        code: z.string(),
        message: z.string(),
        details: z.record(z.string(), z.unknown()).optional(),
      })
      .strict(),
  })
  .strict();

export type ErrorEnvelope = z.infer<typeof errorEnvelopeSchema>;

export const configPresetIdSchema = z.enum(["smoke", "tdaw-full-signflip"]);

export type ConfigPresetId = z.infer<typeof configPresetIdSchema>;

export const experimentFormValuesSchema = z
  .object({
    preset: configPresetIdSchema,
    name: z.string().min(1).max(120).regex(createNamePattern),
    mode: executionModeSchema,
    seed: z.number().int().nonnegative(),
    clients: z.number().int().min(2),
    rounds: z.number().int().min(1),
    clientFraction: z.number().positive().max(1),
    localEpochs: z.number().int().min(1),
    batchSize: z.number().int().min(1),
    learningRate: z.number().positive(),
    partition: partitionKindSchema,
    dirichletAlpha: z.number().positive(),
    attack: attackKindSchema,
    maliciousFraction: z.number().min(0).lt(1),
    aggregation: aggregationMethodSchema,
    tdawVariant: tdawVariantSchema,
    serverValidation: z.boolean(),
    rho: z.number().min(0).max(1),
    worseningPenalty: z.number().nonnegative(),
    recoveryBonus: z.number().nonnegative(),
  })
  .strict()
  .superRefine((values, context) => {
    if (values.mode !== "local-research" && values.clients > 10) {
      context.addIssue({
        code: "custom",
        message: "Flower modes support at most 10 logical clients",
        path: ["clients"],
      });
    }

    if (values.mode === "flower-secaggplus") {
      const selectedClients = Math.max(
        2,
        Math.min(
          values.clients,
          Math.ceil(values.clientFraction * values.clients),
        ),
      );
      if (selectedClients < 3) {
        context.addIssue({
          code: "custom",
          message: "SecAgg+ requires at least three selected clients per round",
          path: [values.clients < 3 ? "clients" : "clientFraction"],
        });
      }
    }

    if (
      values.aggregation === "tdaw" &&
      values.tdawVariant === "temporal_ema" &&
      values.rho === 0
    ) {
      context.addIssue({
        code: "custom",
        message: "rho must be positive for the temporal EMA variant",
        path: ["rho"],
      });
    }

    if (
      values.aggregation === "tdaw" &&
      values.tdawVariant === "full" &&
      (values.worseningPenalty !== 0 || values.recoveryBonus !== 0) &&
      values.worseningPenalty <= values.recoveryBonus
    ) {
      context.addIssue({
        code: "custom",
        message:
          "worsening penalty must exceed recovery bonus when innovation is enabled",
        path: ["worseningPenalty"],
      });
    }
  });

export type ExperimentFormValues = z.infer<typeof experimentFormValuesSchema>;
