"use client";

import {
  Controller,
  type Control,
  type FieldErrors,
  type UseFormRegister,
} from "react-hook-form";

import {
  AGGREGATION_OPTIONS,
  ATTACK_OPTIONS,
  humanize,
  NumericField,
  PARTITION_OPTIONS,
  SelectField,
  TDAW_VARIANT_OPTIONS,
} from "@/components/experiments/quick-create-fields";
import {
  Accordion,
  AccordionItem,
  AccordionPanel,
  AccordionTrigger,
} from "@/components/ui/accordion";
import { Field, FieldDescription, FieldLabel } from "@/components/ui/field";
import { Fieldset, FieldsetLegend } from "@/components/ui/fieldset";
import { Switch } from "@/components/ui/switch";
import type { ExperimentFormValues } from "@/lib/types";

export function QuickCreateSections({
  aggregateOnly,
  aggregation,
  attack,
  clients,
  control,
  errors,
  maliciousFraction,
  maxClients,
  partition,
  register,
  rho,
  rounds,
  seed,
  tdawVariant,
}: {
  aggregateOnly: boolean;
  aggregation: ExperimentFormValues["aggregation"] | undefined;
  attack: ExperimentFormValues["attack"] | undefined;
  clients: number | undefined;
  control: Control<ExperimentFormValues>;
  errors: FieldErrors<ExperimentFormValues>;
  maliciousFraction: number | undefined;
  maxClients: number | undefined;
  partition: ExperimentFormValues["partition"] | undefined;
  register: UseFormRegister<ExperimentFormValues>;
  rho: number | undefined;
  rounds: number | undefined;
  seed: number | undefined;
  tdawVariant: ExperimentFormValues["tdawVariant"] | undefined;
}) {
  const activeAggregation = aggregation ?? "tdaw";
  const activePartition = partition ?? "iid";
  const secAggMinimumFraction = Math.min(
    1,
    (Math.floor(200 / Math.max(clients ?? 3, 3)) + 1) / 100,
  );

  return (
    <Accordion multiple>
      <AccordionItem value="shape">
        <AccordionTrigger>
          <SectionTrigger
            detail={`${clients ?? 0} clients · ${rounds ?? 0} rounds · seed ${seed ?? 0}`}
            title="Run shape & training"
          />
        </AccordionTrigger>
        <AccordionPanel>
          <Fieldset className="grid gap-4 pt-2 sm:grid-cols-2 lg:grid-cols-4">
            <FieldsetLegend className="sr-only">
              Run shape and training
            </FieldsetLegend>
            <NumericField
              errors={errors}
              label="Seed"
              max={4_294_967_295}
              min={0}
              name="seed"
              register={register}
              step={1}
            />
            <NumericField
              description={
                aggregateOnly
                  ? `SecAgg+ requires at least three logical clients${maxClients ? ` and supports at most ${maxClients}` : ""}.`
                  : maxClients
                    ? `The authenticated Flower fleet supports up to ${maxClients} logical clients.`
                    : undefined
              }
              errors={errors}
              label="Logical clients"
              max={maxClients}
              min={aggregateOnly ? 3 : 2}
              name="clients"
              register={register}
              step={1}
            />
            <NumericField
              errors={errors}
              label="Rounds"
              min={1}
              name="rounds"
              register={register}
              step={1}
            />
            <NumericField
              description={
                aggregateOnly
                  ? "Share selected per round; SecAgg+ requires at least three."
                  : "Share selected per round"
              }
              errors={errors}
              label="Client fraction"
              max={1}
              min={aggregateOnly ? secAggMinimumFraction : 0.01}
              name="clientFraction"
              register={register}
              step={0.01}
            />
            <NumericField
              errors={errors}
              label="Local epochs"
              min={1}
              name="localEpochs"
              register={register}
              step={1}
            />
            <NumericField
              errors={errors}
              label="Batch size"
              min={1}
              name="batchSize"
              register={register}
              step={1}
            />
            <NumericField
              errors={errors}
              label="Learning rate"
              min={0.000001}
              name="learningRate"
              register={register}
              step={0.000001}
            />
          </Fieldset>
        </AccordionPanel>
      </AccordionItem>

      <AccordionItem value="data-threat">
        <AccordionTrigger>
          <SectionTrigger
            detail={`${humanize(activePartition)} · ${humanize(attack ?? "none")} · ${Math.round((maliciousFraction ?? 0) * 100)}% assigned`}
            title="Data & threat"
          />
        </AccordionTrigger>
        <AccordionPanel>
          <Fieldset className="grid gap-4 pt-2 sm:grid-cols-2 lg:grid-cols-4">
            <FieldsetLegend className="sr-only">Data and threat</FieldsetLegend>
            <SelectField
              control={control}
              name="partition"
              options={PARTITION_OPTIONS}
            />
            <NumericField
              description={
                activePartition === "iid"
                  ? "Stored for reproducibility; used only for Dirichlet."
                  : "Smaller values produce stronger label skew."
              }
              errors={errors}
              label="Dirichlet alpha"
              min={0.01}
              name="dirichletAlpha"
              register={register}
              step={0.01}
            />
            <SelectField
              control={control}
              name="attack"
              options={ATTACK_OPTIONS}
            />
            <NumericField
              description="Fraction of clients assigned malicious behavior"
              errors={errors}
              label="Malicious fraction"
              max={0.99}
              min={0}
              name="maliciousFraction"
              register={register}
              step={0.05}
            />
          </Fieldset>
        </AccordionPanel>
      </AccordionItem>

      <AccordionItem value="aggregation">
        <AccordionTrigger>
          <SectionTrigger
            detail={
              aggregateOnly
                ? "FedAvg secure sum · aggregate-only evidence"
                : activeAggregation === "tdaw"
                  ? `${humanize(tdawVariant ?? "full")} · ρ ${rho ?? 0}`
                  : `${humanize(activeAggregation)} baseline`
            }
            title="Aggregation & observability"
          />
        </AccordionTrigger>
        <AccordionPanel>
          <Fieldset className="grid gap-4 pt-2 sm:grid-cols-2 lg:grid-cols-4">
            <FieldsetLegend className="sr-only">
              Aggregation and TDAW
            </FieldsetLegend>
            <SelectField
              control={control}
              disabled={aggregateOnly}
              name="aggregation"
              options={AGGREGATION_OPTIONS}
            />
            <SelectField
              control={control}
              disabled={aggregateOnly || activeAggregation !== "tdaw"}
              name="tdawVariant"
              options={TDAW_VARIANT_OPTIONS}
            />
            <NumericField
              disabled={aggregateOnly || activeAggregation !== "tdaw"}
              errors={errors}
              label="History rho"
              max={1}
              min={0}
              name="rho"
              register={register}
              step={0.05}
            />
            <NumericField
              disabled={aggregateOnly || activeAggregation !== "tdaw"}
              errors={errors}
              label="Worsening penalty"
              min={0}
              name="worseningPenalty"
              register={register}
              step={0.05}
            />
            <NumericField
              disabled={aggregateOnly || activeAggregation !== "tdaw"}
              errors={errors}
              label="Recovery bonus"
              min={0}
              name="recoveryBonus"
              register={register}
              step={0.01}
            />
            <Controller
              control={control}
              name="serverValidation"
              render={({ field }) => (
                <Field
                  className="sm:col-span-2 lg:col-span-3 lg:flex-row lg:items-center lg:justify-between"
                  disabled={aggregateOnly}
                >
                  <div className="flex flex-col gap-1">
                    <FieldLabel htmlFor="server-validation">
                      Server validation evidence
                    </FieldLabel>
                    <FieldDescription>
                      {aggregateOnly
                        ? "Unavailable because the server cannot inspect candidate updates."
                        : "Evaluate candidate updates on the calibration set."}
                    </FieldDescription>
                  </div>
                  <Switch
                    checked={field.value}
                    disabled={aggregateOnly}
                    id="server-validation"
                    onCheckedChange={field.onChange}
                  />
                </Field>
              )}
            />
          </Fieldset>
        </AccordionPanel>
      </AccordionItem>
    </Accordion>
  );
}

function SectionTrigger({ title, detail }: { title: string; detail: string }) {
  return (
    <span className="flex min-w-0 flex-1 items-center justify-between gap-4 pe-2">
      <span>{title}</span>
      <span className="hidden truncate text-muted-foreground text-xs sm:block">
        {detail}
      </span>
    </span>
  );
}
