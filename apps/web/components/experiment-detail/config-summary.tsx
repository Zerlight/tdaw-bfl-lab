import { Badge } from "@/components/ui/badge";
import {
  Card,
  CardAction,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { currentExperimentConfig, type ExperimentRecord } from "@/lib/types";
import {
  formatConfigValue,
  formatPercent,
  readConfigValue,
} from "./formatters";

function numberConfig(
  experiment: ExperimentRecord,
  path: readonly string[],
): number | undefined {
  const value = readConfigValue(experiment, path);
  return typeof value === "number" ? value : undefined;
}

function stringConfig(
  experiment: ExperimentRecord,
  path: readonly string[],
): string | undefined {
  const value = readConfigValue(experiment, path);
  return typeof value === "string" ? value : undefined;
}

function configLabel(value: string | undefined): string {
  if (!value) return "—";
  const labels: Record<string, string> = {
    coordinate_median: "Coordinate median",
    dirichlet: "Dirichlet",
    fedavg: "FedAvg",
    fingerprint_only: "Fingerprint only",
    flower_secaggplus: "Flower SecAgg+",
    flower_visible: "Flower visible",
    full: "Full temporal difference",
    iid: "IID",
    local_research: "Local research",
    tdaw: "TDAW",
    temporal_ema: "Temporal EMA",
    trimmed_mean: "Trimmed mean",
  };
  return labels[value.replaceAll("-", "_")] ?? value.replaceAll("_", " ");
}

export function ConfigSummary({
  experiment,
}: {
  experiment: ExperimentRecord;
}) {
  const currentConfig = currentExperimentConfig(experiment);
  const mode = stringConfig(experiment, ["execution", "mode"]);
  const method = stringConfig(experiment, ["aggregation", "method"]);
  const variant = stringConfig(experiment, ["aggregation", "tdaw_variant"]);
  const partition = stringConfig(experiment, ["data", "partition"]);
  const alpha = numberConfig(experiment, ["data", "dirichlet_alpha"]);
  const attack = stringConfig(experiment, ["attack", "kind"]);
  const maliciousFraction = numberConfig(experiment, ["attack", "fraction"]);
  const clientFraction = numberConfig(experiment, [
    "training",
    "client_fraction",
  ]);
  const aggregateOnly = mode === "flower-secaggplus";
  const secureProfile = currentConfig?.secaggplus;

  const settings = [
    ["Mode", configLabel(mode)],
    [
      "Aggregator",
      aggregateOnly
        ? secureProfile
          ? "FedAvg · secure sum"
          : "Legacy incompatible draft"
        : method
          ? `${configLabel(method)}${variant ? ` · ${configLabel(variant)}` : ""}`
          : "—",
    ],
    [
      "Rounds",
      formatConfigValue(readConfigValue(experiment, ["training", "rounds"])),
    ],
    [
      "Logical clients",
      formatConfigValue(readConfigValue(experiment, ["data", "num_clients"])),
    ],
    ["Client fraction", formatPercent(clientFraction)],
    [
      "Local epochs",
      formatConfigValue(
        readConfigValue(experiment, ["training", "local_epochs"]),
      ),
    ],
    [
      "Partition",
      partition
        ? `${configLabel(partition)}${partition === "dirichlet" && alpha ? ` · α ${alpha}` : ""}`
        : "—",
    ],
    [
      "Attack",
      attack
        ? `${configLabel(attack)}${maliciousFraction != null ? ` · ${formatPercent(maliciousFraction)}` : ""}`
        : "—",
    ],
    ["Seed", formatConfigValue(readConfigValue(experiment, ["run", "seed"]))],
    ...(aggregateOnly
      ? [
          ["SecAgg+ shares", formatConfigValue(secureProfile?.num_shares)],
          [
            "Reconstruction threshold",
            formatConfigValue(secureProfile?.reconstruction_threshold),
          ],
        ]
      : []),
  ];

  return (
    <Card>
      <CardHeader>
        <CardTitle render={<h2 />}>Configuration</CardTitle>
        <CardDescription>
          {currentConfig
            ? "Validated public run settings; runtime credentials are never included."
            : "Stored public settings use an unsupported configuration shape; values below are best-effort metadata."}
        </CardDescription>
        <CardAction>
          <Badge variant={currentConfig ? "outline" : "warning"}>
            {currentConfig ? "Validated" : "Historical shape"}
          </Badge>
        </CardAction>
      </CardHeader>
      <CardContent>
        <dl className="grid gap-4 sm:grid-cols-3 xl:grid-cols-5">
          {settings.map(([label, value]) => (
            <div className="flex min-w-0 flex-col gap-1" key={label}>
              <dt className="text-muted-foreground text-sm">{label}</dt>
              <dd className="truncate font-medium text-sm">{value}</dd>
            </div>
          ))}
        </dl>
      </CardContent>
    </Card>
  );
}
