"use client";

import { Activity, CircleCheck, Play, Save, TriangleAlert } from "lucide-react";
import { useEffect, useState } from "react";
import { Controller, useForm, useWatch } from "react-hook-form";
import useSWRMutation from "swr/mutation";

import {
  MODE_OPTIONS,
  SelectField,
} from "@/components/experiments/quick-create-fields";
import { QuickCreateSections } from "@/components/experiments/quick-create-sections";
import { BackendErrorDetails } from "@/components/shared/backend-error-details";
import { useDeploymentReadiness } from "@/components/shared/use-deployment-readiness";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardDescription,
  CardFooter,
  CardHeader,
  CardPanel,
  CardTitle,
} from "@/components/ui/card";
import {
  Field,
  FieldDescription,
  FieldError,
  FieldLabel,
} from "@/components/ui/field";
import { Fieldset, FieldsetLegend } from "@/components/ui/fieldset";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectGroup,
  SelectItem,
  SelectPopup,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Separator } from "@/components/ui/separator";
import { createExperiment, experimentsUrl, startExperiment } from "@/lib/api";
import {
  CONFIG_PRESET_OPTIONS,
  DEFAULT_EXPERIMENT_FORM_VALUES,
  formValuesForPreset,
} from "@/lib/config-presets";
import { deploymentStartEligibility } from "@/lib/deployment-readiness";
import type { ExperimentFormValues } from "@/lib/types";

type SubmitIntent = "draft" | "start";
type ActionError = { error: unknown; prefix?: string };

export function QuickCreateForm({
  onSettled,
}: {
  onSettled: () => Promise<unknown>;
}) {
  const {
    control,
    formState: { errors },
    handleSubmit,
    register,
    reset,
    setValue,
  } = useForm<ExperimentFormValues>({
    defaultValues: DEFAULT_EXPERIMENT_FORM_VALUES,
    mode: "onBlur",
  });
  const values = useWatch({ control });
  const aggregateOnly = values.mode === "flower-secaggplus";
  const flowerMode =
    values.mode === "flower-visible" || values.mode === "flower-secaggplus";
  const [busyIntent, setBusyIntent] = useState<SubmitIntent | null>(null);
  const [actionError, setActionError] = useState<ActionError | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);
  const {
    data: readiness,
    error: readinessError,
    isLoading: readinessLoading,
  } = useDeploymentReadiness();
  const startEligibility = deploymentStartEligibility(
    values.mode,
    values.clients,
    readiness,
    readinessError,
  );
  const selectedReadiness = values.mode
    ? readiness?.modes[values.mode]
    : undefined;
  const flowerClientMaximum = flowerMode
    ? (selectedReadiness?.max_clients ?? 10)
    : undefined;
  const { trigger: triggerCreate } = useSWRMutation(
    [experimentsUrl(), "create"],
    (_key, { arg }: { arg: ExperimentFormValues }) => createExperiment(arg),
  );
  const { trigger: triggerStart } = useSWRMutation(
    [experimentsUrl(), "start-created"],
    (_key, { arg }: { arg: string }) => startExperiment(arg),
  );

  useEffect(() => {
    if (!aggregateOnly) return;
    setValue("aggregation", "fedavg");
    setValue("serverValidation", false);
  }, [aggregateOnly, setValue]);

  const submit = async (
    formValues: ExperimentFormValues,
    intent: SubmitIntent,
  ) => {
    setBusyIntent(intent);
    setActionError(null);
    setActionSuccess(null);

    try {
      const created = await triggerCreate(formValues);
      if (intent === "start") {
        try {
          await triggerStart(created.id);
          setActionSuccess(`Created and started ${created.name}.`);
        } catch (caught) {
          setActionError({
            error: caught,
            prefix: `${created.name} was created, but it could not start.`,
          });
        }
      } else {
        setActionSuccess(`Created ${created.name} as a draft.`);
      }
    } catch (caught) {
      setActionError({ error: caught });
    } finally {
      try {
        await onSettled();
      } catch (caught) {
        setActionSuccess(null);
        setActionError(
          (current) =>
            current ?? {
              error: caught,
              prefix:
                "The experiment action completed, but the list refresh failed.",
            },
        );
      }
      setBusyIntent(null);
    }
  };

  const runSubmit = (intent: SubmitIntent) =>
    handleSubmit((formValues) => submit(formValues, intent));

  return (
    <Card
      className="overflow-hidden"
      onSubmit={runSubmit("draft")}
      render={<form />}
    >
      <CardHeader>
        <CardTitle render={<h2 />}>Experiment setup</CardTitle>
        <CardDescription>
          Choose a committed preset, name the run, then open only the settings
          this trial needs.
        </CardDescription>
      </CardHeader>

      <CardPanel className="flex flex-col gap-5">
        {actionError ? (
          <Alert variant="error">
            <TriangleAlert aria-hidden="true" />
            <AlertTitle>Experiment action failed</AlertTitle>
            <AlertDescription>
              <BackendErrorDetails
                error={actionError.error}
                prefix={actionError.prefix}
              />
            </AlertDescription>
          </Alert>
        ) : null}

        {flowerMode || !startEligibility.allowed ? (
          <DeploymentReadinessNotice
            allowed={startEligibility.allowed}
            loading={readinessLoading}
            message={startEligibility.message}
            onlineNodes={readiness?.flower.online_node_count}
            provisionedNodes={readiness?.flower.provisioned_node_count}
            runnableCapacity={selectedReadiness?.runnable_client_capacity}
          />
        ) : null}
        {actionSuccess ? (
          <Alert variant="success">
            <CircleCheck aria-hidden="true" />
            <AlertTitle>Experiment saved</AlertTitle>
            <AlertDescription>{actionSuccess}</AlertDescription>
          </Alert>
        ) : null}

        <Fieldset className="grid gap-4 md:grid-cols-2 lg:grid-cols-4">
          <FieldsetLegend className="sr-only">Experiment basics</FieldsetLegend>
          <Controller
            control={control}
            name="preset"
            render={({ field }) => (
              <Field>
                <FieldLabel htmlFor="experiment-preset">
                  Configuration preset
                </FieldLabel>
                <Select
                  items={CONFIG_PRESET_OPTIONS.map((option) => ({
                    label: option.label,
                    value: option.id,
                  }))}
                  onValueChange={(value) => {
                    const preset = value as ExperimentFormValues["preset"];
                    field.onChange(preset);
                    reset(formValuesForPreset(preset));
                  }}
                  value={field.value}
                >
                  <SelectTrigger id="experiment-preset">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectPopup>
                    <SelectGroup>
                      {CONFIG_PRESET_OPTIONS.map((option) => (
                        <SelectItem key={option.id} value={option.id}>
                          {option.label}
                        </SelectItem>
                      ))}
                    </SelectGroup>
                  </SelectPopup>
                </Select>
                <FieldDescription>
                  Presets reset every field to a committed configuration.
                </FieldDescription>
              </Field>
            )}
          />

          <Field
            className="md:col-span-1 lg:col-span-2"
            invalid={Boolean(errors.name)}
          >
            <FieldLabel htmlFor="experiment-name">Experiment name</FieldLabel>
            <Input
              aria-invalid={Boolean(errors.name)}
              autoComplete="off"
              id="experiment-name"
              {...register("name", {
                maxLength: {
                  message: "Use 120 characters or fewer.",
                  value: 120,
                },
                pattern: {
                  message:
                    "Use letters, numbers, spaces, dots, underscores, or hyphens.",
                  value:
                    /^[A-Za-z0-9._-](?:[A-Za-z0-9 ._-]{0,118}[A-Za-z0-9._-])?$/,
                },
                required: "Enter an experiment name.",
              })}
            />
            {errors.name ? (
              <FieldError>{errors.name.message}</FieldError>
            ) : (
              <FieldDescription>
                This becomes the run name in the resolved configuration.
              </FieldDescription>
            )}
          </Field>

          <SelectField control={control} name="mode" options={MODE_OPTIONS} />
        </Fieldset>

        <QuickCreateSections
          aggregateOnly={aggregateOnly}
          aggregation={values.aggregation}
          attack={values.attack}
          clients={values.clients}
          control={control}
          errors={errors}
          maliciousFraction={values.maliciousFraction}
          maxClients={flowerClientMaximum}
          partition={values.partition}
          register={register}
          rho={values.rho}
          rounds={values.rounds}
          seed={values.seed}
          tdawVariant={values.tdawVariant}
        />
      </CardPanel>
      <Separator />

      <CardFooter className="flex-col items-stretch gap-3 sm:flex-row sm:justify-between">
        <CardDescription className="max-w-xl">
          {aggregateOnly
            ? "SecAgg+ securely reveals one aggregate. FedAvg is fixed for this comparison; server validation, TDAW, fingerprints, trust, and client weights are unavailable."
            : "Creating a draft only stores the validated configuration. Starting allocates a unique artifact path and enters the selected runtime."}
        </CardDescription>
        <div className="flex flex-col-reverse gap-2 sm:flex-row">
          <Button
            disabled={busyIntent !== null}
            loading={busyIntent === "draft"}
            type="submit"
            variant="outline"
          >
            <Save aria-hidden="true" data-icon="inline-start" />
            Create draft
          </Button>
          <Button
            aria-describedby={
              flowerMode || !startEligibility.allowed
                ? "deployment-readiness-message"
                : undefined
            }
            disabled={busyIntent !== null || !startEligibility.allowed}
            loading={busyIntent === "start"}
            onClick={runSubmit("start")}
            type="button"
          >
            <Play aria-hidden="true" data-icon="inline-start" />
            Create &amp; start
          </Button>
        </div>
      </CardFooter>
    </Card>
  );
}

function DeploymentReadinessNotice({
  allowed,
  loading,
  message,
  onlineNodes,
  provisionedNodes,
  runnableCapacity,
}: {
  allowed: boolean;
  loading: boolean;
  message: string;
  onlineNodes: number | null | undefined;
  provisionedNodes: number | null | undefined;
  runnableCapacity: number | null | undefined;
}) {
  return (
    <Alert variant={allowed ? "info" : "warning"}>
      {allowed || loading ? (
        <Activity aria-hidden="true" />
      ) : (
        <TriangleAlert aria-hidden="true" />
      )}
      <AlertTitle>
        {loading
          ? "Checking deployment readiness"
          : allowed
            ? "Selected runtime is runnable"
            : "Start is unavailable"}
      </AlertTitle>
      <AlertDescription id="deployment-readiness-message">
        <p>{message}</p>
        {provisionedNodes !== undefined || onlineNodes !== undefined ? (
          <p className="font-mono text-xs">
            Flower fleet: {onlineNodes ?? "—"}/{provisionedNodes ?? "—"} online
            · runnable client capacity {runnableCapacity ?? "—"}
          </p>
        ) : null}
      </AlertDescription>
    </Alert>
  );
}
