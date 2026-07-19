import type { ExperimentRecord } from "@/lib/types";

const dateTimeFormatter = new Intl.DateTimeFormat("en-SG", {
  dateStyle: "medium",
  timeStyle: "short",
  timeZone: "Asia/Singapore",
});

const byteFormatter = new Intl.NumberFormat("en", {
  maximumFractionDigits: 1,
});

export function formatPercent(value: number | null | undefined): string {
  return value == null ? "—" : `${(value * 100).toFixed(1)}%`;
}

export function formatScalar(
  value: number | null | undefined,
  digits = 3,
): string {
  return value == null ? "—" : value.toFixed(digits);
}

export function formatMilliseconds(value: number | null | undefined): string {
  return value == null ? "—" : `${value.toFixed(value < 10 ? 2 : 1)} ms`;
}

export function formatBytes(value: number): string {
  const magnitude = Math.abs(value);
  if (magnitude < 1_000) return `${value} B`;
  if (magnitude < 1_000_000) {
    return `${byteFormatter.format(value / 1_000)} kB`;
  }
  if (magnitude < 1_000_000_000) {
    return `${byteFormatter.format(value / 1_000_000)} MB`;
  }
  return `${byteFormatter.format(value / 1_000_000_000)} GB`;
}

export function formatSignedPercent(value: number | null | undefined): string {
  if (value == null) return "—";
  const percent = value * 100;
  return `${percent > 0 ? "+" : ""}${percent.toFixed(1)}%`;
}

export function formatDateTime(value: string): string {
  const date = new Date(value);
  return Number.isNaN(date.valueOf()) ? value : dateTimeFormatter.format(date);
}

export function readConfigValue(
  experiment: ExperimentRecord,
  path: readonly string[],
): unknown {
  let value: unknown = experiment.config;
  for (const segment of path) {
    if (
      typeof value !== "object" ||
      value === null ||
      Array.isArray(value) ||
      !(segment in value)
    ) {
      return undefined;
    }
    value = (value as Record<string, unknown>)[segment];
  }
  return value;
}

export function formatConfigValue(value: unknown): string {
  if (value == null) return "—";
  if (typeof value === "boolean") return value ? "Enabled" : "Disabled";
  if (typeof value === "number") return value.toLocaleString("en");
  if (typeof value === "string") return value.replaceAll("_", " ");
  return "—";
}

export function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : "Unknown API error";
}
