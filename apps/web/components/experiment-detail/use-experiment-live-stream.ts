"use client";

import { useEffect, useRef } from "react";
import useSWRSubscription from "swr/subscription";

import { experimentUpdatesUrl } from "@/lib/api";
import {
  experimentUpdateSchema,
  type ExperimentUpdate,
} from "@/lib/live-types";

export type LiveConnectionState =
  "idle" | "connecting" | "connected" | "fallback";

type StreamSignal = {
  connection: "connected" | "fallback";
  cursor?: string;
};

export function useExperimentLiveStream({
  enabled,
  experimentId,
  onConnectionChange,
  onOpen,
  onUpdate,
}: {
  enabled: boolean;
  experimentId: string;
  onConnectionChange: (connection: LiveConnectionState) => void;
  onOpen: () => void;
  onUpdate: (update: ExperimentUpdate) => void;
}) {
  const onOpenRef = useRef(onOpen);
  const onUpdateRef = useRef(onUpdate);
  useEffect(() => {
    onOpenRef.current = onOpen;
    onUpdateRef.current = onUpdate;
  }, [onOpen, onUpdate]);

  const { data, error } = useSWRSubscription<
    StreamSignal,
    Error,
    string | null
  >(
    enabled ? experimentUpdatesUrl(experimentId) : null,
    (url, { next }) => {
      const source = new EventSource(url);
      let lastCursor: string | undefined;

      source.onopen = () => {
        next(null, { connection: "connected", cursor: lastCursor });
        onOpenRef.current();
      };
      const handleUpdate = (event: MessageEvent<string>) => {
        try {
          const decoded: unknown = JSON.parse(event.data);
          const update = experimentUpdateSchema.parse(decoded);
          if (update.experiment_id !== experimentId) {
            throw new Error(
              `Live update belongs to ${update.experiment_id}, expected ${experimentId}`,
            );
          }
          if (update.cursor === lastCursor) return;
          lastCursor = update.cursor;
          onUpdateRef.current(update);
          next(null, { connection: "connected", cursor: lastCursor });
        } catch (cause) {
          source.close();
          next(null, { connection: "fallback", cursor: lastCursor });
          next(
            new Error("Live update did not match the control API contract", {
              cause,
            }),
          );
        }
      };
      source.addEventListener("experiment-update", handleUpdate);
      source.onerror = () => {
        next(null, { connection: "fallback", cursor: lastCursor });
      };

      return () => {
        source.removeEventListener("experiment-update", handleUpdate);
        source.close();
      };
    },
    {
      revalidateOnFocus: false,
      revalidateOnReconnect: false,
    },
  );

  const connection: LiveConnectionState = !enabled
    ? "idle"
    : (data?.connection ?? "connecting");
  useEffect(() => {
    onConnectionChange(connection);
  }, [connection, onConnectionChange]);

  return { connection, error };
}
