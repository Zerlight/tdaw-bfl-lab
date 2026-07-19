import { Badge } from "@/components/ui/badge";
import {
  Card,
  CardAction,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import {
  average,
  formatBytes,
  formatMilliseconds,
  formatNumber,
  formatPercent,
  formatSignedPercent,
  runLabel,
  statusVariant,
  sum,
} from "@/components/compare/compare-utils";
import {
  currentExperimentConfig,
  type ExperimentRecord,
  type RoundMetric,
} from "@/lib/types";

export function CompareSummary({
  left,
  leftMetrics,
  right,
  rightMetrics,
  showDetectorEvidence,
}: {
  left: ExperimentRecord;
  leftMetrics: RoundMetric[];
  right: ExperimentRecord;
  rightMetrics: RoundMetric[];
  showDetectorEvidence: boolean;
}) {
  const leftLatest = leftMetrics.at(-1);
  const rightLatest = rightMetrics.at(-1);
  const leftBest = leftMetrics.length
    ? Math.max(...leftMetrics.map((metric) => metric.test_accuracy))
    : null;
  const rightBest = rightMetrics.length
    ? Math.max(...rightMetrics.map((metric) => metric.test_accuracy))
    : null;
  const bothTerminal = [left, right].every((experiment) =>
    ["completed", "failed", "stopped"].includes(experiment.status),
  );
  const utilityItems = [
    {
      label: bothTerminal ? "Final accuracy" : "Latest complete accuracy",
      left: formatPercent(leftLatest?.test_accuracy),
      right: formatPercent(rightLatest?.test_accuracy),
    },
    {
      label: "Best accuracy",
      left: formatPercent(leftBest),
      right: formatPercent(rightBest),
    },
    {
      label: bothTerminal ? "Final test loss" : "Latest complete test loss",
      left: formatNumber(leftLatest?.test_loss),
      right: formatNumber(rightLatest?.test_loss),
    },
    {
      label: "Mean round wall time",
      left: formatMilliseconds(
        average(leftMetrics.map((metric) => metric.timing_ms.round_wall)),
      ),
      right: formatMilliseconds(
        average(rightMetrics.map((metric) => metric.timing_ms.round_wall)),
      ),
    },
    {
      label: "Plain-model payload baseline",
      left: formatBytes(
        sum(
          leftMetrics.map((metric) => metric.approximate_communication_bytes),
        ),
      ),
      right: formatBytes(
        sum(
          rightMetrics.map((metric) => metric.approximate_communication_bytes),
        ),
      ),
    },
  ];
  const detectorItems = [
    {
      label: "Mean malicious weight mass",
      left: formatPercent(
        average(
          leftMetrics.map((metric) => metric.detector?.malicious_weight_mass),
        ),
      ),
      right: formatPercent(
        average(
          rightMetrics.map((metric) => metric.detector?.malicious_weight_mass),
        ),
      ),
    },
  ];
  const secureAggregationItems = [
    {
      label: "Mean SecAgg+ protocol time",
      left: formatMilliseconds(
        average(
          leftMetrics.map((metric) => metric.timing_ms.secaggplus_protocol),
        ),
      ),
      right: formatMilliseconds(
        average(
          rightMetrics.map((metric) => metric.timing_ms.secaggplus_protocol),
        ),
      ),
    },
    {
      label: "Measured SecAgg+ payload",
      left: formatBytes(
        sum(
          leftMetrics.map(
            (metric) =>
              metric.secure_aggregation?.communication
                .protocol_payload_bytes_total,
          ),
        ),
      ),
      right: formatBytes(
        sum(
          rightMetrics.map(
            (metric) =>
              metric.secure_aggregation?.communication
                .protocol_payload_bytes_total,
          ),
        ),
      ),
    },
    {
      label: "Mean payload overhead",
      left: formatSignedPercent(
        average(
          leftMetrics.map(
            (metric) =>
              metric.secure_aggregation?.communication.payload_overhead_ratio,
          ),
        ),
      ),
      right: formatSignedPercent(
        average(
          rightMetrics.map(
            (metric) =>
              metric.secure_aggregation?.communication.payload_overhead_ratio,
          ),
        ),
      ),
    },
  ];
  const items = showDetectorEvidence
    ? [...utilityItems, ...detectorItems]
    : [...utilityItems, ...secureAggregationItems];

  return (
    <>
      <div className="grid min-w-0 gap-3 lg:grid-cols-2">
        {[left, right].map((experiment, index) => (
          <Card className="min-w-0" key={experiment.id}>
            <CardHeader>
              <CardTitle className="truncate" render={<h2 />}>
                {experiment.name}
              </CardTitle>
              <CardDescription className="truncate">
                {experiment.id}
              </CardDescription>
              <CardAction className="flex gap-2">
                <Badge variant={index === 0 ? "default" : "secondary"}>
                  {index === 0 ? "A" : "B"}
                </Badge>
                <Badge variant={statusVariant(experiment.status)}>
                  {experiment.status}
                </Badge>
              </CardAction>
            </CardHeader>
            <RunMetadata experiment={experiment} />
          </Card>
        ))}
      </div>

      <div className="grid min-w-0 gap-3 sm:grid-cols-2 xl:grid-cols-3">
        {items.map((item) => (
          <Card className="min-w-0" key={item.label}>
            <CardHeader>
              <CardTitle render={<h2 />}>{item.label}</CardTitle>
            </CardHeader>
            <CardContent className="flex flex-col gap-2">
              <div className="flex items-center justify-between gap-3">
                <Badge>A</Badge>
                <span>{item.left}</span>
              </div>
              <div className="flex items-center justify-between gap-3">
                <Badge variant="secondary">B</Badge>
                <span>{item.right}</span>
              </div>
            </CardContent>
          </Card>
        ))}
      </div>
    </>
  );
}

function RunMetadata({ experiment }: { experiment: ExperimentRecord }) {
  const config = currentExperimentConfig(experiment);
  if (!config) {
    return (
      <CardContent>
        <Badge variant="warning">Unsupported public configuration</Badge>
      </CardContent>
    );
  }

  return (
    <CardContent className="flex flex-wrap gap-2">
      <Badge variant="outline">{runLabel(experiment)}</Badge>
      <Badge variant="outline">{config.execution.mode}</Badge>
      <Badge variant="outline">{config.attack.kind.replaceAll("_", " ")}</Badge>
      <Badge variant="outline">{config.data.partition}</Badge>
      <Badge variant="outline">Seed {config.run.seed}</Badge>
    </CardContent>
  );
}
