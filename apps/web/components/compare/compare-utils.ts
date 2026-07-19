import type {
  ExperimentRecord,
  RoundMetric,
  TimingBreakdown,
} from "@/lib/types";
import { currentExperimentConfig } from "@/lib/types";
import { experimentExecutionMode } from "@/lib/types";
import { experimentStatusPresentation } from "@/components/shared/experiment-status";

export function average(
  values: Array<number | null | undefined>,
): number | null {
  const available = values.filter((value): value is number => value != null);
  if (available.length === 0) return null;
  return available.reduce((sum, value) => sum + value, 0) / available.length;
}

export function sum(values: Array<number | null | undefined>): number | null {
  const available = values.filter((value): value is number => value != null);
  if (available.length === 0) return null;
  return available.reduce((total, value) => total + value, 0);
}

export function formatPercent(value: number | null | undefined): string {
  return value == null ? "—" : `${(value * 100).toFixed(1)}%`;
}

export function formatNumber(
  value: number | null | undefined,
  digits = 3,
): string {
  return value == null ? "—" : value.toFixed(digits);
}

export function formatMilliseconds(value: number | null | undefined): string {
  return value == null ? "—" : `${value.toFixed(1)} ms`;
}

export function formatBytes(value: number | null | undefined): string {
  if (value == null) return "—";
  const magnitude = Math.abs(value);
  if (magnitude < 1_024) return `${value} B`;
  if (magnitude < 1_048_576) return `${(value / 1_024).toFixed(1)} KiB`;
  return `${(value / 1_048_576).toFixed(1)} MiB`;
}

export function formatSignedPercent(value: number | null | undefined): string {
  if (value == null) return "—";
  const percent = value * 100;
  return `${percent > 0 ? "+" : ""}${percent.toFixed(1)}%`;
}

export function runLabel(experiment: ExperimentRecord): string {
  if (experimentExecutionMode(experiment) === "flower-secaggplus") {
    return "SecAgg+ · secure sum";
  }
  const aggregation = currentExperimentConfig(experiment)?.aggregation;
  if (!aggregation) return "Unsupported config";
  return aggregation.method === "tdaw"
    ? `TDAW · ${aggregation.tdaw_variant}`
    : aggregation.method.replaceAll("_", " ");
}

export function statusVariant(status: ExperimentRecord["status"]) {
  return experimentStatusPresentation[status].variant;
}

type FlatConfig = Record<string, string>;

function flattenConfig(value: unknown, prefix = "", output: FlatConfig = {}) {
  if (value === null || typeof value !== "object" || Array.isArray(value)) {
    output[prefix] = JSON.stringify(value);
    return output;
  }

  for (const [key, child] of Object.entries(value)) {
    flattenConfig(child, prefix ? `${prefix}.${key}` : key, output);
  }
  return output;
}

export function configDifferences(left: unknown, right: unknown) {
  const leftFlat = flattenConfig(left);
  const rightFlat = flattenConfig(right);
  return [...new Set([...Object.keys(leftFlat), ...Object.keys(rightFlat)])]
    .sort()
    .filter((key) => leftFlat[key] !== rightFlat[key])
    .map((key) => ({
      key,
      left: leftFlat[key] ?? "—",
      right: rightFlat[key] ?? "—",
    }));
}

export function comparisonSeries(
  left: RoundMetric[],
  right: RoundMetric[],
  selector: (metric: RoundMetric) => number | null,
) {
  const byRound = new Map<number, [number | null, number | null]>();
  for (const metric of left)
    byRound.set(metric.round, [selector(metric), null]);
  for (const metric of right) {
    const values = byRound.get(metric.round) ?? [null, null];
    values[1] = selector(metric);
    byRound.set(metric.round, values);
  }
  const rounds = [...byRound.keys()].sort((a, b) => a - b);
  return {
    rounds,
    left: rounds.map((round) => byRound.get(round)?.[0] ?? null),
    right: rounds.map((round) => byRound.get(round)?.[1] ?? null),
  };
}

export const timingRows: Array<{
  key: keyof TimingBreakdown;
  label: string;
  kind: "leaf" | "wall";
}> = [
  { key: "model_training", label: "Model training", kind: "leaf" },
  { key: "server_validation", label: "Server validation", kind: "leaf" },
  { key: "aggregation_wall", label: "Aggregation wall", kind: "wall" },
  { key: "rust_fingerprinting", label: "Rust fingerprinting", kind: "leaf" },
  {
    key: "rust_scoring_weighting",
    label: "Rust scoring & weighting",
    kind: "leaf",
  },
  { key: "rust_aggregation", label: "Rust aggregation", kind: "leaf" },
  { key: "test_evaluation", label: "Test evaluation", kind: "leaf" },
  { key: "round_wall", label: "Round wall", kind: "wall" },
];

export const aggregateOnlyTimingRows: typeof timingRows = [
  { key: "aggregation_wall", label: "Aggregation wall", kind: "wall" },
  { key: "test_evaluation", label: "Test evaluation", kind: "leaf" },
  { key: "round_wall", label: "Round wall", kind: "wall" },
  { key: "secaggplus_setup", label: "SecAgg+ setup", kind: "leaf" },
  {
    key: "secaggplus_share_keys",
    label: "SecAgg+ share keys",
    kind: "leaf",
  },
  {
    key: "secaggplus_collect_masked_vectors",
    label: "Collect masked vectors",
    kind: "leaf",
  },
  { key: "secaggplus_unmask", label: "SecAgg+ unmask", kind: "leaf" },
  {
    key: "secaggplus_protocol",
    label: "SecAgg+ protocol",
    kind: "wall",
  },
];
