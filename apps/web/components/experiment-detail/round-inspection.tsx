import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyTitle,
} from "@/components/ui/empty";
import { Field, FieldLabel } from "@/components/ui/field";
import {
  Select,
  SelectGroup,
  SelectItem,
  SelectPopup,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import type { ClientDecision, RoundMetric } from "@/lib/types";
import { ClientEvidence } from "./client-evidence";
import { ClientInspector } from "./client-inspector";
import { NodeTimingChart } from "./node-timing-chart";

export function RoundInspection({
  activeRound,
  chooseRound,
  clients,
  clientsError,
  latestRound,
  metrics,
  onSelectClient,
  selectedClient,
  selectedClientId,
  selectedRound,
}: {
  activeRound: number;
  chooseRound: (round: number | null) => void;
  clients: ClientDecision[] | undefined;
  clientsError?: unknown;
  latestRound: number;
  metrics: RoundMetric[] | undefined;
  onSelectClient: (clientId: string) => void;
  selectedClient: ClientDecision | undefined;
  selectedClientId: string | null;
  selectedRound: number | null;
}) {
  const activeMetric = metrics?.find((metric) => metric.round === activeRound);

  return (
    <section
      className="grid min-w-0 gap-4"
      aria-labelledby="round-inspection-title"
    >
      <div className="flex flex-col gap-3 sm:flex-row sm:items-end sm:justify-between">
        <div>
          <h2
            className="font-heading font-semibold text-xl"
            id="round-inspection-title"
          >
            Round inspection
          </h2>
          <p className="mt-1 text-muted-foreground text-sm">
            Decisions are fetched only for the selected completed round.
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Field className="w-40">
            <FieldLabel className="sr-only" htmlFor="round-inspection-select">
              Selected round
            </FieldLabel>
            <Select
              disabled={!metrics || metrics.length === 0}
              items={
                metrics?.map((metric) => ({
                  label: `Round ${metric.round}`,
                  value: String(metric.round),
                })) ?? []
              }
              onValueChange={(value) => {
                if (value) chooseRound(Number(value));
              }}
              value={activeRound > 0 ? String(activeRound) : null}
            >
              <SelectTrigger id="round-inspection-select">
                <SelectValue placeholder="No rounds" />
              </SelectTrigger>
              <SelectPopup>
                <SelectGroup>
                  {metrics?.map((metric) => (
                    <SelectItem key={metric.round} value={String(metric.round)}>
                      Round {metric.round}
                    </SelectItem>
                  ))}
                </SelectGroup>
              </SelectPopup>
            </Select>
          </Field>
          {selectedRound !== null && selectedRound !== latestRound ? (
            <Button onClick={() => chooseRound(null)} variant="outline">
              Follow latest
            </Button>
          ) : null}
        </div>
      </div>

      {activeRound > 0 ? (
        <>
          <ClientEvidence
            clients={clients}
            error={clientsError}
            onSelect={onSelectClient}
            round={activeRound}
            selectedClientId={selectedClientId}
          />
          <NodeTimingChart
            clients={clients}
            flowerRoundObserved={
              activeMetric?.timing_ms.flower_round_through_aggregation !==
              undefined
            }
            round={activeRound}
          />
          <ClientInspector client={selectedClient} />
        </>
      ) : (
        <Card>
          <Empty className="py-14 md:py-14">
            <EmptyHeader>
              <EmptyTitle>No round to inspect</EmptyTitle>
              <EmptyDescription>
                Client decisions become available with the first complete round
                metric.
              </EmptyDescription>
            </EmptyHeader>
          </Empty>
        </Card>
      )}
    </section>
  );
}
