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
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyTitle,
} from "@/components/ui/empty";
import {
  Progress,
  ProgressIndicator,
  ProgressLabel,
  ProgressTrack,
  ProgressValue,
} from "@/components/ui/progress";
import { Separator } from "@/components/ui/separator";
import type { ClientDecision } from "@/lib/types";
import { formatScalar } from "./formatters";

function ScoreBar({ label, value }: { label: string; value: number }) {
  return (
    <Progress max={1} value={value}>
      <div className="flex items-center justify-between gap-4">
        <ProgressLabel>{label.replaceAll("_", " ")}</ProgressLabel>
        <ProgressValue>
          {(_formattedValue, progressValue) =>
            progressValue === null ? "—" : progressValue.toFixed(3)
          }
        </ProgressValue>
      </div>
      <ProgressTrack>
        <ProgressIndicator />
      </ProgressTrack>
    </Progress>
  );
}

export function ClientInspector({
  client,
}: {
  client: ClientDecision | undefined;
}) {
  if (!client) {
    return (
      <Card id="client-inspector">
        <Empty className="py-14 md:py-14">
          <EmptyHeader>
            <EmptyTitle>Select a client</EmptyTitle>
            <EmptyDescription>
              Choose a client name in the table to inspect its bounded
              fingerprint and component scores. Complete model updates are never
              requested.
            </EmptyDescription>
          </EmptyHeader>
        </Empty>
      </Card>
    );
  }

  const fingerprint = client.fingerprint;
  const fingerprintRows = fingerprint
    ? ([
        ["L2 norm", fingerprint.l2_norm],
        ["Log L2 norm", fingerprint.log_l2_norm],
        ["Mean absolute", fingerprint.mean_abs],
        ["Maximum absolute", fingerprint.max_abs],
        ["Cosine to reference", fingerprint.cosine_to_reference],
        ["Sign agreement", fingerprint.sign_agreement],
        ["Temporal distance", fingerprint.temporal_distance],
        ["Validation loss Δ", fingerprint.validation_loss_delta],
        ["Finite ratio", fingerprint.finite_ratio],
      ] as const)
    : [];

  return (
    <Card id="client-inspector">
      <CardHeader>
        <CardTitle render={<h3 />}>{client.client_id}</CardTitle>
        <CardDescription>
          Selected-client evidence · bounded scalar diagnostics only
        </CardDescription>
        <CardAction>
          <Badge variant={client.accepted ? "success" : "error"}>
            {client.accepted ? "Accepted" : "Rejected"}
          </Badge>
        </CardAction>
      </CardHeader>
      <Separator />
      <CardContent className="grid gap-6 pt-6 lg:grid-cols-3">
        <section aria-labelledby="decision-summary-title">
          <h3 className="font-medium text-sm" id="decision-summary-title">
            Decision summary
          </h3>
          <dl className="mt-3 grid grid-cols-2 gap-x-4 gap-y-3 text-sm">
            {[
              ["Anomaly", formatScalar(client.anomaly_score)],
              ["Innovation", formatScalar(client.anomaly_innovation)],
              ["Trust", formatScalar(client.trust)],
              [
                "Weight",
                client.weight_is_defined ? formatScalar(client.weight) : "—",
              ],
              ["Samples", client.sample_count.toLocaleString("en")],
              [
                "Ground truth",
                client.is_malicious_ground_truth
                  ? client.attack_type_ground_truth.replaceAll("_", " ")
                  : "honest",
              ],
            ].map(([label, value]) => (
              <div key={label}>
                <dt className="text-muted-foreground">{label}</dt>
                <dd className="mt-0.5 font-medium tabular-nums">{value}</dd>
              </div>
            ))}
          </dl>
          <div className="mt-5">
            <p className="text-muted-foreground text-sm">Reason codes</p>
            <div className="mt-2 flex flex-wrap gap-1.5">
              {client.reason_codes.length > 0 ? (
                client.reason_codes.map((reason) => (
                  <Badge key={reason} variant="outline">
                    {reason}
                  </Badge>
                ))
              ) : (
                <span className="text-muted-foreground text-sm">None</span>
              )}
            </div>
          </div>
        </section>

        <section aria-labelledby="component-scores-title">
          <h3 className="font-medium text-sm" id="component-scores-title">
            Component scores
          </h3>
          <div className="mt-3 grid gap-3">
            {Object.entries(client.component_scores).map(([label, value]) => (
              <ScoreBar key={label} label={label} value={value} />
            ))}
          </div>
        </section>

        <section aria-labelledby="fingerprint-title">
          <h3 className="font-medium text-sm" id="fingerprint-title">
            Update fingerprint
          </h3>
          {fingerprint ? (
            <dl className="mt-3 grid gap-2 text-sm">
              {fingerprintRows.map(([label, value]) => (
                <div
                  className="flex items-center justify-between gap-4 py-2"
                  key={label}
                >
                  <dt className="text-muted-foreground">{label}</dt>
                  <dd className="font-mono tabular-nums">
                    {formatScalar(value)}
                  </dd>
                </div>
              ))}
            </dl>
          ) : (
            <p className="mt-3 text-muted-foreground text-sm">
              This aggregation path does not expose a per-client fingerprint.
            </p>
          )}
        </section>
      </CardContent>
    </Card>
  );
}
