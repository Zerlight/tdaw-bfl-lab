"use client";

import { Play, Save } from "lucide-react";
import { useForm, useWatch, type UseFormRegister } from "react-hook-form";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader } from "@/components/ui/card";
import type { ExperimentFormValues } from "@/lib/types";

const defaults: ExperimentFormValues = {
  name: "tdaw-signflip-mnist",
  aggregation: "tdaw",
  attack: "sign_flip",
  maliciousFraction: 0.2,
  clients: 10,
  rounds: 20,
  partition: "iid",
  dirichletAlpha: 0.3,
  rho: 0.8,
  worseningPenalty: 0.25,
  recoveryBonus: 0.05,
};

export function ExperimentForm({
  busy,
  onSubmit,
}: {
  busy: boolean;
  onSubmit: (values: ExperimentFormValues) => Promise<void>;
}) {
  const {
    register,
    handleSubmit,
    control,
    formState: { errors },
  } = useForm<ExperimentFormValues>({ defaultValues: defaults });
  const partition = useWatch({ control, name: "partition" });

  return (
    <Card>
      <CardHeader>
        <div className="header-row">
          <div>
            <h2 className="card-title">Experiment configuration</h2>
            <div className="muted">
              Create a reproducible config; API process execution is backlog
              priority P1.
            </div>
          </div>
          <Save size={18} aria-hidden="true" />
        </div>
      </CardHeader>
      <CardContent>
        <form className="form-grid" onSubmit={handleSubmit(onSubmit)}>
          <div className="field field-span">
            <label htmlFor="name">Run name</label>
            <input
              id="name"
              className="input"
              {...register("name", { required: "A run name is required" })}
            />
            {errors.name ? (
              <span className="error">{errors.name.message}</span>
            ) : null}
          </div>

          <div className="field">
            <label htmlFor="aggregation">Aggregator</label>
            <select
              id="aggregation"
              className="input"
              {...register("aggregation")}
            >
              <option value="tdaw">TDAW</option>
              <option value="fedavg">FedAvg</option>
              <option value="coordinate_median">Coordinate median</option>
              <option value="trimmed_mean">Trimmed mean</option>
            </select>
          </div>
          <div className="field">
            <label htmlFor="attack">Attack</label>
            <select id="attack" className="input" {...register("attack")}>
              <option value="none">None</option>
              <option value="sign_flip">Sign flip</option>
              <option value="scaling">Scaling</option>
              <option value="gaussian">Gaussian update</option>
              <option value="label_flip">Label flip</option>
            </select>
          </div>

          <NumberField
            label="Clients"
            name="clients"
            register={register}
            min={2}
            max={50}
            step={1}
          />
          <NumberField
            label="Rounds"
            name="rounds"
            register={register}
            min={1}
            max={200}
            step={1}
          />
          <NumberField
            label="Malicious fraction"
            name="maliciousFraction"
            register={register}
            min={0}
            max={0.49}
            step={0.05}
          />
          <div className="field">
            <label htmlFor="partition">Partition</label>
            <select id="partition" className="input" {...register("partition")}>
              <option value="iid">IID</option>
              <option value="dirichlet">Dirichlet non-IID</option>
            </select>
          </div>
          <NumberField
            label={
              partition === "dirichlet"
                ? "Dirichlet alpha"
                : "Dirichlet alpha (stored)"
            }
            name="dirichletAlpha"
            register={register}
            min={0.05}
            max={10}
            step={0.05}
          />
          <NumberField
            label="History rho"
            name="rho"
            register={register}
            min={0}
            max={1}
            step={0.05}
          />
          <NumberField
            label="Worsening penalty"
            name="worseningPenalty"
            register={register}
            min={0}
            max={1}
            step={0.05}
          />
          <NumberField
            label="Recovery bonus"
            name="recoveryBonus"
            register={register}
            min={0}
            max={1}
            step={0.01}
          />

          <div className="field field-span">
            <Button type="submit" disabled={busy}>
              <Play size={16} aria-hidden="true" />
              {busy ? "Submitting…" : "Create and queue"}
            </Button>
          </div>
        </form>
      </CardContent>
    </Card>
  );
}

type NumericFieldName =
  | "maliciousFraction"
  | "clients"
  | "rounds"
  | "dirichletAlpha"
  | "rho"
  | "worseningPenalty"
  | "recoveryBonus";

function NumberField({
  label,
  name,
  register,
  min,
  max,
  step,
  disabled,
}: {
  label: string;
  name: NumericFieldName;
  register: UseFormRegister<ExperimentFormValues>;
  min: number;
  max: number;
  step: number;
  disabled?: boolean;
}) {
  return (
    <div className="field">
      <label htmlFor={name}>{label}</label>
      <input
        id={name}
        className="input"
        type="number"
        min={min}
        max={max}
        step={step}
        disabled={disabled}
        {...register(name, { valueAsNumber: true, min, max })}
      />
    </div>
  );
}
