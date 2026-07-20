"use client";

import { useMemo } from "react";

import {
  Card,
  CardAction,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Badge } from "@/components/ui/badge";
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyTitle,
} from "@/components/ui/empty";
import { chartBarSeriesStyle } from "@/components/shared/chart-options";
import { ResponsiveEChart } from "@/components/shared/responsive-echart";
import { useCossChartTheme } from "@/components/shared/use-coss-chart-theme";
import { Skeleton } from "@/components/ui/skeleton";
import type { ClientDecision, NodeTiming } from "@/lib/types";
import { formatMilliseconds } from "./formatters";

const phaseDefinitions = [
  { key: "startup", name: "Startup & data prep" },
  { key: "training", name: "Training" },
  { key: "attack_injection", name: "Attack injection" },
  { key: "serialization", name: "Serialization" },
] as const satisfies ReadonlyArray<{
  key: keyof Omit<NodeTiming["phases_ms"], "total">;
  name: string;
}>;

type MeasuredClient = {
  clientId: string;
  phases: NodeTiming["phases_ms"];
};

function measuredClients(clients: ClientDecision[]): MeasuredClient[] {
  return clients
    .flatMap((client) =>
      client.node_timing
        ? [{ clientId: client.client_id, phases: client.node_timing.phases_ms }]
        : [],
    )
    .toSorted((left, right) => right.phases.total - left.phases.total);
}

function median(values: number[]): number {
  const sorted = values.toSorted((left, right) => left - right);
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 0
    ? (sorted[middle - 1] + sorted[middle]) / 2
    : sorted[middle];
}

export function NodeTimingChart({
  clients,
  flowerRoundObserved,
  round,
}: {
  clients: ClientDecision[] | undefined;
  flowerRoundObserved: boolean;
  round: number;
}) {
  const theme = useCossChartTheme();
  const measured = useMemo(
    () => (clients ? measuredClients(clients) : []),
    [clients],
  );

  if (!clients) return null;
  if (measured.length === 0) {
    if (!flowerRoundObserved) return null;
    return (
      <Card>
        <Empty className="py-12 md:py-12">
          <EmptyHeader>
            <EmptyTitle>Historical node timing unavailable</EmptyTitle>
            <EmptyDescription>
              This Flower round has a server-observed wall but predates
              client-reported phase telemetry. No per-node timings are inferred.
            </EmptyDescription>
          </EmptyHeader>
        </Empty>
      </Card>
    );
  }
  if (!theme) return <Skeleton className="h-[420px]" />;

  const totals = measured.map((client) => client.phases.total);
  const slowest = measured[0];
  const colors = theme.series.slice(0, phaseDefinitions.length);
  const axisLine = { lineStyle: { color: theme.border } };
  const option = {
    animation: false,
    aria: { enabled: true },
    color: colors,
    grid: {
      bottom: 54,
      containLabel: true,
      left: 20,
      right: 32,
      top: 54,
    },
    legend: {
      data: [...phaseDefinitions.map((phase) => phase.name), "Client total"],
      top: 4,
      type: "scroll" as const,
    },
    series: [
      ...phaseDefinitions.map((phase) => ({
        ...chartBarSeriesStyle,
        barMaxWidth: 22,
        data: measured.map((client) =>
          Number(client.phases[phase.key].toFixed(3)),
        ),
        emphasis: { focus: "series" as const },
        name: phase.name,
        stack: "client-phases",
        type: "bar" as const,
      })),
      {
        data: measured.map((client) => [
          Number(client.phases.total.toFixed(3)),
          client.clientId,
        ]),
        itemStyle: { color: theme.text },
        name: "Client total",
        symbol: "diamond",
        symbolSize: 10,
        type: "scatter" as const,
        z: 4,
      },
    ],
    textStyle: { color: theme.text },
    tooltip: { trigger: "axis" },
    xAxis: {
      axisLine,
      min: 0,
      name: "Duration (ms)",
      nameGap: 30,
      nameLocation: "middle" as const,
      splitLine: {
        lineStyle: { color: theme.border, type: "dashed" as const },
      },
      type: "value" as const,
    },
    yAxis: {
      axisLine,
      data: measured.map((client) => client.clientId),
      inverse: true,
      type: "category" as const,
    },
  };

  return (
    <Card className="min-w-0">
      <CardHeader>
        <CardTitle render={<h3 />}>Node phase timing</CardTitle>
        <CardDescription>
          Round {round} client-reported operational telemetry. These values are
          untrusted and never detector input; total diamonds overlap the leaf
          phases and are not added to the stack.
        </CardDescription>
        <CardAction>
          <Badge variant="outline">
            {measured.length}/{clients?.length ?? measured.length} reported
          </Badge>
        </CardAction>
      </CardHeader>
      <CardContent className="grid min-w-0 gap-5">
        <dl className="grid gap-4 text-sm sm:grid-cols-2">
          <div>
            <dt className="text-muted-foreground">Median client total</dt>
            <dd className="mt-1 font-mono font-medium tabular-nums">
              {formatMilliseconds(median(totals))}
            </dd>
          </div>
          <div>
            <dt className="text-muted-foreground">Slowest reported client</dt>
            <dd className="mt-1 font-mono font-medium tabular-nums">
              {slowest.clientId} · {formatMilliseconds(slowest.phases.total)}
            </dd>
          </div>
        </dl>
        <div
          aria-label={`Client-reported startup, training, attack injection, serialization, and total timings for round ${round}`}
          className="min-w-0"
          role="group"
        >
          <ResponsiveEChart
            height={Math.max(330, measured.length * 34 + 120)}
            option={option}
          />
        </div>
      </CardContent>
    </Card>
  );
}
