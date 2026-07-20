import type { EChartsOption } from "echarts";

import { ComparisonChart } from "@/components/compare/comparison-chart";
import { comparisonSeries } from "@/components/compare/compare-utils";
import { chartLineSeriesStyle } from "@/components/shared/chart-options";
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

const comparisonGrid = {
  bottom: 76,
  containLabel: true,
  left: 24,
  right: 30,
  top: 44,
};

function comparisonRoundAxis(rounds: number[]) {
  return {
    axisLabel: { hideOverlap: true },
    data: rounds,
    name: "Round",
    nameGap: 32,
    nameLocation: "middle" as const,
    type: "category" as const,
  };
}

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
  const maliciousWeightLeft = maliciousWeight.left.map((value) =>
    value == null ? null : value * 100,
  );
  const maliciousWeightRight = maliciousWeight.right.map((value) =>
    value == null ? null : value * 100,
  );
  const fprLeft = fpr.left.map((value) => (value == null ? null : value * 100));
  const fprRight = fpr.right.map((value) =>
    value == null ? null : value * 100,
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
    grid: comparisonGrid,
    xAxis: comparisonRoundAxis(accuracy.rounds),
    yAxis: [
      { type: "value", name: "Accuracy (%)", min: 0, max: 100 },
      { type: "value", name: "Test loss", min: 0 },
    ],
    series: [
      {
        ...chartLineSeriesStyle(accuracy.left),
        name: "A accuracy",
        type: "line",
        data: accuracy.left,
      },
      {
        ...chartLineSeriesStyle(accuracy.right, "dashed"),
        name: "B accuracy",
        type: "line",
        data: accuracy.right,
      },
      {
        ...chartLineSeriesStyle(loss.left),
        name: "A loss",
        type: "line",
        yAxisIndex: 1,
        data: loss.left,
      },
      {
        ...chartLineSeriesStyle(loss.right, "dashed"),
        name: "B loss",
        type: "line",
        yAxisIndex: 1,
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
    grid: comparisonGrid,
    xAxis: comparisonRoundAxis(maliciousWeight.rounds),
    yAxis: {
      type: "value",
      name: "Rate / mass (%)",
      min: 0,
      max: 100,
      axisLabel: { formatter: "{value}%" },
    },
    series: [
      {
        ...chartLineSeriesStyle(maliciousWeightLeft),
        name: "A malicious weight",
        type: "line",
        data: maliciousWeightLeft,
      },
      {
        ...chartLineSeriesStyle(maliciousWeightRight, "dashed"),
        name: "B malicious weight",
        type: "line",
        data: maliciousWeightRight,
      },
      {
        ...chartLineSeriesStyle(fprLeft),
        name: "A FPR",
        type: "line",
        data: fprLeft,
      },
      {
        ...chartLineSeriesStyle(fprRight, "dashed"),
        name: "B FPR",
        type: "line",
        data: fprRight,
      },
    ],
  };

  return (
    <div className="grid min-w-0 gap-4 xl:grid-cols-2">
      {accuracy.rounds.length === 1 ? (
        <p className="rounded-xl border border-dashed bg-muted/40 px-4 py-3 text-muted-foreground text-sm xl:col-span-2">
          Each run has one aligned round, so values are shown as markers. A
          trajectory appears when a second aligned round is available.
        </p>
      ) : null}
      <Card className="min-w-0">
        <CardHeader>
          <CardTitle render={<h2 />}>Accuracy &amp; loss</CardTitle>
          <CardDescription>
            Aligned by one-based training round.
          </CardDescription>
        </CardHeader>
        <CardContent className="min-w-0">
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
          <CardContent className="min-w-0">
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
