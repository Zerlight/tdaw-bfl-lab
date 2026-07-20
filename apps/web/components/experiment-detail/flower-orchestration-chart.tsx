import {
  chartBarSeriesStyle,
  chartLineSeriesStyle,
} from "@/components/shared/chart-options";
import type { useCossChartTheme } from "@/components/shared/use-coss-chart-theme";
import type { RoundMetric, TimingBreakdown } from "@/lib/types";
import {
  metricChartGrid,
  MetricChartCard,
  metricRoundAxis,
} from "./metric-chart-card";

type ChartTheme = NonNullable<ReturnType<typeof useCossChartTheme>>;

const measurements = [
  {
    key: "flower_transport_and_scheduling_residual",
    kind: "residual",
    name: "Estimated orchestration residual",
  },
  {
    key: "flower_client_total_max",
    kind: "wall",
    name: "Max client-reported total",
  },
  {
    key: "flower_round_through_aggregation",
    kind: "wall",
    name: "Flower round through aggregation",
  },
] as const satisfies ReadonlyArray<{
  key: keyof TimingBreakdown;
  kind: "residual" | "wall";
  name: string;
}>;

export function FlowerOrchestrationChart({
  metrics,
  theme,
}: {
  metrics: RoundMetric[];
  theme: ChartTheme;
}) {
  const available = metrics.some((metric) =>
    measurements.some(
      (measurement) => metric.timing_ms[measurement.key] !== undefined,
    ),
  );
  if (!available) return null;

  const axisLine = { lineStyle: { color: theme.border } };
  const series = measurements.map((measurement, index) => {
    const data = metrics.map((metric) => {
      const value = metric.timing_ms[measurement.key];
      return value === undefined ? null : Number(value.toFixed(3));
    });
    const wall = measurement.kind === "wall";
    return {
      ...(wall
        ? chartLineSeriesStyle(data, index === 2 ? "dashed" : "solid")
        : chartBarSeriesStyle),
      barMaxWidth: 24,
      data,
      emphasis: { focus: "series" as const },
      name: measurement.name,
      type: wall ? ("line" as const) : ("bar" as const),
    };
  });
  const option = {
    animation: false,
    aria: { enabled: true },
    color: theme.series.slice(0, measurements.length),
    grid: metricChartGrid,
    legend: {
      data: measurements.map((measurement) => measurement.name),
      top: 4,
      type: "scroll" as const,
    },
    series,
    textStyle: { color: theme.text },
    tooltip: { trigger: "axis" },
    xAxis: metricRoundAxis(metrics, theme.border),
    yAxis: {
      axisLine,
      min: 0,
      name: "Duration (ms)",
      splitLine: {
        lineStyle: { color: theme.border, type: "dashed" as const },
      },
      type: "value" as const,
    },
  };

  return (
    <MetricChartCard
      ariaLabel="Flower client activity, orchestration residual, and round-through-aggregation wall timing in milliseconds by round"
      description="Wall lines overlap client work. The residual is a server-derived estimate that subtracts the maximum untrusted client-reported total plus server validation and aggregation from the server-observed round wall. It combines dispatch, queueing, SuperExec scheduling, transport, reply collection, and decoding, so it is not pure network latency."
      option={option}
      title="Flower orchestration timing"
    />
  );
}
