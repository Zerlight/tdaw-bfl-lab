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
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import {
  currentExperimentConfig,
  type ExperimentRecord,
  type RoundMetric,
} from "@/lib/types";

type ComparisonMetric = {
  format: "bytes" | "milliseconds" | "number" | "percent" | "signed-percent";
  label: string;
  left: number | null | undefined;
  right: number | null | undefined;
};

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
  const utilityItems: ComparisonMetric[] = [
    {
      format: "percent",
      label: bothTerminal ? "Final accuracy" : "Latest complete accuracy",
      left: leftLatest?.test_accuracy,
      right: rightLatest?.test_accuracy,
    },
    {
      format: "percent",
      label: "Best accuracy",
      left: leftBest,
      right: rightBest,
    },
    {
      format: "number",
      label: bothTerminal ? "Final test loss" : "Latest complete test loss",
      left: leftLatest?.test_loss,
      right: rightLatest?.test_loss,
    },
    {
      format: "milliseconds",
      label: "Mean round wall time",
      left: average(leftMetrics.map((metric) => metric.timing_ms.round_wall)),
      right: average(rightMetrics.map((metric) => metric.timing_ms.round_wall)),
    },
    {
      format: "bytes",
      label: "Plain-model payload baseline",
      left: sum(
        leftMetrics.map((metric) => metric.approximate_communication_bytes),
      ),
      right: sum(
        rightMetrics.map((metric) => metric.approximate_communication_bytes),
      ),
    },
  ];
  const detectorItems: ComparisonMetric[] = [
    {
      format: "percent",
      label: "Mean malicious weight mass",
      left: average(
        leftMetrics.map((metric) => metric.detector?.malicious_weight_mass),
      ),
      right: average(
        rightMetrics.map((metric) => metric.detector?.malicious_weight_mass),
      ),
    },
  ];
  const secureAggregationItems: ComparisonMetric[] = [
    {
      format: "milliseconds",
      label: "Mean SecAgg+ protocol time",
      left: average(
        leftMetrics.map((metric) => metric.timing_ms.secaggplus_protocol),
      ),
      right: average(
        rightMetrics.map((metric) => metric.timing_ms.secaggplus_protocol),
      ),
    },
    {
      format: "bytes",
      label: "Measured SecAgg+ payload",
      left: sum(
        leftMetrics.map(
          (metric) =>
            metric.secure_aggregation?.communication
              .protocol_payload_bytes_total,
        ),
      ),
      right: sum(
        rightMetrics.map(
          (metric) =>
            metric.secure_aggregation?.communication
              .protocol_payload_bytes_total,
        ),
      ),
    },
    {
      format: "signed-percent",
      label: "Mean payload overhead",
      left: average(
        leftMetrics.map(
          (metric) =>
            metric.secure_aggregation?.communication.payload_overhead_ratio,
        ),
      ),
      right: average(
        rightMetrics.map(
          (metric) =>
            metric.secure_aggregation?.communication.payload_overhead_ratio,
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
              <CardDescription className="truncate font-mono text-xs">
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

      <Card className="min-w-0 overflow-hidden">
        <CardHeader className="border-b bg-muted/30">
          <CardTitle render={<h2 />}>Outcome snapshot</CardTitle>
          <CardDescription>
            Latest or final values side by side. Delta is B minus A.
          </CardDescription>
        </CardHeader>
        <CardContent className="p-0">
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Metric</TableHead>
                <TableHead className="text-end">A</TableHead>
                <TableHead className="text-end">B</TableHead>
                <TableHead className="text-end">Δ B−A</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {items.map((item) => (
                <TableRow key={item.label}>
                  <TableCell>{item.label}</TableCell>
                  <TableCell className="text-end font-mono tabular-nums">
                    {formatMetric(item.left, item.format)}
                  </TableCell>
                  <TableCell className="text-end font-mono tabular-nums">
                    {formatMetric(item.right, item.format)}
                  </TableCell>
                  <TableCell className="text-end font-mono tabular-nums">
                    {formatDelta(item.left, item.right, item.format)}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </CardContent>
      </Card>
    </>
  );
}

function formatMetric(
  value: number | null | undefined,
  format: ComparisonMetric["format"],
) {
  if (format === "bytes") return formatBytes(value);
  if (format === "milliseconds") return formatMilliseconds(value);
  if (format === "percent") return formatPercent(value);
  if (format === "signed-percent") return formatSignedPercent(value);
  return formatNumber(value);
}

function formatDelta(
  left: number | null | undefined,
  right: number | null | undefined,
  format: ComparisonMetric["format"],
) {
  if (left == null || right == null) return "—";
  const delta = right - left;
  const sign = delta > 0 ? "+" : "";
  if (format === "bytes") return `${sign}${formatBytes(delta)}`;
  if (format === "milliseconds") {
    return `${sign}${formatMilliseconds(delta)}`;
  }
  if (format === "percent" || format === "signed-percent") {
    return `${sign}${(delta * 100).toFixed(1)} pp`;
  }
  return `${sign}${formatNumber(delta)}`;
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
      <Badge variant="outline">{modeLabel(config.execution.mode)}</Badge>
      <Badge variant="outline">{config.attack.kind.replaceAll("_", " ")}</Badge>
      <Badge variant="outline">
        {config.data.partition === "iid" ? "IID" : "Dirichlet"}
      </Badge>
      <Badge variant="outline">Seed {config.run.seed}</Badge>
    </CardContent>
  );
}

function modeLabel(mode: string) {
  if (mode === "local-research") return "Local research";
  if (mode === "flower-visible") return "Flower visible";
  if (mode === "flower-secaggplus") return "Flower SecAgg+";
  return mode;
}
