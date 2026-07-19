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
    num_clients: z.number().int().min(2),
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

export const experimentConfigSchema = z
  .object({
    run: runConfigSchema,
    model: modelConfigSchema,
    data: dataConfigSchema,
    training: trainingConfigSchema,
    aggregation: aggregationConfigSchema,
    attack: attackConfigSchema,
    execution: executionConfigSchema,
  })
  .strict();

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

export const experimentRecordSchema = z
  .object({
    id: z.string().uuid().regex(canonicalUuidPattern),
    name: z.string(),
    status: experimentStatusSchema,
    config: z.record(z.string(), z.unknown()),
    created_at_utc: z.iso.datetime({ offset: true }),
    updated_at_utc: z.iso.datetime({ offset: true }),
  })
  .strict();

export type ExperimentRecord = z.infer<typeof experimentRecordSchema>;

export function currentExperimentConfig(
  experiment: ExperimentRecord,
): ExperimentConfig | null {
  const parsed = experimentConfigSchema.safeParse(experiment.config);
  return parsed.success ? parsed.data : null;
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
    model_training: z.number().nonnegative(),
    attack_injection: z.number().nonnegative(),
    server_validation: z.number().nonnegative(),
    aggregation_wall: z.number().nonnegative(),
    test_evaluation: z.number().nonnegative(),
    round_wall: z.number().nonnegative(),
    python_array_conversion: z.number().nonnegative(),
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
  })
  .strict();

export type TimingBreakdown = z.infer<typeof timingBreakdownSchema>;

export const roundMetricSchema = z
  .object({
    round: z.number().int().min(1),
    test_accuracy: z.number().min(0).max(1),
    test_loss: z.number(),
    aggregation_method: aggregationMethodSchema,
    aggregation_variant: tdawVariantSchema.nullable(),
    aggregation_backend: aggregationBackendSchema,
    detector: detectorMetricsSchema,
    oracle_honest_mean_distance: nullableNonnegativeNumber,
    timing_ms: timingBreakdownSchema,
    approximate_communication_bytes: z.number().int().nonnegative(),
  })
  .passthrough();

export type RoundMetric = z.infer<typeof roundMetricSchema>;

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
