import { Check } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import type { RoundMetric } from "@/lib/types";
import { cn } from "@/lib/utils";
import { formatPercent } from "./formatters";

export function RoundTrace({
  activeRound,
  metrics,
  onSelectRound,
  totalRounds,
}: {
  activeRound: number;
  metrics: RoundMetric[];
  onSelectRound?: (round: number) => void;
  totalRounds: number;
}) {
  const byRound = new Map(metrics.map((metric) => [metric.round, metric]));
  const latestRound = metrics.at(-1)?.round ?? 0;
  const safeTotal = Math.max(totalRounds, latestRound);
  const progress = safeTotal > 0 ? (latestRound / safeTotal) * 100 : 0;

  return (
    <section
      aria-labelledby="round-trace-title"
      className="overflow-hidden rounded-2xl border bg-card shadow-xs/5"
    >
      <div className="flex flex-col gap-3 px-4 py-4 sm:flex-row sm:items-center sm:justify-between sm:px-5">
        <div>
          <h2 className="font-heading font-semibold" id="round-trace-title">
            Federation trace
          </h2>
          <p className="mt-0.5 text-muted-foreground text-sm">
            {onSelectRound
              ? "Choose a completed round to inspect its client decisions."
              : "Completed rounds in this aggregate-only run."}
          </p>
        </div>
        <Badge variant="outline">
          {latestRound} / {safeTotal} rounds
        </Badge>
      </div>
      <div
        aria-label={`${latestRound} of ${safeTotal} rounds complete`}
        aria-valuemax={safeTotal}
        aria-valuemin={0}
        aria-valuenow={latestRound}
        className="h-1 bg-muted"
        role="progressbar"
      >
        <div
          className="h-full bg-chart-2 transition-[width] motion-reduce:transition-none"
          style={{ width: `${Math.min(progress, 100)}%` }}
        />
      </div>
      <div className="overflow-x-auto px-4 py-4 sm:px-5">
        <ol className="flex min-w-max items-start" aria-label="Training rounds">
          {Array.from({ length: safeTotal }, (_, index) => {
            const round = index + 1;
            const metric = byRound.get(round);
            const selected = round === activeRound;
            const marker = (
              <span
                className={cn(
                  "relative z-10 flex size-8 items-center justify-center rounded-full border font-mono text-[11px] tabular-nums transition-colors",
                  metric
                    ? "border-chart-2 bg-card text-foreground"
                    : "border-border bg-muted text-muted-foreground",
                  selected &&
                    "border-primary bg-primary text-primary-foreground ring-4 ring-primary/10",
                )}
              >
                {metric && !selected ? (
                  <Check aria-hidden="true" className="size-3.5" />
                ) : (
                  round
                )}
              </span>
            );

            return (
              <li
                className={cn(
                  "relative flex w-11 justify-center after:absolute after:top-[15px] after:left-1/2 after:h-px after:w-full after:bg-border last:after:hidden",
                  selected && "w-14",
                )}
                key={round}
              >
                {metric && onSelectRound ? (
                  <button
                    aria-label={`Inspect round ${round}, test accuracy ${formatPercent(metric.test_accuracy)}`}
                    aria-pressed={selected}
                    className="rounded-full outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2"
                    onClick={() => onSelectRound(round)}
                    title={`Round ${round} · accuracy ${formatPercent(metric.test_accuracy)}`}
                    type="button"
                  >
                    {marker}
                  </button>
                ) : (
                  <span
                    aria-label={metric ? `Round ${round} complete` : undefined}
                    title={
                      metric
                        ? `Round ${round} · accuracy ${formatPercent(metric.test_accuracy)}`
                        : `Round ${round} pending`
                    }
                  >
                    {marker}
                  </span>
                )}
              </li>
            );
          })}
        </ol>
      </div>
    </section>
  );
}
