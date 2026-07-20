import { Badge } from "@/components/ui/badge";
import { apiErrorPresentation } from "@/lib/api";

export function BackendErrorDetails({
  error,
  prefix,
}: {
  error: unknown;
  prefix?: string;
}) {
  const presentation = apiErrorPresentation(error);

  return (
    <div className="flex min-w-0 flex-col gap-3">
      <p>
        {prefix ? `${prefix} ` : null}
        {presentation.message}
      </p>
      {presentation.code ? (
        <div>
          <Badge className="font-mono" variant="outline">
            {presentation.code}
          </Badge>
        </div>
      ) : null}
      {presentation.backendLog ? (
        <div className="min-w-0">
          <p className="mb-1 font-medium text-xs">Backend log excerpt</p>
          <pre className="max-h-52 max-w-full overflow-auto whitespace-pre-wrap break-words rounded-lg border bg-muted/50 p-3 font-mono text-xs">
            {presentation.backendLog}
          </pre>
        </div>
      ) : null}
    </div>
  );
}
