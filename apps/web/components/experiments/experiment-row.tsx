"use client";

import {
  Activity,
  ArrowRight,
  CheckCircle2,
  CircleStop,
  Clock3,
  FilePenLine,
  Play,
  Square,
  TriangleAlert,
  type LucideIcon,
} from "lucide-react";
import Link from "next/link";
import { useEffect, useRef, useState } from "react";
import useSWR from "swr";

import { experimentStatusPresentation } from "@/components/shared/experiment-status";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Skeleton } from "@/components/ui/skeleton";
import { TableCell, TableRow } from "@/components/ui/table";
import { fetchMetrics, metricsRefreshInterval, metricsUrl } from "@/lib/api";
import {
  currentExperimentConfig,
  type ExperimentRecord,
  type ExperimentStatus,
  type RoundMetric,
} from "@/lib/types";

type LifecycleAction = "start" | "stop";

const STATUS_ICONS: Record<ExperimentStatus, LucideIcon> = {
  completed: CheckCircle2,
  draft: FilePenLine,
  failed: TriangleAlert,
  queued: Clock3,
  running: Activity,
  stopped: CircleStop,
};

const ACTIVE_STATUSES = new Set<ExperimentStatus>(["queued", "running"]);

const percentFormatter = new Intl.NumberFormat("en", {
  maximumFractionDigits: 1,
  minimumFractionDigits: 1,
  style: "percent",
});

const dateFormatter = new Intl.DateTimeFormat("en", {
  dateStyle: "medium",
  timeStyle: "short",
});

export function isActiveExperiment(status: ExperimentStatus) {
  return ACTIVE_STATUSES.has(status);
}

export function ExperimentRow({
  canStart,
  experiment,
  isSelected,
  onLifecycleAction,
  onToggleCompare,
  pendingAction,
  selectionDisabled,
  startBlockReason,
}: {
  canStart: boolean;
  experiment: ExperimentRecord;
  isSelected: boolean;
  onLifecycleAction: (
    experiment: ExperimentRecord,
    action: LifecycleAction,
  ) => Promise<void>;
  onToggleCompare: (id: string, checked: boolean) => void;
  pendingAction: string | null;
  selectionDisabled: boolean;
  startBlockReason: string;
}) {
  const failure = experiment.failure;
  const startReasonId = `start-${experiment.id}-reason`;

  return (
    <TableRow>
      <TableCell>
        <Checkbox
          aria-label={`Compare ${experiment.name}`}
          checked={isSelected}
          disabled={selectionDisabled}
          onCheckedChange={(checked) => onToggleCompare(experiment.id, checked)}
        />
      </TableCell>
      <TableCell>
        <Link
          className="block rounded-sm outline-none focus-visible:ring-2 focus-visible:ring-ring"
          href={`/experiments/${experiment.id}`}
        >
          <span className="block max-w-72 truncate font-medium">
            {experiment.name}
          </span>
          <span className="mt-1 block text-muted-foreground text-xs">
            {formatDate(experiment.created_at_utc)}
          </span>
        </Link>
      </TableCell>
      <TableCell>
        <ExperimentStatusBadge status={experiment.status} />
        {failure ? (
          <div className="mt-1.5 max-w-64 text-xs">
            <p className="line-clamp-2 font-medium" title={failure.message}>
              {failure.message}
            </p>
            <p className="mt-1 font-mono text-muted-foreground">
              {failure.code}
            </p>
          </div>
        ) : experiment.status === "draft" && !canStart ? (
          <p
            className="mt-1.5 max-w-40 truncate text-muted-foreground text-xs"
            id={startReasonId}
            title={startBlockReason}
          >
            Start unavailable: {startBlockReason}
          </p>
        ) : null}
      </TableCell>
      <TableCell className="text-muted-foreground">
        {experimentMode(experiment)}
      </TableCell>
      <MetricCells experiment={experiment} />
      <TableCell>
        <div className="flex justify-end gap-1">
          {experiment.status === "draft" ? (
            <Button
              aria-describedby={!canStart ? startReasonId : undefined}
              aria-label={`Start ${experiment.name}`}
              disabled={pendingAction !== null || !canStart}
              loading={pendingAction === `start:${experiment.id}`}
              onClick={() => void onLifecycleAction(experiment, "start")}
              size="xs"
              variant="outline"
            >
              <Play aria-hidden="true" data-icon="inline-start" />
              Start
            </Button>
          ) : null}
          {isActiveExperiment(experiment.status) ? (
            <Button
              aria-label={`Stop ${experiment.name}`}
              disabled={pendingAction !== null}
              loading={pendingAction === `stop:${experiment.id}`}
              onClick={() => void onLifecycleAction(experiment, "stop")}
              size="xs"
              variant="destructive-outline"
            >
              <Square aria-hidden="true" data-icon="inline-start" />
              Stop
            </Button>
          ) : null}
          <Button
            aria-label={`Open ${experiment.name}`}
            render={<Link href={`/experiments/${experiment.id}`} />}
            size="xs"
            variant="ghost"
          >
            <ArrowRight aria-hidden="true" data-icon="inline-end" />
            Details
          </Button>
        </div>
      </TableCell>
    </TableRow>
  );
}

function MetricCells({ experiment }: { experiment: ExperimentRecord }) {
  const active = isActiveExperiment(experiment.status);
  const [finalRefreshError, setFinalRefreshError] = useState<Error>();
  const { data, error, isLoading, mutate } = useSWR(
    metricsUrl(experiment.id, { limit: 500 }),
    fetchMetrics,
    {
      errorRetryCount: 3,
      errorRetryInterval: 2_000,
      keepPreviousData: true,
      onSuccess: () => setFinalRefreshError(undefined),
      refreshInterval: active ? metricsRefreshInterval(experiment) : 0,
    },
  );
  const wasActive = useRef(active);
  useEffect(() => {
    if (wasActive.current && !active) {
      void mutate().catch((caught) => {
        setFinalRefreshError(
          caught instanceof Error
            ? caught
            : new Error("The final metrics refresh failed"),
        );
      });
    }
    wasActive.current = active;
  }, [active, mutate]);

  if (isLoading && !data) {
    return (
      <>
        <TableCell>
          <Skeleton className="ms-auto h-4 w-14" />
        </TableCell>
        <TableCell>
          <Skeleton className="h-4 w-16" />
        </TableCell>
        <TableCell>
          <Skeleton className="ms-auto h-4 w-14" />
        </TableCell>
      </>
    );
  }

  if ((error || finalRefreshError) && !data) {
    return (
      <TableCell className="text-muted-foreground text-xs" colSpan={3}>
        Round metrics unavailable
      </TableCell>
    );
  }

  const latest = latestMetric(data);
  const refreshError = (error ?? finalRefreshError) as Error | undefined;

  return (
    <>
      <TableCell className="text-end font-mono tabular-nums">
        {latest ? percentFormatter.format(latest.test_accuracy) : "—"}
      </TableCell>
      <TableCell
        className="font-mono text-muted-foreground tabular-nums"
        title={
          refreshError
            ? `Showing cached metrics while refresh retries: ${refreshError.message}`
            : undefined
        }
      >
        <span className="inline-flex items-center gap-1.5">
          {latest ? `Round ${latest.round}` : "No rounds yet"}
          {refreshError ? (
            <TriangleAlert
              aria-label="Round metrics may be stale"
              className="size-3.5 text-warning"
            />
          ) : null}
        </span>
      </TableCell>
      <TableCell className="text-end font-mono text-muted-foreground tabular-nums">
        {latest ? formatRoundWall(latest.timing_ms.round_wall) : "—"}
      </TableCell>
    </>
  );
}

function ExperimentStatusBadge({ status }: { status: ExperimentStatus }) {
  const presentation = experimentStatusPresentation[status];
  const Icon = STATUS_ICONS[status];

  return (
    <Badge variant={presentation.variant}>
      <Icon
        aria-hidden="true"
        className={
          status === "running"
            ? "animate-pulse motion-reduce:animate-none"
            : undefined
        }
      />
      {presentation.label}
    </Badge>
  );
}

function latestMetric(metrics: RoundMetric[] | undefined) {
  if (!metrics?.length) {
    return undefined;
  }
  return metrics[metrics.length - 1];
}

function formatDate(value: string) {
  const date = new Date(value);
  return Number.isNaN(date.valueOf()) ? value : dateFormatter.format(date);
}

function formatRoundWall(value: number) {
  if (value < 1_000) {
    return `${Math.round(value)} ms`;
  }
  return `${(value / 1_000).toFixed(2)} s`;
}

function experimentMode(experiment: ExperimentRecord) {
  const mode = currentExperimentConfig(experiment)?.execution.mode;
  if (mode === "local-research") {
    return "Local research";
  }
  if (mode === "flower-visible") {
    return "Flower visible";
  }
  if (mode === "flower-secaggplus") {
    return "Flower SecAgg+";
  }
  return "Unsupported config";
}
