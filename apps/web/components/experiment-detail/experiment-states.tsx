import { ArrowLeft, RefreshCw } from "lucide-react";
import Link from "next/link";

import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import {
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyTitle,
} from "@/components/ui/empty";
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";
import { ApiError } from "@/lib/api";
import { errorMessage } from "./formatters";

export function ExperimentLoading() {
  return (
    <div className="grid gap-5">
      <Skeleton className="h-5 w-28" />
      <div className="grid gap-3">
        <Skeleton className="h-10 w-2/5" />
        <Skeleton className="h-4 w-80 max-w-full" />
      </div>
      <Separator />
      <Skeleton className="h-64" />
      <Skeleton className="h-24" />
      <div className="grid gap-4 lg:grid-cols-2">
        <Skeleton className="h-[430px]" />
        <Skeleton className="h-[430px]" />
      </div>
    </div>
  );
}

export function ExperimentUnavailable({
  error,
  onRetry,
}: {
  error: unknown;
  onRetry: () => void;
}) {
  const notFound = error instanceof ApiError && error.status === 404;
  return (
    <div className="grid gap-4">
      <Button
        className="w-fit"
        render={<Link href="/" />}
        size="sm"
        variant="ghost"
      >
        <ArrowLeft aria-hidden="true" data-icon="inline-start" />
        Experiments
      </Button>
      <Card>
        <Empty>
          <EmptyHeader>
            <EmptyTitle>
              {notFound ? "Experiment not found" : "Experiment unavailable"}
            </EmptyTitle>
            <EmptyDescription>{errorMessage(error)}</EmptyDescription>
          </EmptyHeader>
          <EmptyContent>
            <Button onClick={onRetry} variant="outline">
              <RefreshCw aria-hidden="true" data-icon="inline-start" />
              Try again
            </Button>
          </EmptyContent>
        </Empty>
      </Card>
    </div>
  );
}
