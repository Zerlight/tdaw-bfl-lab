"use client";

import {
  ArrowLeftIcon,
  ArrowRightLeftIcon,
  CircleAlertIcon,
  GitCompareArrowsIcon,
  LockKeyholeIcon,
} from "lucide-react";
import Link from "next/link";
import { useState } from "react";
import useSWR from "swr";

import { CompareAnalysis } from "@/components/compare/compare-analysis";
import { CompareSummary } from "@/components/compare/compare-summary";
import { CompareTables } from "@/components/compare/compare-tables";
import { useComparisonRun } from "@/components/compare/use-comparison-run";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import {
  Breadcrumb,
  BreadcrumbItem,
  BreadcrumbLink,
  BreadcrumbList,
  BreadcrumbPage,
  BreadcrumbSeparator,
} from "@/components/ui/breadcrumb";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardFooter,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { ButtonGroup } from "@/components/ui/group";
import { Field, FieldLabel } from "@/components/ui/field";
import {
  Select,
  SelectGroup,
  SelectItem,
  SelectPopup,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";
import { experimentsUrl, fetchExperiments } from "@/lib/api";
import { isAggregateOnlyExperiment } from "@/lib/types";

export function CompareView({ ids }: { ids: string[] }) {
  const hasValidSelection = ids.length === 2 && ids[0] !== ids[1];
  const left = useComparisonRun(hasValidSelection ? ids[0] : undefined);
  const right = useComparisonRun(hasValidSelection ? ids[1] : undefined);

  if (!hasValidSelection) {
    return <ComparePicker />;
  }

  if (left.error || right.error) {
    return (
      <Alert variant="error">
        <CircleAlertIcon />
        <AlertTitle>Comparison data is unavailable</AlertTitle>
        <AlertDescription>
          {(left.error ?? right.error)?.message}
        </AlertDescription>
      </Alert>
    );
  }

  if (
    left.isLoading ||
    right.isLoading ||
    !left.experiment ||
    !right.experiment ||
    !left.metrics ||
    !right.metrics
  ) {
    return <ComparisonSkeleton />;
  }

  const swapHref = `/compare?ids=${encodeURIComponent(ids[1])},${encodeURIComponent(ids[0])}`;
  const showDetectorEvidence =
    !isAggregateOnlyExperiment(left.experiment) &&
    !isAggregateOnlyExperiment(right.experiment);

  return (
    <div className="grid min-w-0 grid-cols-[minmax(0,1fr)] gap-5">
      <header className="flex flex-col gap-4 lg:flex-row lg:items-end lg:justify-between">
        <div className="flex flex-col gap-2">
          <Breadcrumb>
            <BreadcrumbList>
              <BreadcrumbItem>
                <BreadcrumbLink render={<Link href="/" />}>
                  Experiments
                </BreadcrumbLink>
              </BreadcrumbItem>
              <BreadcrumbSeparator />
              <BreadcrumbItem>
                <BreadcrumbPage>Compare</BreadcrumbPage>
              </BreadcrumbItem>
            </BreadcrumbList>
          </Breadcrumb>
          <CardTitle render={<h1 />}>Compare runs</CardTitle>
          <CardDescription>
            Aligned utility, observability, and systems cost for two
            experiments.
          </CardDescription>
        </div>
        <ButtonGroup>
          <Button render={<Link href={swapHref} />} variant="outline">
            <ArrowRightLeftIcon data-icon="inline-start" />
            Swap
          </Button>
          <Button render={<Link href="/" />} variant="outline">
            <ArrowLeftIcon data-icon="inline-start" />
            Back to experiments
          </Button>
        </ButtonGroup>
      </header>
      <Separator />

      {left.disconnected || right.disconnected ? (
        <Alert variant="warning">
          <CircleAlertIcon />
          <AlertTitle>Live comparison refresh is disconnected</AlertTitle>
          <AlertDescription>
            Showing the last validated responses while SWR retries:{" "}
            {(left.disconnected ?? right.disconnected)?.message}
          </AlertDescription>
        </Alert>
      ) : null}

      {!showDetectorEvidence ? (
        <Alert variant="info">
          <LockKeyholeIcon aria-hidden="true" data-icon="inline-start" />
          <AlertTitle>Aggregate-only comparison boundary</AlertTitle>
          <AlertDescription>
            This comparison includes SecAgg+. Model utility and measured
            protocol cost remain comparable, but per-client detector, oracle,
            fingerprint, trust, and weight evidence is hidden because the
            secure-aggregation server cannot observe it.
          </AlertDescription>
        </Alert>
      ) : null}

      <CompareSummary
        left={left.experiment}
        leftMetrics={left.metrics}
        right={right.experiment}
        rightMetrics={right.metrics}
        showDetectorEvidence={showDetectorEvidence}
      />
      <CompareAnalysis
        leftMetrics={left.metrics}
        rightMetrics={right.metrics}
        showDetectorEvidence={showDetectorEvidence}
      />
      <CompareTables
        left={left.experiment}
        leftMetrics={left.metrics}
        right={right.experiment}
        rightMetrics={right.metrics}
        showDetectorEvidence={showDetectorEvidence}
      />
    </div>
  );
}

function ComparePicker() {
  const { data, error, isLoading, mutate } = useSWR(
    experimentsUrl(),
    fetchExperiments,
    {
      errorRetryCount: 3,
      errorRetryInterval: 2_000,
      keepPreviousData: true,
    },
  );
  const [leftId, setLeftId] = useState<string | null>(null);
  const [rightId, setRightId] = useState<string | null>(null);
  const experiments = data ?? [];
  const options = experiments.map((experiment) => ({
    label: experiment.name,
    value: experiment.id,
  }));
  const ready = Boolean(leftId && rightId && leftId !== rightId);

  return (
    <div className="mx-auto grid min-h-[60vh] w-full max-w-3xl place-items-center py-8">
      <Card className="w-full overflow-hidden">
        <CardHeader className="border-b bg-muted/40">
          <div className="mb-2 flex size-10 items-center justify-center rounded-xl bg-primary text-primary-foreground">
            <GitCompareArrowsIcon aria-hidden="true" />
          </div>
          <CardTitle render={<h1 />}>Compare two runs</CardTitle>
          <CardDescription>
            Choose a pair here or select two rows from the runboard. Curves are
            aligned by round; unavailable detector evidence remains a gap.
          </CardDescription>
        </CardHeader>
        <CardContent className="grid gap-5 py-6 sm:grid-cols-2">
          {error ? (
            <div className="sm:col-span-2">
              <Alert variant="error">
                <CircleAlertIcon />
                <AlertTitle>Runs could not be loaded</AlertTitle>
                <AlertDescription>{error.message}</AlertDescription>
              </Alert>
            </div>
          ) : null}
          <RunSelect
            disabled={isLoading || experiments.length === 0}
            id="compare-run-a"
            label="Run A"
            onChange={setLeftId}
            options={options}
            value={leftId}
          />
          <RunSelect
            disabled={isLoading || experiments.length === 0}
            id="compare-run-b"
            label="Run B"
            onChange={setRightId}
            options={options}
            value={rightId}
          />
          {!isLoading && !error && experiments.length < 2 ? (
            <p className="text-muted-foreground text-sm sm:col-span-2">
              At least two saved experiments are needed before a comparison can
              be created.
            </p>
          ) : null}
          {leftId && rightId && leftId === rightId ? (
            <p className="text-destructive-foreground text-sm sm:col-span-2">
              Choose two different runs.
            </p>
          ) : null}
        </CardContent>
        <CardFooter className="flex-col gap-2 border-t sm:flex-row sm:justify-between">
          <Button
            className="w-full sm:w-auto"
            render={<Link href="/" />}
            variant="ghost"
          >
            <ArrowLeftIcon data-icon="inline-start" />
            Runboard
          </Button>
          <div className="flex w-full flex-col-reverse gap-2 sm:w-auto sm:flex-row">
            {error ? (
              <Button onClick={() => void mutate()} variant="outline">
                Retry
              </Button>
            ) : null}
            {ready ? (
              <Button
                render={<Link href={`/compare?ids=${leftId},${rightId}`} />}
              >
                Compare runs
              </Button>
            ) : (
              <Button disabled>Compare runs</Button>
            )}
          </div>
        </CardFooter>
      </Card>
    </div>
  );
}

function RunSelect({
  disabled,
  id,
  label,
  onChange,
  options,
  value,
}: {
  disabled: boolean;
  id: string;
  label: string;
  onChange: (value: string | null) => void;
  options: Array<{ label: string; value: string }>;
  value: string | null;
}) {
  return (
    <Field>
      <FieldLabel htmlFor={id}>{label}</FieldLabel>
      <Select
        disabled={disabled}
        items={options}
        onValueChange={(nextValue) => onChange(String(nextValue))}
        value={value}
      >
        <SelectTrigger id={id}>
          <SelectValue placeholder="Choose a run" />
        </SelectTrigger>
        <SelectPopup>
          <SelectGroup>
            {options.map((option) => (
              <SelectItem key={option.value} value={option.value}>
                {option.label}
              </SelectItem>
            ))}
          </SelectGroup>
        </SelectPopup>
      </Select>
    </Field>
  );
}

function ComparisonSkeleton() {
  return (
    <div className="flex flex-col gap-5" aria-label="Loading comparison">
      <div className="flex flex-col gap-2">
        <Skeleton className="h-7 w-48" />
        <Skeleton className="h-4 w-96 max-w-full" />
      </div>
      <div className="grid gap-3 lg:grid-cols-2">
        <Skeleton className="h-28" />
        <Skeleton className="h-28" />
      </div>
      <div className="grid gap-4 xl:grid-cols-2">
        <Skeleton className="h-[390px]" />
        <Skeleton className="h-[390px]" />
      </div>
    </div>
  );
}
