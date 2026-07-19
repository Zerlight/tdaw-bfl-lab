import type { EChartsOption } from "echarts";

import { ComparisonChart } from "@/components/compare/comparison-chart";
import { comparisonSeries } from "@/components/compare/compare-utils";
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
import type { RoundMetric } from "@/lib/types";

export function CompareAnalysis({
  leftMetrics,
  rightMetrics,
  showDetectorEvidence,
}: {
  leftMetrics: RoundMetric[];
  rightMetrics: RoundMetric[];
  showDetectorEvidence: boolean;
}) {
  if (leftMetrics.length === 0 && rightMetrics.length === 0) {
    return (
      <Empty>
        <EmptyHeader>
          <EmptyTitle>No completed rounds yet</EmptyTitle>
          <EmptyDescription>
            Curves and derived summaries appear after each run emits a complete
            round.
          </EmptyDescription>
        </EmptyHeader>
      </Empty>
    );
  }

  const accuracy = comparisonSeries(
    leftMetrics,
    rightMetrics,
    (metric) => metric.test_accuracy * 100,
  );
  const loss = comparisonSeries(
    leftMetrics,
    rightMetrics,
    (metric) => metric.test_loss,
  );
  const maliciousWeight = comparisonSeries(
    leftMetrics,
    rightMetrics,
    (metric) => metric.detector?.malicious_weight_mass ?? null,
  );
  const fpr = comparisonSeries(
    leftMetrics,
    rightMetrics,
    (metric) => metric.detector?.fpr ?? null,
  );
  const accuracyOption: EChartsOption = {
    animation: false,
    aria: { enabled: true },
    tooltip: { trigger: "axis" },
    legend: {
      bottom: 0,
      data: ["A accuracy", "B accuracy", "A loss", "B loss"],
      type: "scroll",
    },
    grid: {
      bottom: 68,
      containLabel: true,
      left: 18,
      right: 18,
      top: 20,
    },
    xAxis: { type: "category", name: "Round", data: accuracy.rounds },
    yAxis: [
      { type: "value", name: "Accuracy (%)", min: 0, max: 100 },
      { type: "value", name: "Test loss", min: 0 },
    ],
    series: [
      {
        name: "A accuracy",
        type: "line",
        showSymbol: false,
        data: accuracy.left,
      },
      {
        name: "B accuracy",
        type: "line",
        showSymbol: false,
        lineStyle: { type: "dashed" },
        data: accuracy.right,
      },
      {
        name: "A loss",
        type: "line",
        yAxisIndex: 1,
        showSymbol: false,
        data: loss.left,
      },
      {
        name: "B loss",
        type: "line",
        yAxisIndex: 1,
        showSymbol: false,
        lineStyle: { type: "dashed" },
        data: loss.right,
      },
    ],
  };
  const detectorOption: EChartsOption = {
    animation: false,
    aria: { enabled: true },
    tooltip: { trigger: "axis" },
    legend: {
      bottom: 0,
      data: ["A malicious weight", "B malicious weight", "A FPR", "B FPR"],
      type: "scroll",
    },
    grid: {
      bottom: 68,
      containLabel: true,
      left: 18,
      right: 18,
      top: 20,
    },
    xAxis: { type: "category", name: "Round", data: maliciousWeight.rounds },
    yAxis: {
      type: "value",
      name: "Rate / mass (%)",
      min: 0,
      max: 100,
      axisLabel: { formatter: "{value}%" },
    },
    series: [
      {
        name: "A malicious weight",
        type: "line",
        showSymbol: false,
        connectNulls: false,
        data: maliciousWeight.left.map((value) =>
          value == null ? null : value * 100,
        ),
      },
      {
        name: "B malicious weight",
        type: "line",
        showSymbol: false,
        connectNulls: false,
        lineStyle: { type: "dashed" },
        data: maliciousWeight.right.map((value) =>
          value == null ? null : value * 100,
        ),
      },
      {
        name: "A FPR",
        type: "line",
        showSymbol: false,
        connectNulls: false,
        data: fpr.left.map((value) => (value == null ? null : value * 100)),
      },
      {
        name: "B FPR",
        type: "line",
        showSymbol: false,
        connectNulls: false,
        lineStyle: { type: "dashed" },
        data: fpr.right.map((value) => (value == null ? null : value * 100)),
      },
    ],
  };

  return (
    <div className="grid min-w-0 gap-4 xl:grid-cols-2">
      <Card className="min-w-0">
        <CardHeader>
          <CardTitle render={<h2 />}>Accuracy &amp; loss</CardTitle>
          <CardDescription>
            Aligned by one-based training round.
          </CardDescription>
        </CardHeader>
        <CardContent>
          <ComparisonChart
            label="Aligned accuracy and test loss by round"
            option={accuracyOption}
          />
        </CardContent>
      </Card>
      {showDetectorEvidence ? (
        <Card className="min-w-0">
          <CardHeader>
            <CardTitle render={<h2 />}>Detector evidence</CardTitle>
            <CardDescription>
              Unavailable weight-based values remain gaps, never zeros.
            </CardDescription>
          </CardHeader>
          <CardContent>
            <ComparisonChart
              label="Detector false-positive rate and malicious weight mass by round"
              option={detectorOption}
            />
          </CardContent>
        </Card>
      ) : null}
    </div>
  );
}
