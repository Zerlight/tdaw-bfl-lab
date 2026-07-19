import { Eye, LockKeyhole, TriangleAlert } from "lucide-react";

import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import {
  Card,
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
    ["Mode", formatConfigValue(mode)],
    [
      "Aggregator",
      aggregateOnly
        ? secureProfile
          ? "FedAvg · secure sum"
          : "Legacy incompatible draft"
        : method
          ? `${formatConfigValue(method)}${variant ? ` · ${formatConfigValue(variant)}` : ""}`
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
        ? `${formatConfigValue(partition)}${partition === "dirichlet" && alpha ? ` · α ${alpha}` : ""}`
        : "—",
    ],
    [
      "Attack",
      attack
        ? `${formatConfigValue(attack)}${maliciousFraction != null ? ` · ${formatPercent(maliciousFraction)}` : ""}`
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
      </CardHeader>
      <CardContent className="flex flex-col gap-4">
        <dl className="grid gap-4 sm:grid-cols-3 xl:grid-cols-5">
          {settings.map(([label, value]) => (
            <div className="flex min-w-0 flex-col gap-1" key={label}>
              <dt className="text-muted-foreground text-sm">{label}</dt>
              <dd className="truncate font-medium text-sm capitalize">
                {value}
              </dd>
            </div>
          ))}
        </dl>
        <Alert
          variant={
            currentConfig && (!aggregateOnly || secureProfile)
              ? "info"
              : "warning"
          }
        >
          {!currentConfig ? (
            <TriangleAlert aria-hidden="true" data-icon="inline-start" />
          ) : aggregateOnly ? (
            <LockKeyhole aria-hidden="true" data-icon="inline-start" />
          ) : (
            <Eye aria-hidden="true" data-icon="inline-start" />
          )}
          <AlertTitle>
            {!currentConfig
              ? "Privacy mode unavailable"
              : aggregateOnly
                ? secureProfile
                  ? "Secure aggregate-only comparison"
                  : "Legacy aggregate-only draft"
                : "Research-visible model deltas"}
          </AlertTitle>
          <AlertDescription>
            {!currentConfig
              ? "This dashboard cannot infer privacy properties from an unrecognized configuration shape."
              : aggregateOnly
                ? secureProfile
                  ? "SecAgg+ reveals only the aggregate to server code. TDAW, candidate validation, fingerprints, trust, client weights, detector scores, and honest-only oracle evidence are unavailable by design."
                  : "This historical draft predates the required SecAgg+ protocol profile and cannot start as stored. Recreate it to apply the current official-example settings; the dashboard will not invent missing cryptographic parameters."
                : "The server inspects individual client model deltas for scoring. This mode does not claim secure aggregation, client privacy, or production security."}
          </AlertDescription>
        </Alert>
      </CardContent>
    </Card>
  );
}
