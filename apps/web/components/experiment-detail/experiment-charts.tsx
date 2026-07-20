"use client";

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
import { Skeleton } from "@/components/ui/skeleton";
import {
  chartBarSeriesStyle,
  chartLineSeriesStyle,
} from "@/components/shared/chart-options";
import { useCossChartTheme } from "@/components/shared/use-coss-chart-theme";
import {
  metricChartGrid,
  MetricChartCard,
  metricRoundAxis,
} from "./metric-chart-card";
import { SecureAggregationCharts } from "./secure-aggregation-charts";
import { FlowerOrchestrationChart } from "./flower-orchestration-chart";
import {
  errorMessage,
  formatMilliseconds,
  formatPercent,
  formatScalar,
  formatSignedPercent,
} from "./formatters";
import type { RoundMetric, TimingBreakdown } from "@/lib/types";

export function MetricCards({
  aggregateOnly,
  metrics,
}: {
  aggregateOnly: boolean;
  metrics: RoundMetric[];
}) {
  const latest = metrics.at(-1);
  let bestAccuracy: number | undefined;
  for (const metric of metrics) {
    if (bestAccuracy === undefined || metric.test_accuracy > bestAccuracy) {
      bestAccuracy = metric.test_accuracy;
    }
  }

  const utilityValues = [
    { label: "Latest accuracy", value: formatPercent(latest?.test_accuracy) },
    { label: "Best accuracy", value: formatPercent(bestAccuracy) },
    { label: "Latest test loss", value: formatScalar(latest?.test_loss) },
  ];
  const observableValues = [
    {
      label: "Malicious weight mass",
      value: formatPercent(latest?.detector?.malicious_weight_mass),
    },
    {
      label: "Accepted clients",
      value: latest?.detector
        ? latest.detector.accepted_count.toLocaleString("en")
        : "—",
    },
  ];
  const secureAggregation = latest?.secure_aggregation;
  const aggregateOnlyValues = secureAggregation
    ? [
        {
          label: "SecAgg+ protocol time",
          value: formatMilliseconds(latest.timing_ms.secaggplus_protocol),
        },
        {
          label: "Payload overhead",
          value: formatSignedPercent(
            secureAggregation.communication.payload_overhead_ratio,
          ),
        },
        {
          label: "Contributing clients",
          value: `${secureAggregation.contributing_client_count}/${secureAggregation.sampled_client_count}`,
        },
      ]
    : [
        {
          label: "Protocol measurements",
          value: latest ? "Unavailable in historical record" : "—",
        },
      ];
  const values = aggregateOnly
    ? [...utilityValues, ...aggregateOnlyValues]
    : [...utilityValues, ...observableValues];

  return (
    <Card className="overflow-hidden">
      <CardHeader className="border-b bg-muted/30">
        <CardTitle render={<h2 />}>Run pulse</CardTitle>
        <CardDescription>
          Latest complete evidence, kept separate from historical best.
        </CardDescription>
        <CardAction>
          <Badge variant="outline">
            {latest ? `Round ${latest.round}` : "Waiting for round 1"}
          </Badge>
        </CardAction>
      </CardHeader>
      <CardContent className="grid gap-x-6 gap-y-5 py-5 sm:grid-cols-3 xl:grid-cols-6">
        {values.map(({ label, value }) => (
          <div className="min-w-0" key={label}>
            <p className="text-muted-foreground text-xs uppercase tracking-wide">
              {label}
            </p>
            <p className="mt-1 truncate font-mono font-semibold text-lg tabular-nums">
              {value}
            </p>
          </div>
        ))}
      </CardContent>
    </Card>
  );
}

export function ExperimentCharts({
  aggregateOnly,
  error,
  metrics,
  view = "all",
}: {
  aggregateOnly: boolean;
  error?: unknown;
  metrics: RoundMetric[] | undefined;
  view?: "all" | "overview" | "system";
}) {
  const theme = useCossChartTheme();
  const showOverview = view === "all" || view === "overview";
  const showSystem = view === "all" || view === "system";
  const skeletonCount =
    view === "all"
      ? aggregateOnly
        ? 3
        : 4
      : view === "overview"
        ? aggregateOnly
          ? 1
          : 2
        : 2;

  if (!metrics && !error) {
    return (
      <div className="grid gap-4 lg:grid-cols-2">
        {Array.from({ length: skeletonCount }, (_, index) => (
          <Skeleton className="h-[430px]" key={index} />
        ))}
      </div>
    );
  }

  if (!metrics) {
    return (
      <Card>
        <Empty>
          <EmptyHeader>
            <EmptyTitle>Metrics unavailable</EmptyTitle>
            <EmptyDescription>{errorMessage(error)}</EmptyDescription>
          </EmptyHeader>
        </Empty>
      </Card>
    );
  }

  if (metrics.length === 0) {
    return (
      <Card>
        <Empty className="py-14 md:py-14">
          <EmptyHeader>
            <EmptyTitle>No completed rounds yet</EmptyTitle>
            <EmptyDescription>
              Validated metric events will appear here once the runner completes
              its first round.
            </EmptyDescription>
          </EmptyHeader>
        </Empty>
      </Card>
    );
  }

  if (!theme) {
    return (
      <div className="grid gap-4 lg:grid-cols-2">
        {Array.from({ length: skeletonCount }, (_, index) => (
          <Skeleton className="h-[430px]" key={index} />
        ))}
      </div>
    );
  }

  const [orange, teal, cyan, amber, amberDark] = theme.series;
  const axisLine = { lineStyle: { color: theme.border } };
  const splitLine = {
    lineStyle: { color: theme.border, type: "dashed" as const },
  };
  const accuracyData = metrics.map((metric) =>
    Number((metric.test_accuracy * 100).toFixed(3)),
  );
  const lossData = metrics.map((metric) => Number(metric.test_loss.toFixed(5)));

  const accuracyLossOption = {
    animation: false,
    aria: { enabled: true },
    color: [teal, cyan],
    grid: metricChartGrid,
    legend: { data: ["Accuracy", "Test loss"], top: 4 },
    series: [
      {
        ...chartLineSeriesStyle(accuracyData),
        data: accuracyData,
        emphasis: { focus: "series" },
        name: "Accuracy",
        smooth: 0.2,
        type: "line",
        yAxisIndex: 0,
      },
      {
        ...chartLineSeriesStyle(lossData),
        data: lossData,
        emphasis: { focus: "series" },
        name: "Test loss",
        smooth: 0.2,
        type: "line",
        yAxisIndex: 1,
      },
    ],
    tooltip: { trigger: "axis" },
    textStyle: { color: theme.text },
    xAxis: metricRoundAxis(metrics, theme.border),
    yAxis: [
      {
        axisLine,
        max: 100,
        min: 0,
        name: "Accuracy (%)",
        splitLine,
        type: "value",
      },
      {
        axisLine,
        min: 0,
        name: "Test loss",
        splitLine: { show: false },
        type: "value",
      },
    ],
  };
  const maliciousWeightData = metrics.map((metric) => {
    const value = metric.detector?.malicious_weight_mass;
    return value == null ? null : Number((value * 100).toFixed(3));
  });
  const acceptedClientData = metrics.map(
    (metric) => metric.detector?.accepted_count ?? null,
  );

  const robustnessOption = {
    animation: false,
    aria: { enabled: true },
    color: [theme.destructive, teal],
    grid: metricChartGrid,
    legend: { data: ["Malicious weight", "Accepted clients"], top: 4 },
    series: [
      {
        ...chartLineSeriesStyle(maliciousWeightData),
        data: maliciousWeightData,
        name: "Malicious weight",
        type: "line",
        yAxisIndex: 0,
      },
      {
        ...chartBarSeriesStyle,
        barMaxWidth: 22,
        data: acceptedClientData,
        name: "Accepted clients",
        type: "bar",
        yAxisIndex: 1,
      },
    ],
    tooltip: { trigger: "axis" },
    textStyle: { color: theme.text },
    xAxis: metricRoundAxis(metrics, theme.border),
    yAxis: [
      {
        axisLine,
        max: 100,
        min: 0,
        name: "Weight mass (%)",
        splitLine,
        type: "value",
      },
      {
        axisLine,
        min: 0,
        minInterval: 1,
        name: "Clients",
        splitLine: { show: false },
        type: "value",
      },
    ],
  };

  type WorkflowTimingKey =
    | "model_training"
    | "attack_injection"
    | "server_validation"
    | "aggregation_wall"
    | "test_evaluation"
    | "round_wall";
  const workflowMeasurements: Array<{
    color: string;
    key: WorkflowTimingKey;
    kind: "phase" | "wall";
    name: string;
  }> = [
    {
      color: cyan,
      key: "model_training",
      kind: "phase",
      name: "Training (summed calls)",
    },
    {
      color: theme.destructive,
      key: "attack_injection",
      kind: "phase",
      name: "Attack",
    },
    {
      color: amber,
      key: "server_validation",
      kind: "phase",
      name: "Validation (summed calls)",
    },
    {
      color: teal,
      key: "aggregation_wall",
      kind: "wall",
      name: "Aggregation wall",
    },
    {
      color: orange,
      key: "test_evaluation",
      kind: "phase",
      name: "Evaluation",
    },
    {
      color: amberDark,
      key: "round_wall",
      kind: "wall",
      name: "Round wall",
    },
  ];

  const timingOption = {
    animation: false,
    aria: { enabled: true },
    color: workflowMeasurements.map((measurement) => measurement.color),
    grid: metricChartGrid,
    legend: {
      data: workflowMeasurements.map((measurement) => measurement.name),
      top: 4,
      type: "scroll",
    },
    series: workflowMeasurements.map((measurement) => {
      const data = metrics.map((metric) => {
        const value = metric.timing_ms[measurement.key];
        return value === undefined ? null : Number(value.toFixed(3));
      });
      return {
        ...(measurement.kind === "wall"
          ? chartLineSeriesStyle(data)
          : chartBarSeriesStyle),
        barMaxWidth: 24,
        data,
        emphasis: { focus: "series" },
        name: measurement.name,
        type:
          measurement.kind === "wall" ? ("line" as const) : ("bar" as const),
      };
    }),
    tooltip: { trigger: "axis" },
    textStyle: { color: theme.text },
    xAxis: metricRoundAxis(metrics, theme.border),
    yAxis: {
      axisLine,
      min: 0,
      name: "Duration (ms)",
      splitLine,
      type: "value",
    },
  };

  const bridgeMeasurements: Array<{
    key: keyof TimingBreakdown;
    kind: "leaf" | "wall";
    name: string;
  }> = [
    {
      key: "python_array_conversion",
      kind: "leaf",
      name: "Python array conversion",
    },
    {
      key: "python_input_json_serialization",
      kind: "leaf",
      name: "Input JSON serialization",
    },
    {
      key: "rust_fingerprinting",
      kind: "leaf",
      name: "Rust fingerprinting",
    },
    {
      key: "rust_scoring_weighting",
      kind: "leaf",
      name: "Rust scoring & weighting",
    },
    {
      key: "rust_aggregation",
      kind: "leaf",
      name: "Rust aggregation",
    },
    {
      key: "python_output_json_deserialization",
      kind: "leaf",
      name: "Output JSON deserialization",
    },
    {
      key: "baseline_aggregation",
      kind: "leaf",
      name: "Baseline aggregation",
    },
    {
      key: "bridge_total_wall",
      kind: "wall",
      name: "Bridge total wall",
    },
    {
      key: "baseline_total_wall",
      kind: "wall",
      name: "Baseline total wall",
    },
  ];
  const bridgeOption = {
    animation: false,
    aria: { enabled: true },
    color: [teal, orange, cyan, theme.destructive, amber],
    grid: metricChartGrid,
    legend: {
      data: bridgeMeasurements.map((measurement) => measurement.name),
      top: 4,
      type: "scroll",
    },
    series: bridgeMeasurements.map((measurement) => {
      const data = metrics.map((metric) => {
        const value = metric.timing_ms[measurement.key];
        return value === undefined ? null : Number(value.toFixed(3));
      });
      return {
        ...(measurement.kind === "wall"
          ? chartLineSeriesStyle(data)
          : chartBarSeriesStyle),
        barMaxWidth: 22,
        data,
        name: measurement.name,
        type:
          measurement.kind === "wall" ? ("line" as const) : ("bar" as const),
      };
    }),
    tooltip: { trigger: "axis" },
    textStyle: { color: theme.text },
    xAxis: metricRoundAxis(metrics, theme.border),
    yAxis: {
      axisLine,
      min: 0,
      name: "Duration (ms)",
      splitLine,
      type: "value",
    },
  };

  return (
    <div className="grid gap-4 lg:grid-cols-2">
      {metrics.length === 1 ? (
        <p className="rounded-xl border border-dashed bg-muted/40 px-4 py-3 text-muted-foreground text-sm lg:col-span-2">
          One completed round is shown as a marker. A trajectory appears after
          round 2.
        </p>
      ) : null}
      {showOverview ? (
        <>
          <MetricChartCard
            ariaLabel="Accuracy percentage and test loss by training round"
            description="Test-set utility, with separate axes for percentage accuracy and loss."
            option={accuracyLossOption}
            title="Accuracy and loss"
          />
          {aggregateOnly ? null : (
            <MetricChartCard
              ariaLabel="Malicious weight mass percentage and accepted client count by round"
              description="Research-only attack labels are used to calculate weight mass, never as detector input."
              option={robustnessOption}
              title="Robustness"
            />
          )}
        </>
      ) : null}
      {showSystem && aggregateOnly ? (
        <SecureAggregationCharts metrics={metrics} theme={theme} />
      ) : null}
      {showSystem && !aggregateOnly ? (
        <>
          <MetricChartCard
            ariaLabel="Independent workflow timing measurements in milliseconds by round"
            description="Grouped measurements are compared independently. Wall lines overlap leaf phases and must not be added to the bars."
            option={timingOption}
            title="Workflow timing"
          />
          <FlowerOrchestrationChart metrics={metrics} theme={theme} />
          <MetricChartCard
            ariaLabel="Python conversion, Rust algorithm, and bridge wall timing in milliseconds by round"
            description="Conversion and algorithm leaves remain separate. Wall lines contain their leaf work and are never stacked."
            option={bridgeOption}
            title="Bridge and algorithm timing"
          />
        </>
      ) : null}
    </div>
  );
}
