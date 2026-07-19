import {
  average,
  aggregateOnlyTimingRows,
  formatBytes,
  configDifferences,
  formatMilliseconds,
  formatNumber,
  formatPercent,
  formatSignedPercent,
  timingRows,
} from "@/components/compare/compare-utils";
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
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import type { ExperimentRecord, RoundMetric } from "@/lib/types";

export function CompareTables({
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
  const differences = configDifferences(left.config, right.config).filter(
    (difference) =>
      showDetectorEvidence ||
      (difference.key !== "aggregation.low_weight_threshold" &&
        !difference.key.startsWith("aggregation.tdaw.") &&
        !difference.key.includes("malicious_client_ids")),
  );
  const activeTimingRows = showDetectorEvidence
    ? timingRows
    : aggregateOnlyTimingRows;
  const detectorRows: Array<{
    label: string;
    left: number | null | undefined;
    right: number | null | undefined;
    format: "percent" | "number";
  }> = [
    {
      label: "TPR",
      left: leftLatest?.detector?.tpr,
      right: rightLatest?.detector?.tpr,
      format: "percent",
    },
    {
      label: "FPR",
      left: leftLatest?.detector?.fpr,
      right: rightLatest?.detector?.fpr,
      format: "percent",
    },
    {
      label: "Precision",
      left: leftLatest?.detector?.precision,
      right: rightLatest?.detector?.precision,
      format: "percent",
    },
    {
      label: "F1",
      left: leftLatest?.detector?.f1,
      right: rightLatest?.detector?.f1,
      format: "percent",
    },
    {
      label: "Malicious weight",
      left: leftLatest?.detector?.malicious_weight_mass,
      right: rightLatest?.detector?.malicious_weight_mass,
      format: "percent",
    },
    {
      label: "Honest rejection",
      left: leftLatest?.detector?.honest_rejection_rate,
      right: rightLatest?.detector?.honest_rejection_rate,
      format: "percent",
    },
    {
      label: "Oracle distance",
      left: leftLatest?.oracle_honest_mean_distance,
      right: rightLatest?.oracle_honest_mean_distance,
      format: "number",
    },
  ];

  return (
    <div className="grid min-w-0 gap-4 xl:grid-cols-[1.05fr_1fr_1fr]">
      <Card className="min-w-0">
        <CardHeader>
          <CardTitle render={<h2 />}>Cost breakdown</CardTitle>
          <CardDescription>
            Mean per round. Wall totals overlap leaf phases and are not
            additive.
          </CardDescription>
        </CardHeader>
        <CardContent className="min-w-0">
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Phase</TableHead>
                <TableHead>A</TableHead>
                <TableHead>B</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {activeTimingRows.map((row) => (
                <TableRow key={row.key}>
                  <TableCell>
                    {row.label}
                    {row.kind === "wall" ? " (wall)" : ""}
                  </TableCell>
                  <TableCell>
                    {formatMilliseconds(
                      average(
                        leftMetrics.map((metric) => metric.timing_ms[row.key]),
                      ),
                    )}
                  </TableCell>
                  <TableCell>
                    {formatMilliseconds(
                      average(
                        rightMetrics.map((metric) => metric.timing_ms[row.key]),
                      ),
                    )}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </CardContent>
      </Card>

      <Card className="min-w-0">
        <CardHeader>
          <CardTitle render={<h2 />}>Configuration differences</CardTitle>
          <CardDescription>
            Original validated public configs, not hidden runtime defaults.
          </CardDescription>
        </CardHeader>
        <CardContent className="min-w-0 max-h-[420px] overflow-auto">
          {differences.length === 0 ? (
            <Empty>
              <EmptyHeader>
                <EmptyTitle>No configuration differences</EmptyTitle>
                <EmptyDescription>
                  Both public experiment configs are identical.
                </EmptyDescription>
              </EmptyHeader>
            </Empty>
          ) : (
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>Field</TableHead>
                  <TableHead>A</TableHead>
                  <TableHead>B</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {differences.map((difference) => (
                  <TableRow key={difference.key}>
                    <TableCell
                      className="max-w-44 truncate"
                      title={difference.key}
                    >
                      {difference.key}
                    </TableCell>
                    <TableCell
                      className="max-w-32 truncate"
                      title={difference.left}
                    >
                      {difference.left}
                    </TableCell>
                    <TableCell
                      className="max-w-32 truncate"
                      title={difference.right}
                    >
                      {difference.right}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
        </CardContent>
      </Card>

      {!showDetectorEvidence ? (
        <CommunicationComparison
          leftMetric={leftLatest}
          rightMetric={rightLatest}
        />
      ) : null}

      {showDetectorEvidence ? (
        <Card className="min-w-0">
          <CardHeader>
            <CardTitle render={<h2 />}>Detector comparison</CardTitle>
            <CardDescription>
              Latest complete round for each run. “—” means unavailable.
            </CardDescription>
          </CardHeader>
          <CardContent className="min-w-0">
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>Metric</TableHead>
                  <TableHead>A</TableHead>
                  <TableHead>B</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {detectorRows.map((row) => (
                  <TableRow key={row.label}>
                    <TableCell>{row.label}</TableCell>
                    <TableCell>
                      {row.format === "percent"
                        ? formatPercent(row.left)
                        : formatNumber(row.left)}
                    </TableCell>
                    <TableCell>
                      {row.format === "percent"
                        ? formatPercent(row.right)
                        : formatNumber(row.right)}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </CardContent>
        </Card>
      ) : null}
    </div>
  );
}

function CommunicationComparison({
  leftMetric,
  rightMetric,
}: {
  leftMetric: RoundMetric | undefined;
  rightMetric: RoundMetric | undefined;
}) {
  const rows = [
    {
      label: "Plain-model baseline",
      left:
        leftMetric?.secure_aggregation?.communication
          .baseline_model_payload_bytes ??
        leftMetric?.approximate_communication_bytes,
      right:
        rightMetric?.secure_aggregation?.communication
          .baseline_model_payload_bytes ??
        rightMetric?.approximate_communication_bytes,
      format: "bytes" as const,
    },
    {
      label: "Protocol sent",
      left: leftMetric?.secure_aggregation?.communication
        .protocol_payload_bytes_sent,
      right:
        rightMetric?.secure_aggregation?.communication
          .protocol_payload_bytes_sent,
      format: "bytes" as const,
    },
    {
      label: "Protocol received",
      left: leftMetric?.secure_aggregation?.communication
        .protocol_payload_bytes_received,
      right:
        rightMetric?.secure_aggregation?.communication
          .protocol_payload_bytes_received,
      format: "bytes" as const,
    },
    {
      label: "Protocol total",
      left: leftMetric?.secure_aggregation?.communication
        .protocol_payload_bytes_total,
      right:
        rightMetric?.secure_aggregation?.communication
          .protocol_payload_bytes_total,
      format: "bytes" as const,
    },
    {
      label: "Payload overhead",
      left: leftMetric?.secure_aggregation?.communication
        .payload_overhead_bytes,
      right:
        rightMetric?.secure_aggregation?.communication.payload_overhead_bytes,
      format: "bytes" as const,
    },
    {
      label: "Overhead ratio",
      left: leftMetric?.secure_aggregation?.communication
        .payload_overhead_ratio,
      right:
        rightMetric?.secure_aggregation?.communication.payload_overhead_ratio,
      format: "signed-percent" as const,
    },
    {
      label: "Sampled clients",
      left: leftMetric?.secure_aggregation?.sampled_client_count,
      right: rightMetric?.secure_aggregation?.sampled_client_count,
      format: "integer" as const,
    },
    {
      label: "Contributing clients",
      left: leftMetric?.secure_aggregation?.contributing_client_count,
      right: rightMetric?.secure_aggregation?.contributing_client_count,
      format: "integer" as const,
    },
    {
      label: "Protocol dropouts",
      left: leftMetric?.secure_aggregation?.dropout_count,
      right: rightMetric?.secure_aggregation?.dropout_count,
      format: "integer" as const,
    },
  ];

  return (
    <Card className="min-w-0">
      <CardHeader>
        <CardTitle render={<h2 />}>Secure-aggregation traffic</CardTitle>
        <CardDescription>
          Latest complete round. Flower record-count bytes exclude transport
          framing; “—” means the field is not applicable or predates this
          measurement.
        </CardDescription>
      </CardHeader>
      <CardContent className="min-w-0">
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>Measurement</TableHead>
              <TableHead>A</TableHead>
              <TableHead>B</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {rows.map((row) => (
              <TableRow key={row.label}>
                <TableCell>{row.label}</TableCell>
                <TableCell>
                  {row.format === "bytes"
                    ? formatBytes(row.left)
                    : row.format === "signed-percent"
                      ? formatSignedPercent(row.left)
                      : (row.left?.toLocaleString("en") ?? "—")}
                </TableCell>
                <TableCell>
                  {row.format === "bytes"
                    ? formatBytes(row.right)
                    : row.format === "signed-percent"
                      ? formatSignedPercent(row.right)
                      : (row.right?.toLocaleString("en") ?? "—")}
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </CardContent>
    </Card>
  );
}
