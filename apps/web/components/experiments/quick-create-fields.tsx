"use client";

import {
  Controller,
  type Control,
  type FieldErrors,
  type UseFormRegister,
} from "react-hook-form";

import {
  Field,
  FieldDescription,
  FieldError,
  FieldLabel,
} from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectGroup,
  SelectItem,
  SelectPopup,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import type { ExperimentFormValues } from "@/lib/types";

export type SelectFieldName =
  "mode" | "partition" | "attack" | "aggregation" | "tdawVariant";

export type NumericFieldName =
  | "seed"
  | "clients"
  | "rounds"
  | "clientFraction"
  | "localEpochs"
  | "batchSize"
  | "learningRate"
  | "dirichletAlpha"
  | "maliciousFraction"
  | "rho"
  | "worseningPenalty"
  | "recoveryBonus";

export type Option = {
  label: string;
  value: string;
  disabled?: boolean;
};

export const MODE_OPTIONS: Option[] = [
  { label: "Local research", value: "local-research" },
  { label: "Flower · visible updates", value: "flower-visible" },
  {
    label: "Flower · SecAgg+ aggregate only",
    value: "flower-secaggplus",
  },
];

export const PARTITION_OPTIONS: Option[] = [
  { label: "IID", value: "iid" },
  { label: "Dirichlet non-IID", value: "dirichlet" },
];

export const ATTACK_OPTIONS: Option[] = [
  { label: "None", value: "none" },
  { label: "Sign flip", value: "sign_flip" },
  { label: "Scaling", value: "scaling" },
  { label: "Gaussian replacement", value: "gaussian" },
  { label: "Label flip", value: "label_flip" },
];

export const AGGREGATION_OPTIONS: Option[] = [
  { label: "TDAW", value: "tdaw" },
  { label: "FedAvg", value: "fedavg" },
  { label: "Coordinate median", value: "coordinate_median" },
  { label: "Trimmed mean", value: "trimmed_mean" },
];

export const TDAW_VARIANT_OPTIONS: Option[] = [
  { label: "Full temporal difference", value: "full" },
  { label: "Fingerprint only", value: "fingerprint_only" },
  { label: "Temporal EMA", value: "temporal_ema" },
];

const LABELS: Record<SelectFieldName, string> = {
  aggregation: "Aggregator",
  attack: "Attack",
  mode: "Execution mode",
  partition: "Partition",
  tdawVariant: "TDAW variant",
};

const HUMAN_NAMES: Record<string, string> = {
  coordinate_median: "coordinate median",
  dirichlet: "Dirichlet",
  fedavg: "FedAvg",
  fingerprint_only: "fingerprint only",
  flower_secaggplus: "Flower SecAgg+ aggregate only",
  flower_visible: "Flower visible",
  full: "full TDAW",
  gaussian: "Gaussian",
  iid: "IID",
  label_flip: "label flip",
  local_research: "local research",
  none: "no attack",
  scaling: "scaling",
  sign_flip: "sign flip",
  tdaw: "TDAW",
  temporal_ema: "temporal EMA",
  trimmed_mean: "trimmed mean",
};

export function humanize(value: string) {
  return HUMAN_NAMES[value.replaceAll("-", "_")] ?? value;
}

export function SelectField({
  control,
  disabled = false,
  name,
  options,
}: {
  control: Control<ExperimentFormValues>;
  disabled?: boolean;
  name: SelectFieldName;
  options: Option[];
}) {
  const triggerId = `experiment-${name}`;

  return (
    <Controller
      control={control}
      name={name}
      render={({ field, fieldState }) => (
        <Field disabled={disabled} invalid={fieldState.invalid}>
          <FieldLabel htmlFor={triggerId}>{LABELS[name]}</FieldLabel>
          <Select
            disabled={disabled}
            items={options}
            onValueChange={(value) => field.onChange(String(value))}
            value={String(field.value)}
          >
            <SelectTrigger aria-invalid={fieldState.invalid} id={triggerId}>
              <SelectValue />
            </SelectTrigger>
            <SelectPopup>
              <SelectGroup>
                {options.map((option) => (
                  <SelectItem
                    disabled={option.disabled}
                    key={option.value}
                    value={option.value}
                  >
                    {option.label}
                  </SelectItem>
                ))}
              </SelectGroup>
            </SelectPopup>
          </Select>
          {fieldState.error ? (
            <FieldError>{fieldState.error.message}</FieldError>
          ) : null}
        </Field>
      )}
    />
  );
}

export function NumericField({
  description,
  disabled = false,
  errors,
  label,
  max,
  min,
  name,
  register,
  step,
}: {
  description?: string;
  disabled?: boolean;
  errors: FieldErrors<ExperimentFormValues>;
  label: string;
  max?: number;
  min: number;
  name: NumericFieldName;
  register: UseFormRegister<ExperimentFormValues>;
  step: number;
}) {
  const error = errors[name];

  return (
    <Field invalid={Boolean(error)}>
      <FieldLabel htmlFor={`experiment-${name}`}>{label}</FieldLabel>
      <Input
        aria-invalid={Boolean(error)}
        aria-disabled={disabled || undefined}
        id={`experiment-${name}`}
        max={max}
        min={min}
        step={step}
        type="number"
        readOnly={disabled}
        {...register(name, {
          max:
            max === undefined
              ? undefined
              : { message: `Must be at most ${max}.`, value: max },
          min: { message: `Must be at least ${min}.`, value: min },
          required: "Enter a value.",
          valueAsNumber: true,
        })}
      />
      {error ? (
        <FieldError>{error.message}</FieldError>
      ) : description ? (
        <FieldDescription>{description}</FieldDescription>
      ) : disabled ? (
        <FieldDescription>
          Preserved in the draft but ignored by this baseline.
        </FieldDescription>
      ) : null}
    </Field>
  );
}
