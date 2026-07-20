import { z } from "zod";

import {
  executionModeSchema,
  experimentStatusSchema,
  nodeTimingSchema,
} from "@/lib/types";

const canonicalUuidPattern =
  /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const logicalClientIdPattern = /^client-[0-9]{2,}$/;

export const liveRoundStateSchema = z.enum([
  "waiting_for_clients",
  "finalizing",
  "complete",
  "interrupted",
]);

export type LiveRoundState = z.infer<typeof liveRoundStateSchema>;

export const liveNodeStateSchema = z.enum([
  "awaiting_reply",
  "reported",
  "complete",
  "interrupted",
]);

export type LiveNodeState = z.infer<typeof liveNodeStateSchema>;

export const liveNodeActivitySchema = z
  .object({
    client_id: z.string().regex(logicalClientIdPattern),
    state: liveNodeStateSchema,
    decision: z.enum(["accepted", "rejected"]).nullable(),
    observed_at_utc: z.iso.datetime({ offset: true }),
    node_timing: nodeTimingSchema.nullable(),
  })
  .strict()
  .superRefine((node, context) => {
    if (node.state === "awaiting_reply") {
      if (node.decision !== null) {
        context.addIssue({
          code: "custom",
          message: "an awaiting node cannot have an aggregation decision",
          path: ["decision"],
        });
      }
      if (node.node_timing !== null) {
        context.addIssue({
          code: "custom",
          message: "an awaiting node cannot have reported timing",
          path: ["node_timing"],
        });
      }
    }

    if (node.state === "complete" && node.decision === null) {
      context.addIssue({
        code: "custom",
        message: "a complete node must have an aggregation decision",
        path: ["decision"],
      });
    }

    if (node.state === "interrupted" && node.decision !== null) {
      context.addIssue({
        code: "custom",
        message: "an interrupted node cannot have an aggregation decision",
        path: ["decision"],
      });
    }
  });

export type LiveNodeActivity = z.infer<typeof liveNodeActivitySchema>;

const individualNodeActivitySchema = z
  .object({
    kind: z.literal("individual_nodes"),
    nodes: z.array(liveNodeActivitySchema).max(500),
  })
  .strict()
  .superRefine((activity, context) => {
    const seen = new Set<string>();
    for (const [index, node] of activity.nodes.entries()) {
      if (seen.has(node.client_id)) {
        context.addIssue({
          code: "custom",
          message: "live node client IDs must be unique",
          path: ["nodes", index, "client_id"],
        });
      }
      seen.add(node.client_id);
    }
  });

const aggregateOnlyActivitySchema = z
  .object({ kind: z.literal("aggregate_only") })
  .strict();

const liveRoundSchema = z
  .object({
    round: z.number().int().min(1),
    state: liveRoundStateSchema,
    started_at_utc: z.iso.datetime({ offset: true }),
    updated_at_utc: z.iso.datetime({ offset: true }),
    server_observed_elapsed_ms: z.number().nonnegative(),
    selected_client_count: z.number().int().min(2).max(500),
    activity: z.discriminatedUnion("kind", [
      individualNodeActivitySchema,
      aggregateOnlyActivitySchema,
    ]),
  })
  .strict()
  .superRefine((round, context) => {
    if (
      round.activity.kind === "individual_nodes" &&
      round.activity.nodes.length !== round.selected_client_count
    ) {
      context.addIssue({
        code: "custom",
        message: "selected_client_count must match the live node count",
        path: ["selected_client_count"],
      });
    }
  });

export const liveExperimentSnapshotSchema = z
  .object({
    schema_version: z.literal("1.0.0"),
    experiment_id: z.string().uuid().regex(canonicalUuidPattern),
    mode: executionModeSchema,
    run_status: experimentStatusSchema,
    observed_at_utc: z.iso.datetime({ offset: true }),
    current_round: liveRoundSchema.nullable(),
  })
  .strict()
  .superRefine((snapshot, context) => {
    const activity = snapshot.current_round?.activity;
    if (!activity) return;

    const aggregateOnly = snapshot.mode === "flower-secaggplus";
    if (aggregateOnly !== (activity.kind === "aggregate_only")) {
      context.addIssue({
        code: "custom",
        message:
          "live activity kind must match the experiment observability mode",
        path: ["current_round", "activity", "kind"],
      });
    }
  });

export type LiveExperimentSnapshot = z.infer<
  typeof liveExperimentSnapshotSchema
>;

export const experimentUpdateChangeSchema = z.enum([
  "lifecycle",
  "events",
  "artifacts",
]);

export type ExperimentUpdateChange = z.infer<
  typeof experimentUpdateChangeSchema
>;

export const experimentUpdateSchema = z
  .object({
    schema_version: z.literal("1.0.0"),
    experiment_id: z.string().uuid().regex(canonicalUuidPattern),
    cursor: z.string().min(1),
    observed_at_utc: z.iso.datetime({ offset: true }),
    lifecycle_revision: z.number().int().nonnegative(),
    status: experimentStatusSchema,
    changes: z
      .array(experimentUpdateChangeSchema)
      .min(1)
      .max(3)
      .refine((changes) => new Set(changes).size === changes.length, {
        message: "update changes must be unique",
      }),
  })
  .strict();

export type ExperimentUpdate = z.infer<typeof experimentUpdateSchema>;
