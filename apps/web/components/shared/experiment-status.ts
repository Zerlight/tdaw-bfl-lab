import type { BadgeProps } from "@/components/ui/badge";
import type { ExperimentStatus } from "@/lib/types";

export const experimentStatusPresentation = {
  completed: { label: "Completed", variant: "success" },
  draft: { label: "Draft", variant: "outline" },
  failed: { label: "Failed", variant: "error" },
  queued: { label: "Queued", variant: "warning" },
  running: { label: "Running", variant: "info" },
  stopped: { label: "Stopped", variant: "secondary" },
} satisfies Record<
  ExperimentStatus,
  { label: string; variant: BadgeProps["variant"] }
>;
