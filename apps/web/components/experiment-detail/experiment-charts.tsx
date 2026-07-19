"use client";

import dynamic from "next/dynamic";
import type { ComponentProps } from "react";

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
import { useCossChartTheme } from "@/components/shared/use-coss-chart-theme";
import { errorMessage, formatPercent, formatScalar } from "./formatters";
import type { RoundMetric, TimingBreakdown } from "@/lib/types";

const ReactECharts = dynamic(() => import("echarts-for-react"), { ssr: false });

const chartGrid = {
  bottom: 54,
  containLabel: true,
  left: 18,
  right: 24,
  top: 50,
};

function roundAxis(metrics: RoundMetric[], border: string) {
  return {
    axisLine: { lineStyle: { color: border } },
    axisTick: { alignWithLabel: true },
    data: metrics.map((metric) => metric.round),
    name: "Round",
    nameGap: 28,
    type: "category" as const,
  };
}

function ChartCard({
  ariaLabel,
  description,
  option,
  title,
}: {
  ariaLabel: string;
  description: string;
  option: ComponentProps<typeof ReactECharts>["option"];
  title: string;
}) {
  return (
    <Card>
      <CardHeader>
        <CardTitle render={<h2 />}>{title}</CardTitle>
        <CardDescription>{description}</CardDescription>
      </CardHeader>
      <CardContent>
        <div aria-label={ariaLabel} role="group">
          <ReactECharts
            lazyUpdate
            notMerge
            option={option}
            style={{ height: 330 }}
          />
        </div>
      </CardContent>
    </Card>
  );
}

export function MetricCards({ metrics }: { metrics: RoundMetric[] }) {
  const latest = metrics.at(-1);
  let bestAccuracy: number | undefined;
  for (const metric of metrics) {
    if (bestAccuracy === undefined || metric.test_accuracy > bestAccuracy) {
      bestAccuracy = metric.test_accuracy;
    }
  }

  const values = [
    { label: "Latest accuracy", value: formatPercent(latest?.test_accuracy) },
    { label: "Best accuracy", value: formatPercent(bestAccuracy) },
    { label: "Latest test loss", value: formatScalar(latest?.test_loss) },
    {
      label: "Malicious weight mass",
      value: formatPercent(latest?.detector.malicious_weight_mass),
    },
    {
      label: "Accepted clients",
      value: latest ? latest.detector.accepted_count.toLocaleString("en") : "—",
    },
  ];

  return (
    <div className="grid gap-4 sm:grid-cols-2 xl:grid-cols-5">
      {values.map(({ label, value }) => (
        <Card key={label}>
          <CardHeader>
            <CardDescription>{label}</CardDescription>
            <CardTitle>{value}</CardTitle>
          </CardHeader>
        </Card>
      ))}
    </div>
  );
}

export function ExperimentCharts({
  error,
  metrics,
}: {
  error?: unknown;
  metrics: RoundMetric[] | undefined;
}) {
  const theme = useCossChartTheme();

  if (!metrics && !error) {
    return (
      <div className="grid gap-4 lg:grid-cols-2">
        {Array.from({ length: 3 }, (_, index) => (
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
        {Array.from({ length: 4 }, (_, index) => (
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

  const accuracyLossOption = {
    animation: false,
    aria: { enabled: true },
    color: [teal, cyan],
    grid: chartGrid,
    legend: { data: ["Accuracy", "Test loss"], top: 4 },
    series: [
      {
        data: metrics.map((metric) =>
          Number((metric.test_accuracy * 100).toFixed(3)),
        ),
        emphasis: { focus: "series" },
        name: "Accuracy",
        showSymbol: metrics.length < 15,
        smooth: 0.2,
        type: "line",
        yAxisIndex: 0,
      },
      {
        data: metrics.map((metric) => Number(metric.test_loss.toFixed(5))),
        emphasis: { focus: "series" },
        name: "Test loss",
        showSymbol: metrics.length < 15,
        smooth: 0.2,
        type: "line",
        yAxisIndex: 1,
      },
    ],
    tooltip: { trigger: "axis" },
    textStyle: { color: theme.text },
    xAxis: roundAxis(metrics, theme.border),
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

  const robustnessOption = {
    animation: false,
    aria: { enabled: true },
    color: [theme.destructive, teal],
    grid: chartGrid,
    legend: { data: ["Malicious weight", "Accepted clients"], top: 4 },
    series: [
      {
        data: metrics.map((metric) => {
          const value = metric.detector.malicious_weight_mass;
          return value == null ? null : Number((value * 100).toFixed(3));
        }),
        name: "Malicious weight",
        showSymbol: metrics.length < 15,
        type: "line",
        yAxisIndex: 0,
      },
      {
        barMaxWidth: 22,
        data: metrics.map((metric) => metric.detector.accepted_count),
        name: "Accepted clients",
        type: "bar",
        yAxisIndex: 1,
      },
    ],
    tooltip: { trigger: "axis" },
    textStyle: { color: theme.text },
    xAxis: roundAxis(metrics, theme.border),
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
    grid: chartGrid,
    legend: {
      data: workflowMeasurements.map((measurement) => measurement.name),
      top: 4,
      type: "scroll",
    },
    series: workflowMeasurements.map((measurement) => ({
      barMaxWidth: 24,
      data: metrics.map((metric) =>
        Number(metric.timing_ms[measurement.key].toFixed(3)),
      ),
      emphasis: { focus: "series" },
      name: measurement.name,
      showSymbol: false,
      type: measurement.kind === "wall" ? ("line" as const) : ("bar" as const),
    })),
    tooltip: { trigger: "axis" },
    textStyle: { color: theme.text },
    xAxis: roundAxis(metrics, theme.border),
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
    grid: chartGrid,
    legend: {
      data: bridgeMeasurements.map((measurement) => measurement.name),
      top: 4,
      type: "scroll",
    },
    series: bridgeMeasurements.map((measurement) => ({
      barMaxWidth: 22,
      connectNulls: false,
      data: metrics.map((metric) => {
        const value = metric.timing_ms[measurement.key];
        return value === undefined ? null : Number(value.toFixed(3));
      }),
      name: measurement.name,
      showSymbol: false,
      type: measurement.kind === "wall" ? ("line" as const) : ("bar" as const),
    })),
    tooltip: { trigger: "axis" },
    textStyle: { color: theme.text },
    xAxis: roundAxis(metrics, theme.border),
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
      <ChartCard
        ariaLabel="Accuracy percentage and test loss by training round"
        description="Test-set utility, with separate axes for percentage accuracy and loss."
        option={accuracyLossOption}
        title="Accuracy and loss"
      />
      <ChartCard
        ariaLabel="Malicious weight mass percentage and accepted client count by round"
        description="Research-only attack labels are used to calculate weight mass, never as detector input."
        option={robustnessOption}
        title="Robustness"
      />
      <ChartCard
        ariaLabel="Independent workflow timing measurements in milliseconds by round"
        description="Grouped measurements are compared independently. Wall lines overlap leaf phases and must not be added to the bars."
        option={timingOption}
        title="Workflow timing"
      />
      <ChartCard
        ariaLabel="Python conversion, Rust algorithm, and bridge wall timing in milliseconds by round"
        description="Conversion and algorithm leaves remain separate. Wall lines contain their leaf work and are never stacked."
        option={bridgeOption}
        title="Bridge and algorithm timing"
      />
    </div>
  );
}
