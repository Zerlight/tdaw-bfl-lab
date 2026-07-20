import type { ZodType } from "zod";

import { buildCreateExperimentRequest } from "@/lib/config-presets";
import {
  liveExperimentSnapshotSchema,
  type LiveExperimentSnapshot,
} from "@/lib/live-types";
import {
  artifactMetadataSchema,
  clientDecisionSchema,
  createExperimentRequestSchema,
  deploymentReadinessSchema,
  errorEnvelopeSchema,
  experimentRecordSchema,
  experimentSummarySchema,
  healthSchema,
  roundMetricSchema,
  sampleCatalogSchema,
  type ArtifactMetadata,
  type ClientDecision,
  type DeploymentReadiness,
  type ExperimentFormValues,
  type ExperimentRecord,
  type ExperimentStatus,
  type Health,
  type RoundMetric,
  type SampleCatalog,
} from "@/lib/types";

export const API_PROXY_BASE = "/tdaw-data";
export const HEALTH_POLL_INTERVAL_MS = 10_000;
export const READINESS_POLL_INTERVAL_MS = 5_000;
export const STATUS_POLL_INTERVAL_MS = 1_000;
export const METRICS_POLL_INTERVAL_MS = 2_000;
export const CLIENTS_POLL_INTERVAL_MS = 1_500;

const ACTIVE_STATUSES = new Set<ExperimentStatus>(["queued", "running"]);
const TERMINAL_STATUSES = new Set<ExperimentStatus>([
  "completed",
  "failed",
  "stopped",
]);

type ApiErrorOptions = {
  status: number;
  code: string;
  details?: Record<string, unknown>;
  cause?: unknown;
};

export class ApiError extends Error {
  readonly status: number;
  readonly code: string;
  readonly details?: Record<string, unknown>;

  constructor(message: string, options: ApiErrorOptions) {
    super(message, { cause: options.cause });
    this.name = "ApiError";
    this.status = options.status;
    this.code = options.code;
    this.details = options.details;
  }
}

export type MetricsQuery = {
  afterRound?: number;
  limit?: number;
};

export type ClientsQuery = {
  round: number;
  offset?: number;
  limit?: number;
};

function experimentPath(id: string, suffix = ""): string {
  return `${API_PROXY_BASE}/experiments/${encodeURIComponent(id)}${suffix}`;
}

function boundedInteger(
  value: number,
  name: string,
  minimum: number,
  maximum: number,
): number {
  if (!Number.isInteger(value) || value < minimum || value > maximum) {
    throw new RangeError(
      `${name} must be an integer from ${minimum} to ${maximum}`,
    );
  }
  return value;
}

function appendQuery(path: string, values: Record<string, number>): string {
  const query = new URLSearchParams();
  for (const [name, value] of Object.entries(values)) {
    query.set(name, String(value));
  }
  return `${path}?${query.toString()}`;
}

export function healthUrl(): string {
  return `${API_PROXY_BASE}/health`;
}

export function deploymentReadinessUrl(): string {
  return `${API_PROXY_BASE}/deployment-readiness`;
}

export function experimentsUrl(): string {
  return `${API_PROXY_BASE}/experiments`;
}

export function experimentUrl(id: string): string {
  return experimentPath(id);
}

export function metricsUrl(
  id: string,
  { afterRound = 0, limit = 500 }: MetricsQuery = {},
): string {
  return appendQuery(experimentPath(id, "/metrics"), {
    after_round: boundedInteger(afterRound, "afterRound", 0, 4_294_967_295),
    limit: boundedInteger(limit, "limit", 1, 500),
  });
}

export const experimentMetricsUrl = metricsUrl;

export function clientsUrl(id: string, query: ClientsQuery | number): string {
  const {
    round,
    offset = 0,
    limit = 500,
  } = typeof query === "number" ? { round: query } : query;
  return appendQuery(experimentPath(id, "/clients"), {
    round: boundedInteger(round, "round", 1, 4_294_967_295),
    offset: boundedInteger(offset, "offset", 0, 1_000_000),
    limit: boundedInteger(limit, "limit", 1, 500),
  });
}

export const experimentClientsUrl = clientsUrl;

export function samplesUrl(id: string): string {
  return experimentPath(id, "/samples");
}

export const experimentSamplesUrl = samplesUrl;

export function artifactsUrl(id: string): string {
  return experimentPath(id, "/artifacts");
}

export const experimentArtifactsUrl = artifactsUrl;

export function experimentLiveUrl(id: string): string {
  return experimentPath(id, "/live");
}

export function experimentUpdatesUrl(id: string): string {
  return experimentPath(id, "/updates");
}

async function fetchResponse(
  url: string,
  init?: RequestInit,
): Promise<Response> {
  try {
    return await fetch(url, {
      cache: "no-store",
      ...init,
      headers: {
        accept: "application/json",
        ...init?.headers,
      },
    });
  } catch (cause) {
    throw new ApiError("Unable to reach the control API", {
      status: 0,
      code: "network_error",
      cause,
    });
  }
}

async function readJson(response: Response): Promise<unknown> {
  try {
    return await response.json();
  } catch (cause) {
    throw new ApiError(
      `Control API returned invalid JSON (HTTP ${response.status})`,
      {
        status: response.status,
        code: response.ok ? "invalid_api_response" : "invalid_error_response",
        cause,
      },
    );
  }
}

function validationDetails(error: {
  issues: readonly { code: string; message: string; path: PropertyKey[] }[];
}): Record<string, unknown> {
  return {
    issues: error.issues.map((issue) => ({
      code: issue.code,
      message: issue.message,
      path: issue.path.map(String),
    })),
  };
}

function parseResponse<T>(
  schema: ZodType<T>,
  payload: unknown,
  response: Response,
): T {
  const parsed = schema.safeParse(payload);
  if (parsed.success) {
    return parsed.data;
  }

  throw new ApiError(
    `Control API response did not match its contract (HTTP ${response.status})`,
    {
      status: response.status,
      code: "invalid_api_response",
      details: validationDetails(parsed.error),
      cause: parsed.error,
    },
  );
}

function throwResponseError(payload: unknown, response: Response): never {
  const parsed = errorEnvelopeSchema.safeParse(payload);
  if (parsed.success) {
    throw new ApiError(parsed.data.error.message, {
      status: response.status,
      code: parsed.data.error.code,
      details: parsed.data.error.details,
    });
  }

  throw new ApiError(
    `Control API error did not match its contract (HTTP ${response.status})`,
    {
      status: response.status,
      code: "invalid_error_response",
      details: validationDetails(parsed.error),
      cause: parsed.error,
    },
  );
}

async function request<T>(
  url: string,
  schema: ZodType<T>,
  init?: RequestInit,
): Promise<T> {
  const response = await fetchResponse(url, init);
  const payload = await readJson(response);
  if (!response.ok) {
    throwResponseError(payload, response);
  }
  return parseResponse(schema, payload, response);
}

export async function fetchHealth(url: string): Promise<Health> {
  const response = await fetchResponse(url);
  const payload = await readJson(response);

  // Unlike every other endpoint, /healthz returns the Health body for both
  // success and PostgreSQL-unavailable responses.
  if (response.status === 200 || response.status === 503) {
    return parseResponse(healthSchema, payload, response);
  }

  throwResponseError(payload, response);
}

export async function getHealth(): Promise<Health> {
  return fetchHealth(healthUrl());
}

export async function fetchDeploymentReadiness(
  url: string,
): Promise<DeploymentReadiness> {
  return request(url, deploymentReadinessSchema);
}

export async function getDeploymentReadiness(): Promise<DeploymentReadiness> {
  return fetchDeploymentReadiness(deploymentReadinessUrl());
}

export async function fetchExperiments(
  url: string,
): Promise<ExperimentRecord[]> {
  return request(url, experimentSummarySchema.array());
}

export async function listExperiments(): Promise<ExperimentRecord[]> {
  return fetchExperiments(experimentsUrl());
}

export async function fetchExperiment(url: string): Promise<ExperimentRecord> {
  return request(url, experimentRecordSchema);
}

export async function getExperiment(id: string): Promise<ExperimentRecord> {
  return fetchExperiment(experimentUrl(id));
}

export async function fetchLiveExperiment(
  url: string,
): Promise<LiveExperimentSnapshot> {
  return request(url, liveExperimentSnapshotSchema);
}

export async function getLiveExperiment(
  id: string,
): Promise<LiveExperimentSnapshot> {
  return fetchLiveExperiment(experimentLiveUrl(id));
}

export async function createExperiment(
  values: ExperimentFormValues,
): Promise<ExperimentRecord> {
  const body = createExperimentRequestSchema.parse(
    buildCreateExperimentRequest(values),
  );
  return request(experimentsUrl(), experimentRecordSchema, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
}

export async function startExperiment(id: string): Promise<ExperimentRecord> {
  return request(experimentPath(id, "/start"), experimentRecordSchema, {
    method: "POST",
  });
}

export async function stopExperiment(id: string): Promise<ExperimentRecord> {
  return request(experimentPath(id, "/stop"), experimentRecordSchema, {
    method: "POST",
  });
}

function queryInteger(url: string, name: string, fallback: number): number {
  const query = new URL(url, "http://control-api.local").searchParams.get(name);
  return query === null ? fallback : Number(query);
}

function replaceQueryInteger(url: string, name: string, value: number): string {
  const parsed = new URL(url, "http://control-api.local");
  parsed.searchParams.set(name, String(value));
  return `${parsed.pathname}?${parsed.searchParams.toString()}`;
}

async function fetchMetricsPage(url: string): Promise<RoundMetric[]> {
  return request(url, roundMetricSchema.array());
}

export async function fetchMetrics(url: string): Promise<RoundMetric[]> {
  const limit = boundedInteger(
    queryInteger(url, "limit", 500),
    "limit",
    1,
    500,
  );
  let afterRound = boundedInteger(
    queryInteger(url, "after_round", 0),
    "afterRound",
    0,
    4_294_967_295,
  );
  let nextUrl = url;
  const metrics: RoundMetric[] = [];

  while (true) {
    const page = await fetchMetricsPage(nextUrl);
    metrics.push(...page);
    if (page.length < limit) {
      return metrics;
    }

    const nextAfterRound = page.at(-1)?.round;
    if (nextAfterRound === undefined || nextAfterRound <= afterRound) {
      throw new ApiError("Metrics pagination did not advance", {
        status: 0,
        code: "invalid_api_response",
      });
    }
    afterRound = nextAfterRound;
    nextUrl = replaceQueryInteger(url, "after_round", afterRound);
  }
}

export const fetchRoundMetrics = fetchMetrics;

export async function getExperimentMetrics(
  id: string,
  query?: MetricsQuery,
): Promise<RoundMetric[]> {
  return fetchMetrics(metricsUrl(id, query));
}

async function fetchClientsPage(url: string): Promise<ClientDecision[]> {
  return request(url, clientDecisionSchema.array());
}

export async function fetchClients(url: string): Promise<ClientDecision[]> {
  const limit = boundedInteger(
    queryInteger(url, "limit", 500),
    "limit",
    1,
    500,
  );
  let offset = boundedInteger(
    queryInteger(url, "offset", 0),
    "offset",
    0,
    1_000_000,
  );
  let nextUrl = url;
  const clients: ClientDecision[] = [];

  while (true) {
    const page = await fetchClientsPage(nextUrl);
    clients.push(...page);
    if (page.length < limit) {
      return clients;
    }

    offset += page.length;
    nextUrl = replaceQueryInteger(url, "offset", offset);
  }
}

export const fetchClientDecisions = fetchClients;

export async function getClientDecisions(
  id: string,
  query: ClientsQuery,
): Promise<ClientDecision[]> {
  return fetchClients(clientsUrl(id, query));
}

export async function fetchSamples(url: string): Promise<SampleCatalog> {
  return request(url, sampleCatalogSchema);
}

export const fetchSampleCatalog = fetchSamples;

export async function getExperimentSamples(id: string): Promise<SampleCatalog> {
  return fetchSamples(samplesUrl(id));
}

export async function fetchArtifacts(url: string): Promise<ArtifactMetadata[]> {
  return request(url, artifactMetadataSchema.array());
}

export const fetchArtifactMetadata = fetchArtifacts;

export async function listExperimentArtifacts(
  id: string,
): Promise<ArtifactMetadata[]> {
  return fetchArtifacts(artifactsUrl(id));
}

export function isExpectedSamplesNotFound(error: unknown): error is ApiError {
  return (
    error instanceof ApiError &&
    error.status === 404 &&
    error.code === "artifact_not_found"
  );
}

export const isSampleCatalogUnavailable = isExpectedSamplesNotFound;

export function isTerminalStatus(status: ExperimentStatus): boolean {
  return TERMINAL_STATUSES.has(status);
}

export type ApiErrorPresentation = {
  backendLog: string | null;
  code: string | null;
  message: string;
};

export function apiErrorPresentation(error: unknown): ApiErrorPresentation {
  if (error instanceof ApiError) {
    const backendLog = error.details?.backend_log;
    return {
      backendLog:
        typeof backendLog === "string" && backendLog.trim().length > 0
          ? backendLog
          : null,
      code: error.code,
      message: error.message,
    };
  }
  return {
    backendLog: null,
    code: null,
    message:
      error instanceof Error
        ? error.message
        : "The control API returned an unknown error.",
  };
}

export const isTerminalExperimentStatus = isTerminalStatus;

export function statusRefreshInterval(
  experiment: ExperimentRecord | undefined,
): number {
  return experiment && ACTIVE_STATUSES.has(experiment.status)
    ? STATUS_POLL_INTERVAL_MS
    : 0;
}

export function metricsRefreshInterval(
  experiment: ExperimentRecord | undefined,
): number {
  return experiment && ACTIVE_STATUSES.has(experiment.status)
    ? METRICS_POLL_INTERVAL_MS
    : 0;
}

export function clientsRefreshInterval(
  experiment: ExperimentRecord | undefined,
): number {
  return experiment && ACTIVE_STATUSES.has(experiment.status)
    ? CLIENTS_POLL_INTERVAL_MS
    : 0;
}

export function experimentsRefreshInterval(
  experiments: readonly ExperimentRecord[] | undefined,
): number {
  return experiments?.some((experiment) =>
    ACTIVE_STATUSES.has(experiment.status),
  )
    ? STATUS_POLL_INTERVAL_MS
    : 0;
}
