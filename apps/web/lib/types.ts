export type ExperimentStatus =
  | "draft"
  | "queued"
  | "running"
  | "completed"
  | "failed"
  | "stopped";

export type ExperimentRecord = {
  id: string;
  name: string;
  status: ExperimentStatus;
  config: Record<string, unknown>;
  created_at_utc: string;
  updated_at_utc: string;
};

export type MetricPoint = {
  round: number;
  accuracy: number;
  loss: number;
  maliciousWeightMass: number;
  fpr: number;
  aggregationMs: number;
};

export type ClientDecision = {
  clientId: string;
  malicious: boolean;
  attack: string;
  accepted: boolean;
  anomaly: number;
  innovation: number;
  trust: number;
  weight: number;
  validationDelta: number;
};

export type ExperimentFormValues = {
  name: string;
  aggregation: "tdaw" | "fedavg" | "coordinate_median" | "trimmed_mean";
  attack: "none" | "sign_flip" | "scaling" | "gaussian" | "label_flip";
  maliciousFraction: number;
  clients: number;
  rounds: number;
  partition: "iid" | "dirichlet";
  dirichletAlpha: number;
  rho: number;
  worseningPenalty: number;
  recoveryBonus: number;
};
