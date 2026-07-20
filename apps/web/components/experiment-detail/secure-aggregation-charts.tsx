import type { useCossChartTheme } from "@/components/shared/use-coss-chart-theme";
import {
  chartBarSeriesStyle,
  chartLineSeriesStyle,
} from "@/components/shared/chart-options";
import { Card } from "@/components/ui/card";
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyTitle,
} from "@/components/ui/empty";
import type { RoundMetric } from "@/lib/types";
import {
  metricChartGrid,
  MetricChartCard,
  metricRoundAxis,
} from "./metric-chart-card";

type ChartTheme = NonNullable<ReturnType<typeof useCossChartTheme>>;

export function SecureAggregationCharts({
  metrics,
  theme,
}: {
  metrics: RoundMetric[];
  theme: ChartTheme;
}) {
  const [orange, teal, cyan, amber, amberDark] = theme.series;
  const axisLine = { lineStyle: { color: theme.border } };
  const splitLine = {
    lineStyle: { color: theme.border, type: "dashed" as const },
  };
  const protocolMeasurements = [
    { key: "secaggplus_setup", name: "Setup" },
    { key: "secaggplus_share_keys", name: "Share keys" },
    {
      key: "secaggplus_collect_masked_vectors",
      name: "Train, mask & collect",
    },
    { key: "secaggplus_unmask", name: "Unmask" },
    { key: "secaggplus_protocol", name: "Protocol wall" },
  ] as const;
  const protocolTimingOption = {
    animation: false,
    aria: { enabled: true },
    color: [teal, cyan, amber, orange, amberDark],
    grid: metricChartGrid,
    legend: {
      data: protocolMeasurements.map((measurement) => measurement.name),
      top: 4,
      type: "scroll" as const,
    },
    series: protocolMeasurements.map((measurement) => {
      const data = metrics.map((metric) => {
        const value = metric.timing_ms[measurement.key];
        return value === undefined ? null : Number(value.toFixed(3));
      });
      const isProtocolWall = measurement.key === "secaggplus_protocol";
      return {
        ...(isProtocolWall ? chartLineSeriesStyle(data) : chartBarSeriesStyle),
        barMaxWidth: 24,
        data,
        name: measurement.name,
        type: isProtocolWall ? ("line" as const) : ("bar" as const),
      };
    }),
    textStyle: { color: theme.text },
    tooltip: { trigger: "axis" },
    xAxis: metricRoundAxis(metrics, theme.border),
    yAxis: {
      axisLine,
      min: 0,
      name: "Duration (ms)",
      splitLine,
      type: "value" as const,
    },
  };
  const communicationMeasurements = [
    {
      key: "baseline_model_payload_bytes",
      name: "Plain-model baseline",
    },
    { key: "protocol_payload_bytes_sent", name: "Protocol sent" },
    { key: "protocol_payload_bytes_received", name: "Protocol received" },
    { key: "payload_overhead_bytes", name: "Payload overhead" },
  ] as const;
  const communicationOption = {
    animation: false,
    aria: { enabled: true },
    color: [teal, cyan, orange, theme.destructive],
    grid: metricChartGrid,
    legend: {
      data: communicationMeasurements.map((measurement) => measurement.name),
      top: 4,
      type: "scroll" as const,
    },
    series: communicationMeasurements.map((measurement) => ({
      ...chartBarSeriesStyle,
      barMaxWidth: 24,
      data: metrics.map(
        (metric) =>
          metric.secure_aggregation?.communication[measurement.key] ?? null,
      ),
      name: measurement.name,
      type: "bar" as const,
    })),
    textStyle: { color: theme.text },
    tooltip: { trigger: "axis" },
    xAxis: metricRoundAxis(metrics, theme.border),
    yAxis: {
      axisLine,
      name: "Payload (bytes)",
      splitLine,
      type: "value" as const,
    },
  };

  if (!metrics.some((metric) => metric.secure_aggregation !== undefined)) {
    return (
      <Card>
        <Empty className="py-14 md:py-14">
          <EmptyHeader>
            <EmptyTitle>Protocol measurements unavailable</EmptyTitle>
            <EmptyDescription>
              This historical aggregate-only record predates the SecAgg+ timing
              and Flower record-byte fields. No values are inferred.
            </EmptyDescription>
          </EmptyHeader>
        </Empty>
      </Card>
    );
  }

  return (
    <>
      <MetricChartCard
        ariaLabel="SecAgg+ protocol stage and total wall timings in milliseconds by round"
        description="Protocol wall time contains the aggregate stages. SecAgg+ cannot expose per-client training, masking, or transfer splits at this aggregate-only boundary."
        option={protocolTimingOption}
        title="SecAgg+ protocol timing"
      />
      <MetricChartCard
        ariaLabel="Measured Flower record payload bytes for SecAgg+ by round"
        description="Flower record-count bytes only. Transport framing is excluded, so these values are protocol payload estimates rather than network-byte measurements."
        option={communicationOption}
        title="SecAgg+ communication"
      />
    </>
  );
}
