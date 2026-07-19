import {
  experimentConfigSchema,
  experimentFormValuesSchema,
  type ConfigPresetId,
  type CreateExperimentRequest,
  type ExperimentConfig,
  type ExperimentFormValues,
} from "@/lib/types";

type TdawPresetConfig = {
  scoring: Record<string, number | boolean>;
  temporal: {
    rho: number;
    worsening_penalty: number;
    recovery_bonus: number;
    initial_trust: number;
  };
  weighting: Record<string, number | boolean>;
  aggregate: Record<string, number>;
};

type PresetSource = {
  label: string;
  description: string;
  config: ExperimentConfig;
  formValues: ExperimentFormValues;
  tdaw: TdawPresetConfig;
};

const SECAGGPLUS_DEFAULTS = {
  num_shares: 3,
  reconstruction_threshold: 2,
  max_weight: 9_000,
  clipping_range: 8,
  quantization_range: 2 ** 22,
  modulus_range: 2 ** 32,
  timeout_seconds: 120,
} as const;

const smokeTdaw = {
  scoring: {
    epsilon: 1e-12,
    min_finite_ratio: 1,
    absolute_max_norm: 1_000_000,
    reject_zero_norm: false,
    norm_z_soft: 2.5,
    norm_z_scale: 1.5,
    min_cosine: 0,
    cosine_span: 1,
    min_sign_agreement: 0.45,
    sign_span: 0.45,
    temporal_soft: 0.75,
    temporal_scale: 1,
    validation_loss_soft: 0,
    validation_loss_scale: 0.1,
    norm_weight: 1,
    direction_weight: 1,
    sign_weight: 1,
    temporal_weight: 0.75,
    validation_weight: 1.25,
    reject_threshold: 0.8,
    min_rounds_before_soft_reject: 1,
  },
  temporal: {
    rho: 0.8,
    worsening_penalty: 0.25,
    recovery_bonus: 0.05,
    initial_trust: 0.7,
  },
  weighting: {
    sample_power: 1,
    trust_weight: 2,
    anomaly_weight: 3,
    temperature: 1,
    max_weight: 0.4,
    fallback_keep_best: true,
  },
  aggregate: {
    clip_factor: 2,
    epsilon: 1e-12,
    trimmed_fraction: 0.2,
  },
} satisfies TdawPresetConfig;

const fullTdaw = {
  ...smokeTdaw,
  scoring: {
    ...smokeTdaw.scoring,
    temporal_weight: 0,
    min_rounds_before_soft_reject: 0,
  },
} satisfies TdawPresetConfig;

function committedConfig(
  name: string,
  tdaw: TdawPresetConfig,
  options: { emitStdoutEvents: boolean; lowWeightThreshold?: number },
): ExperimentConfig {
  return experimentConfigSchema.parse({
    run: {
      name,
      seed: 20_260_717,
      output_dir: ".data/runs",
    },
    model: {
      kind: "mlp_mnist",
      hidden_dim: 64,
    },
    data: {
      root: ".data/mnist",
      num_clients: 5,
      partition: "iid",
      dirichlet_alpha: 1,
      validation_size: 256,
      train_subset_size: 2_500,
      test_subset_size: 1_000,
      min_client_samples: 100,
    },
    training: {
      rounds: 5,
      client_fraction: 1,
      local_epochs: 1,
      batch_size: 64,
      learning_rate: 0.05,
    },
    aggregation: {
      method: "tdaw",
      tdaw_variant: "full",
      trim_fraction: 0.2,
      server_validation: true,
      ...(options.lowWeightThreshold === undefined
        ? {}
        : { low_weight_threshold: options.lowWeightThreshold }),
      tdaw,
    },
    attack: {
      kind: "sign_flip",
      fraction: 0.2,
      scale: 5,
      gaussian_std: 1,
      label_shift: 1,
      start_round: 1,
      period: 1,
      active_rounds: 1,
    },
    execution: {
      mode: "local-research",
      device: "cpu",
      allow_python_fallback: false,
      emit_stdout_events: options.emitStdoutEvents,
    },
  });
}

function formValues(
  preset: ConfigPresetId,
  config: ExperimentConfig,
): ExperimentFormValues {
  const temporal = (config.aggregation.tdaw as TdawPresetConfig).temporal;
  return experimentFormValuesSchema.parse({
    preset,
    name: config.run.name,
    mode: config.execution.mode,
    seed: config.run.seed,
    clients: config.data.num_clients,
    rounds: config.training.rounds,
    clientFraction: config.training.client_fraction,
    localEpochs: config.training.local_epochs,
    batchSize: config.training.batch_size,
    learningRate: config.training.learning_rate,
    partition: config.data.partition,
    dirichletAlpha: config.data.dirichlet_alpha,
    attack: config.attack.kind,
    maliciousFraction: config.attack.fraction,
    aggregation: config.aggregation.method,
    tdawVariant: config.aggregation.tdaw_variant,
    serverValidation: config.aggregation.server_validation,
    rho: temporal.rho,
    worseningPenalty: temporal.worsening_penalty,
    recoveryBonus: temporal.recovery_bonus,
  });
}

const smokeConfig = committedConfig("smoke-tdaw-signflip", smokeTdaw, {
  emitStdoutEvents: true,
});
const fullConfig = committedConfig("full-signflip", fullTdaw, {
  emitStdoutEvents: false,
  lowWeightThreshold: 0.01,
});

export const CONFIG_PRESETS = {
  smoke: {
    label: "Smoke · TDAW sign flip",
    description: "Five clients and five rounds from configs/smoke.toml.",
    config: smokeConfig,
    formValues: formValues("smoke", smokeConfig),
    tdaw: smokeTdaw,
  },
  "tdaw-full-signflip": {
    label: "Full TDAW · sign flip",
    description:
      "Matched full-hysteresis ablation from configs/tdaw-full-signflip.toml.",
    config: fullConfig,
    formValues: formValues("tdaw-full-signflip", fullConfig),
    tdaw: fullTdaw,
  },
} satisfies Record<ConfigPresetId, PresetSource>;

export const CONFIG_PRESET_OPTIONS = (
  Object.entries(CONFIG_PRESETS) as [ConfigPresetId, PresetSource][]
).map(([id, preset]) => ({
  id,
  label: preset.label,
  description: preset.description,
}));

export const DEFAULT_EXPERIMENT_FORM_VALUES: ExperimentFormValues = {
  ...CONFIG_PRESETS.smoke.formValues,
};

export function formValuesForPreset(
  presetId: ConfigPresetId,
): ExperimentFormValues {
  return { ...CONFIG_PRESETS[presetId].formValues };
}

export function buildExperimentConfig(
  unparsedValues: ExperimentFormValues,
): ExperimentConfig {
  const values = experimentFormValuesSchema.parse(unparsedValues);
  const preset = CONFIG_PRESETS[values.preset];
  const source = preset.config;
  const historyAblation =
    values.tdawVariant === "fingerprint_only" ||
    values.tdawVariant === "temporal_ema";
  const temporal =
    values.tdawVariant === "fingerprint_only"
      ? {
          ...preset.tdaw.temporal,
          rho: 0,
          worsening_penalty: 0,
          recovery_bonus: 0,
        }
      : values.tdawVariant === "temporal_ema"
        ? {
            ...preset.tdaw.temporal,
            rho: values.rho,
            worsening_penalty: 0,
            recovery_bonus: 0,
          }
        : {
            ...preset.tdaw.temporal,
            rho: values.rho,
            worsening_penalty: values.worseningPenalty,
            recovery_bonus: values.recoveryBonus,
          };
  const aggregateOnly = values.mode === "flower-secaggplus";
  const aggregation = aggregateOnly
    ? {
        method: "fedavg" as const,
        tdaw_variant: null,
        trim_fraction: source.aggregation.trim_fraction,
        server_validation: false,
      }
    : values.aggregation === "tdaw"
      ? {
          method: values.aggregation,
          tdaw_variant: values.tdawVariant,
          trim_fraction: source.aggregation.trim_fraction,
          server_validation: values.serverValidation,
          low_weight_threshold: source.aggregation.low_weight_threshold ?? 0.01,
          tdaw: {
            scoring: {
              ...preset.tdaw.scoring,
              ...(historyAblation
                ? {
                    temporal_weight: 0,
                    min_rounds_before_soft_reject: 0,
                  }
                : {}),
            },
            temporal,
            weighting: { ...preset.tdaw.weighting },
            aggregate: { ...preset.tdaw.aggregate },
          },
        }
      : {
          method: values.aggregation,
          tdaw_variant: null,
          trim_fraction: source.aggregation.trim_fraction,
          server_validation: values.serverValidation,
          low_weight_threshold: source.aggregation.low_weight_threshold ?? 0.01,
        };

  return experimentConfigSchema.parse({
    run: {
      ...source.run,
      name: values.name,
      seed: values.seed,
    },
    model: { ...source.model },
    data: {
      ...source.data,
      num_clients: values.clients,
      partition: values.partition,
      dirichlet_alpha: values.dirichletAlpha,
    },
    training: {
      rounds: values.rounds,
      client_fraction: values.clientFraction,
      local_epochs: values.localEpochs,
      batch_size: values.batchSize,
      learning_rate: values.learningRate,
    },
    aggregation,
    attack: {
      ...source.attack,
      kind: values.attack,
      fraction: values.maliciousFraction,
    },
    execution: {
      ...source.execution,
      mode: values.mode,
    },
    ...(aggregateOnly ? { secaggplus: SECAGGPLUS_DEFAULTS } : {}),
  });
}

export function buildCreateExperimentRequest(
  values: ExperimentFormValues,
): CreateExperimentRequest {
  return {
    name: values.name,
    config: buildExperimentConfig(values),
  };
}
