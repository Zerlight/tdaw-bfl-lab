import { Terminal, TriangleAlert } from "lucide-react";

import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import type { ExperimentFailure } from "@/lib/types";

export function ExperimentFailureAlert({
  failure,
}: {
  failure: ExperimentFailure;
}) {
  return (
    <Alert variant="error">
      <TriangleAlert aria-hidden="true" data-icon="inline-start" />
      <AlertTitle>Experiment failed</AlertTitle>
      <AlertDescription>
        <div className="flex min-w-0 flex-col gap-3">
          <p>{failure.message}</p>
          <div>
            <Badge className="font-mono" variant="outline">
              {failure.code}
            </Badge>
          </div>
          {failure.diagnostic ? (
            <div className="min-w-0">
              <p className="mb-1 inline-flex items-center gap-1.5 font-medium text-xs">
                <Terminal aria-hidden="true" className="size-3.5" />
                Backend diagnostic
              </p>
              <pre className="max-h-64 max-w-full overflow-auto whitespace-pre-wrap break-words rounded-lg border bg-muted/50 p-3 font-mono text-xs">
                {failure.diagnostic}
              </pre>
            </div>
          ) : null}
        </div>
      </AlertDescription>
    </Alert>
  );
}
