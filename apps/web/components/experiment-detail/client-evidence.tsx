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
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";
import type { ClientDecision } from "@/lib/types";
import { ClientTable } from "./client-table";
import { errorMessage } from "./formatters";

function preferredClient(
  clients: ClientDecision[],
): ClientDecision | undefined {
  let preferred: ClientDecision | undefined;
  for (const client of clients) {
    if (
      preferred === undefined ||
      (preferred.accepted && !client.accepted) ||
      (preferred.accepted === client.accepted &&
        client.anomaly_score > preferred.anomaly_score)
    ) {
      preferred = client;
    }
  }
  return preferred;
}

export function selectPreferredClient(
  clients: ClientDecision[],
  selectedClientId: string | null,
): ClientDecision | undefined {
  return (
    clients.find((client) => client.client_id === selectedClientId) ??
    preferredClient(clients)
  );
}

export function ClientEvidence({
  clients,
  error,
  onSelect,
  round,
  selectedClientId,
}: {
  clients: ClientDecision[] | undefined;
  error?: unknown;
  onSelect: (clientId: string) => void;
  round: number;
  selectedClientId: string | null;
}) {
  if (!clients && !error) {
    return <Skeleton className="h-[440px]" />;
  }

  if (!clients) {
    return (
      <Card>
        <Empty className="py-14 md:py-14">
          <EmptyHeader>
            <EmptyTitle>Client decisions unavailable</EmptyTitle>
            <EmptyDescription>{errorMessage(error)}</EmptyDescription>
          </EmptyHeader>
        </Empty>
      </Card>
    );
  }

  if (clients.length === 0) {
    return (
      <Card>
        <Empty className="py-14 md:py-14">
          <EmptyHeader>
            <EmptyTitle>No decisions for round {round}</EmptyTitle>
            <EmptyDescription>
              The selected round has no complete client-decision events yet.
            </EmptyDescription>
          </EmptyHeader>
        </Empty>
      </Card>
    );
  }

  return (
    <Card className="min-w-0 overflow-hidden">
      <CardHeader>
        <CardTitle render={<h3 />}>Per-client decision evidence</CardTitle>
        <CardDescription>
          Select a client name for its bounded fingerprint and scoring
          components. Simulator ground truth is evaluation-only and never
          detector input.
        </CardDescription>
        <CardAction>
          <Badge variant="warning">Evaluation only</Badge>
        </CardAction>
      </CardHeader>
      <Separator />
      <CardContent className="min-w-0 p-0">
        <ClientTable
          clients={clients}
          onSelect={onSelect}
          round={round}
          selectedClientId={selectedClientId}
        />
      </CardContent>
    </Card>
  );
}
