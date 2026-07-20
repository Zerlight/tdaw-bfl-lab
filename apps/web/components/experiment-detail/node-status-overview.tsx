"use client";

import {
  Activity,
  Check,
  ChevronRight,
  Clock3,
  LockKeyhole,
  Radio,
} from "lucide-react";
import { useEffect, useState } from "react";

import { Badge } from "@/components/ui/badge";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyTitle,
} from "@/components/ui/empty";
import { Skeleton } from "@/components/ui/skeleton";
import type {
  LiveExperimentSnapshot,
  LiveNodeActivity,
  LiveNodeState,
  LiveRoundState,
} from "@/lib/live-types";
import type { ExperimentStatus, NodeTiming } from "@/lib/types";
import { cn } from "@/lib/utils";
import { errorMessage, formatMilliseconds } from "./formatters";
import type { LiveConnectionState } from "./use-experiment-live-stream";

const DISPLAY_NODE_LIMIT = 10;
const MILESTONE_COUNT = 4;

const nodeStatePresentation: Record<
  LiveNodeState,
  { badge: "error" | "outline" | "secondary"; milestones: number }
> = {
  awaiting_reply: { badge: "secondary", milestones: 2 },
  reported: { badge: "outline", milestones: 3 },
  complete: { badge: "outline", milestones: 4 },
  interrupted: { badge: "error", milestones: 2 },
};

const roundStateLabel: Record<LiveRoundState, string> = {
  waiting_for_clients: "Waiting for client results",
  finalizing: "Finalizing the round",
  complete: "Round complete",
  interrupted: "Round interrupted",
};

export function NodeStatusOverview({
  configuredClientCount,
  connection,
  error,
  experimentStatus,
  snapshot,
  totalRounds,
}: {
  configuredClientCount: number;
  connection: LiveConnectionState;
  error?: unknown;
  experimentStatus: ExperimentStatus;
  snapshot: LiveExperimentSnapshot | undefined;
  totalRounds: number;
}) {
  const currentRound = snapshot?.current_round;
  const ticking =
    (experimentStatus === "queued" || experimentStatus === "running") &&
    currentRound !== null &&
    currentRound !== undefined &&
    currentRound.state !== "complete" &&
    currentRound.state !== "interrupted";
  const elapsedMs = useRoundElapsed(
    currentRound?.server_observed_elapsed_ms,
    currentRound?.updated_at_utc,
    ticking,
  );

  if (experimentStatus === "draft") return null;
  if (!snapshot && !error) return <Skeleton className="h-72" />;
  if (!snapshot) {
    return (
      <Card>
        <Empty className="py-12 md:py-12">
          <EmptyHeader>
            <EmptyTitle>Round activity unavailable</EmptyTitle>
            <EmptyDescription>{errorMessage(error)}</EmptyDescription>
          </EmptyHeader>
        </Empty>
      </Card>
    );
  }

  const connectionBadge = connectionPresentation(connection, experimentStatus);
  if (!currentRound) {
    return (
      <Card>
        <CardHeader>
          <CardTitle render={<h2 />}>Current round activity</CardTitle>
          <CardDescription>
            {experimentStatus === "queued" || experimentStatus === "running"
              ? "The run is preparing its first round. Node milestones will appear after selection."
              : "This run has no recorded round-activity snapshot."}
          </CardDescription>
          <div className="mt-2 flex flex-wrap gap-1.5">
            <Badge variant={connectionBadge.variant}>
              {connectionBadge.label}
            </Badge>
          </div>
        </CardHeader>
      </Card>
    );
  }

  if (currentRound.activity.kind === "aggregate_only") {
    return (
      <AggregateOnlyOverview
        connectionBadge={connectionBadge}
        elapsedMs={elapsedMs}
        round={currentRound.round}
        roundState={currentRound.state}
        selectedClientCount={currentRound.selected_client_count}
        totalRounds={totalRounds}
      />
    );
  }

  const nodesById = new Map(
    currentRound.activity.nodes.map((node) => [node.client_id, node]),
  );
  const clientIds = displayClientIds(
    configuredClientCount,
    currentRound.activity.nodes,
  );
  const reportedCount = currentRound.activity.nodes.filter(
    ({ state }) => state === "reported" || state === "complete",
  ).length;

  return (
    <Card className="min-w-0 overflow-hidden">
      <CardHeader className="border-b bg-muted/30">
        <CardTitle render={<h2 />}>Current round activity</CardTitle>
        <CardDescription>
          {snapshot.mode === "flower-visible"
            ? "Server-observed milestones only. Client phase timings appear after a reply and remain untrusted telemetry."
            : "Logical-client activity in the single-process reference run; these cards do not represent containers."}
        </CardDescription>
        <div className="mt-2 flex flex-wrap gap-1.5">
          <Badge variant="outline">
            Round {currentRound.round}/
            {Math.max(totalRounds, currentRound.round)}
          </Badge>
          <Badge variant={connectionBadge.variant}>
            {connection === "connected" ? (
              <Radio aria-hidden="true" />
            ) : (
              <Activity aria-hidden="true" />
            )}
            {connectionBadge.label}
          </Badge>
        </div>
      </CardHeader>
      <CardContent className="grid min-w-0 gap-5 py-5">
        <dl className="grid grid-cols-2 gap-3 text-sm sm:max-w-3xl sm:grid-cols-4">
          <SummaryValue
            label="Selected"
            value={currentRound.selected_client_count.toLocaleString("en")}
          />
          <SummaryValue
            label="Replies"
            value={`${reportedCount}/${currentRound.selected_client_count}`}
          />
          <SummaryValue
            label="Round elapsed"
            value={formatElapsedMilliseconds(elapsedMs)}
          />
          <SummaryValue
            label="Round status"
            value={roundStateLabel[currentRound.state]}
          />
        </dl>

        <p aria-live="polite" className="sr-only">
          Round {currentRound.round}: {reportedCount} of{" "}
          {currentRound.selected_client_count} client replies reported;{" "}
          {roundStateLabel[currentRound.state]}.
        </p>

        <MilestoneLegend mode={snapshot.mode} />

        <ol
          aria-label={`Logical client activity for round ${currentRound.round}`}
          className="grid min-w-0 gap-2 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-5"
        >
          {clientIds.map((clientId) => (
            <NodeTile
              clientId={clientId}
              key={clientId}
              mode={snapshot.mode}
              node={nodesById.get(clientId)}
              roundElapsedMs={elapsedMs}
            />
          ))}
        </ol>

        {configuredClientCount > DISPLAY_NODE_LIMIT ? (
          <p className="text-muted-foreground text-xs">
            Showing {clientIds.length} of {configuredClientCount} configured
            logical clients, prioritizing this round&apos;s selected clients.
          </p>
        ) : null}
      </CardContent>
    </Card>
  );
}

function AggregateOnlyOverview({
  connectionBadge,
  elapsedMs,
  round,
  roundState,
  selectedClientCount,
  totalRounds,
}: {
  connectionBadge: ReturnType<typeof connectionPresentation>;
  elapsedMs: number | undefined;
  round: number;
  roundState: LiveRoundState;
  selectedClientCount: number;
  totalRounds: number;
}) {
  return (
    <Card className="overflow-hidden">
      <CardHeader className="border-b bg-muted/30">
        <CardTitle render={<h2 />}>Current protocol activity</CardTitle>
        <CardDescription>
          Aggregate-only status for the active SecAgg+ round.
        </CardDescription>
        <div className="mt-2 flex flex-wrap gap-1.5">
          <Badge variant="outline">
            Round {round}/{Math.max(totalRounds, round)}
          </Badge>
          <Badge variant={connectionBadge.variant}>
            {connectionBadge.label}
          </Badge>
        </div>
      </CardHeader>
      <CardContent className="grid gap-4 py-5 sm:grid-cols-[minmax(0,14rem)_minmax(0,1fr)] sm:items-center">
        <dl className="grid grid-cols-3 gap-4 text-sm sm:grid-cols-1">
          <SummaryValue
            label="Selected participants"
            value={selectedClientCount.toLocaleString("en")}
          />
          <SummaryValue
            label="Overall state"
            value={roundStateLabel[roundState]}
          />
          <SummaryValue
            label="Round elapsed"
            value={formatElapsedMilliseconds(elapsedMs)}
          />
        </dl>
        <p aria-live="polite" className="sr-only">
          Round {round}: {roundStateLabel[roundState]}; {selectedClientCount}{" "}
          selected participants.
        </p>
        <div className="rounded-xl border border-dashed bg-muted/30 p-4">
          <div className="flex items-start gap-3">
            <LockKeyhole
              aria-hidden="true"
              className="mt-0.5 size-4 shrink-0 text-muted-foreground"
            />
            <p className="text-muted-foreground text-sm">
              SecAgg+ intentionally withholds participant identities, per-node
              stages, and timings. Only aggregate protocol progress is
              available.
            </p>
          </div>
        </div>
      </CardContent>
    </Card>
  );
}

function MilestoneLegend({ mode }: { mode: LiveExperimentSnapshot["mode"] }) {
  const milestones =
    mode === "flower-visible"
      ? ["Selected", "Awaiting reply", "Reply received", "Round complete"]
      : ["Selected", "Working", "Result recorded", "Round complete"];
  return (
    <div className="flex flex-col gap-2 rounded-xl border border-dashed bg-muted/20 px-3 py-2.5 text-xs sm:flex-row sm:items-center sm:justify-between">
      <ol
        aria-label="Observed node milestones"
        className="flex flex-wrap items-center gap-x-2 gap-y-1"
      >
        {milestones.map((milestone, index) => (
          <li className="flex items-center gap-2" key={milestone}>
            {index > 0 ? (
              <ChevronRight
                aria-hidden="true"
                className="size-3 text-muted-foreground"
              />
            ) : null}
            <span>{milestone}</span>
          </li>
        ))}
      </ol>
      <p className="shrink-0 text-muted-foreground">
        Observed milestones, not time or percent complete
      </p>
    </div>
  );
}

function NodeTile({
  clientId,
  mode,
  node,
  roundElapsedMs,
}: {
  clientId: string;
  mode: LiveExperimentSnapshot["mode"];
  node: LiveNodeActivity | undefined;
  roundElapsedMs: number | undefined;
}) {
  if (!node) {
    return (
      <li className="min-w-0 rounded-xl border border-dashed bg-muted/20 p-3 text-muted-foreground">
        <div className="flex items-center justify-between gap-2">
          <span className="truncate font-mono font-medium text-xs">
            {clientId}
          </span>
          <Badge size="sm" variant="outline">
            Not selected
          </Badge>
        </div>
        <p className="mt-4 text-xs">Idle this round</p>
        <MilestoneRail label="Not selected" milestones={0} />
      </li>
    );
  }

  const presentation = nodeStatePresentation[node.state];
  const stateLabel = nodeStateLabel(node.state, mode);
  const timing = node.node_timing;
  const durationLabel = timing
    ? `Client total ${formatMilliseconds(timing.phases_ms.total)}`
    : node.state === "awaiting_reply"
      ? `${mode === "flower-visible" ? "Server wait" : "Round elapsed"} ${formatElapsedMilliseconds(roundElapsedMs)}`
      : "Client timing unavailable";

  return (
    <li className="min-w-0 rounded-xl border bg-background p-3 shadow-xs/5">
      <div className="flex items-center justify-between gap-2">
        <span className="truncate font-mono font-semibold text-xs">
          {node.client_id}
        </span>
        <Badge size="sm" variant={presentation.badge}>
          {node.state === "complete" ? (
            <Check aria-hidden="true" />
          ) : node.state === "awaiting_reply" ? (
            <Clock3 aria-hidden="true" />
          ) : null}
          {stateLabel}
        </Badge>
      </div>

      <p className="mt-4 font-medium text-sm">{durationLabel}</p>
      {node.decision ? (
        <p className="mt-1 text-muted-foreground text-xs">
          Model update {node.decision}
        </p>
      ) : (
        <p className="mt-1 text-muted-foreground text-xs">
          {node.state === "awaiting_reply"
            ? mode === "flower-visible"
              ? "Current client phase is not server-observable"
              : "No finer logical-client phase is recorded yet"
            : "Awaiting the round decision"}
        </p>
      )}

      <MilestoneRail
        active={node.state === "awaiting_reply"}
        label={stateLabel}
        milestones={presentation.milestones}
      />
      {timing ? <ReportedPhases timing={timing} /> : null}
    </li>
  );
}

function MilestoneRail({
  active = false,
  label,
  milestones,
}: {
  active?: boolean;
  label: string;
  milestones: number;
}) {
  return (
    <div
      aria-label={`${label}; milestone ${milestones} of ${MILESTONE_COUNT}`}
      aria-valuemax={MILESTONE_COUNT}
      aria-valuemin={0}
      aria-valuenow={milestones}
      className="mt-3 flex gap-1"
      role="progressbar"
    >
      {Array.from({ length: MILESTONE_COUNT }, (_, index) => (
        <span
          aria-hidden="true"
          className={cn(
            "h-1.5 flex-1 rounded-full",
            index < milestones ? "bg-primary" : "bg-muted",
            active &&
              index === milestones - 1 &&
              "animate-pulse motion-reduce:animate-none",
          )}
          key={index}
        />
      ))}
    </div>
  );
}

function ReportedPhases({ timing }: { timing: NodeTiming }) {
  const phases = [
    ["Start", timing.phases_ms.startup],
    ["Train", timing.phases_ms.training],
    ["Attack", timing.phases_ms.attack_injection],
    ["Serialize", timing.phases_ms.serialization],
  ] as const;
  return (
    <dl className="mt-3 grid grid-cols-2 gap-x-3 gap-y-1 border-t pt-3 text-[11px]">
      {phases.map(([label, value]) => (
        <div className="min-w-0" key={label}>
          <dt className="truncate text-muted-foreground">{label}</dt>
          <dd className="truncate font-mono tabular-nums">
            {formatMilliseconds(value)}
          </dd>
        </div>
      ))}
    </dl>
  );
}

function SummaryValue({ label, value }: { label: string; value: string }) {
  return (
    <div className="min-w-0">
      <dt className="text-muted-foreground text-xs uppercase tracking-wide">
        {label}
      </dt>
      <dd className="mt-1 break-words font-mono font-semibold tabular-nums">
        {value}
      </dd>
    </div>
  );
}

function formatElapsedMilliseconds(value: number | null | undefined): string {
  if (value == null) return "—";
  if (value < 1_000) return formatMilliseconds(value);

  const totalSeconds = Math.floor(value / 1_000);
  if (totalSeconds < 60) return `${totalSeconds} s`;

  const totalMinutes = Math.floor(totalSeconds / 60);
  const seconds = totalSeconds % 60;
  if (totalMinutes < 60) return `${totalMinutes}m ${seconds}s`;

  const hours = Math.floor(totalMinutes / 60);
  const minutes = totalMinutes % 60;
  return `${hours}h ${minutes}m`;
}

function displayClientIds(
  configuredClientCount: number,
  nodes: LiveNodeActivity[],
): string[] {
  const configured = Array.from(
    { length: configuredClientCount },
    (_, index) => `client-${String(index).padStart(2, "0")}`,
  );
  if (configured.length === 0) {
    return nodes
      .map(({ client_id: clientId }) => clientId)
      .toSorted()
      .slice(0, DISPLAY_NODE_LIMIT);
  }
  if (configured.length <= DISPLAY_NODE_LIMIT) return configured;

  return [
    ...new Set([
      ...nodes.map(({ client_id: clientId }) => clientId).toSorted(),
      ...configured,
    ]),
  ].slice(0, DISPLAY_NODE_LIMIT);
}

function nodeStateLabel(
  state: LiveNodeState,
  mode: LiveExperimentSnapshot["mode"],
): string {
  if (state === "awaiting_reply") {
    return mode === "flower-visible" ? "Awaiting reply" : "Working";
  }
  if (state === "reported") {
    return mode === "flower-visible" ? "Reply received" : "Result recorded";
  }
  if (state === "interrupted") return "Interrupted";
  return "Complete";
}

function connectionPresentation(
  connection: LiveConnectionState,
  status: ExperimentStatus,
): { label: string; variant: "info" | "outline" | "warning" } {
  if (status !== "queued" && status !== "running") {
    return { label: "Recorded", variant: "outline" };
  }
  if (connection === "connected") {
    return { label: "Live updates", variant: "info" };
  }
  if (connection === "connecting") {
    return { label: "Connecting · polling", variant: "outline" };
  }
  return { label: "Polling fallback", variant: "warning" };
}

function useRoundElapsed(
  recordedMs: number | undefined,
  revision: string | undefined,
  ticking: boolean,
): number | undefined {
  const snapshotKey =
    recordedMs === undefined ? undefined : `${revision ?? ""}:${recordedMs}`;
  const [tick, setTick] = useState<{
    elapsedSinceSnapshotMs: number;
    snapshotKey: string | undefined;
  }>({ elapsedSinceSnapshotMs: 0, snapshotKey });
  useEffect(() => {
    if (snapshotKey === undefined || !ticking) return;

    const startedAt = performance.now();
    const interval = window.setInterval(() => {
      setTick({
        elapsedSinceSnapshotMs: performance.now() - startedAt,
        snapshotKey,
      });
    }, 500);
    return () => window.clearInterval(interval);
  }, [snapshotKey, ticking]);
  if (recordedMs === undefined) return undefined;
  const elapsedSinceSnapshotMs =
    ticking && tick.snapshotKey === snapshotKey
      ? tick.elapsedSinceSnapshotMs
      : 0;
  return recordedMs + elapsedSinceSnapshotMs;
}
