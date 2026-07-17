import { z } from "zod";

import type { ExperimentFormValues, ExperimentRecord } from "@/lib/types";

const apiBase =
  process.env.NEXT_PUBLIC_TDAW_API_BASE ?? "http://127.0.0.1:8787";

const experimentSchema = z.object({
  id: z.string(),
  name: z.string(),
  status: z.enum([
    "draft",
    "queued",
    "running",
    "completed",
    "failed",
    "stopped",
  ]),
  config: z.record(z.string(), z.unknown()),
  created_at_utc: z.string(),
  updated_at_utc: z.string(),
});

export async function fetchExperiments(
  url: string,
): Promise<ExperimentRecord[]> {
  const response = await fetch(url);
  if (!response.ok) {
    throw new Error(`API request failed: ${response.status}`);
  }
  return z.array(experimentSchema).parse(await response.json());
}

export function experimentsUrl() {
  return `${apiBase}/api/v1/experiments`;
}

export async function createExperiment(
  values: ExperimentFormValues,
): Promise<ExperimentRecord> {
  const config = {
    run: { name: values.name, seed: 20260717, output_dir: ".data/runs" },
    model: { kind: "mlp_mnist", hidden_dim: 128 },
    data: {
      num_clients: values.clients,
      partition: values.partition,
      dirichlet_alpha: values.dirichletAlpha,
      validation_size: 500,
    },
    training: {
      rounds: values.rounds,
      client_fraction: 1,
      local_epochs: 1,
      batch_size: 64,
      learning_rate: 0.05,
    },
    aggregation: {
      method: values.aggregation,
      server_validation: true,
      tdaw: {
        temporal: {
          rho: values.rho,
          worsening_penalty: values.worseningPenalty,
          recovery_bonus: values.recoveryBonus,
        },
      },
    },
    attack: {
      kind: values.attack,
      fraction: values.maliciousFraction,
      scale: 5,
    },
    execution: { mode: "local-research", device: "cpu" },
  };
  const response = await fetch(experimentsUrl(), {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ name: values.name, config }),
  });
  if (!response.ok) {
    throw new Error(`Create failed: ${response.status}`);
  }
  return experimentSchema.parse(await response.json());
}

export async function startExperiment(id: string): Promise<ExperimentRecord> {
  const response = await fetch(`${apiBase}/api/v1/experiments/${id}/start`, {
    method: "POST",
  });
  if (!response.ok) {
    throw new Error(`Start failed: ${response.status}`);
  }
  return experimentSchema.parse(await response.json());
}
