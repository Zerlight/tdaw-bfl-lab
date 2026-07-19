import { Archive, FileText } from "lucide-react";
import { Fragment } from "react";

import { Badge } from "@/components/ui/badge";
import {
  Card,
  CardAction,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";
import type { ArtifactMetadata } from "@/lib/types";
import { errorMessage, formatBytes } from "./formatters";

export function ArtifactMetadataPanel({
  artifacts,
  error,
}: {
  artifacts: ArtifactMetadata[] | undefined;
  error?: unknown;
}) {
  if (!artifacts && !error) {
    return <Skeleton className="h-72" />;
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle render={<h2 />}>Run artifacts</CardTitle>
        <CardDescription>
          Allowlisted basenames, media types, and sizes
        </CardDescription>
        <CardAction>
          <Badge variant="outline">Metadata only</Badge>
        </CardAction>
      </CardHeader>
      <CardContent className="flex flex-col gap-4">
        {!artifacts ? (
          <Empty className="py-10 md:py-10">
            <EmptyHeader>
              <EmptyMedia variant="icon">
                <Archive aria-hidden="true" />
              </EmptyMedia>
              <EmptyTitle>Artifact metadata unavailable</EmptyTitle>
              <EmptyDescription>{errorMessage(error)}</EmptyDescription>
            </EmptyHeader>
          </Empty>
        ) : artifacts.length === 0 ? (
          <Empty className="py-10 md:py-10">
            <EmptyHeader>
              <EmptyMedia variant="icon">
                <Archive aria-hidden="true" />
              </EmptyMedia>
              <EmptyTitle>No artifacts indexed yet</EmptyTitle>
              <EmptyDescription>
                Metadata appears after a run reserves its artifact directory.
              </EmptyDescription>
            </EmptyHeader>
          </Empty>
        ) : (
          <ul className="flex flex-col gap-3">
            {artifacts.map((artifact, index) => (
              <Fragment key={artifact.name}>
                <li className="flex items-center gap-3">
                  <Badge aria-hidden="true" size="lg" variant="secondary">
                    <FileText data-icon="inline-start" />
                  </Badge>
                  <div className="min-w-0 flex-1">
                    <p className="truncate font-mono font-medium text-sm">
                      {artifact.name}
                    </p>
                    <p className="text-muted-foreground text-xs">
                      {artifact.media_type}
                    </p>
                  </div>
                  <span className="shrink-0 font-mono text-muted-foreground text-xs tabular-nums">
                    {formatBytes(artifact.size_bytes)}
                  </span>
                </li>
                {index < artifacts.length - 1 ? <Separator /> : null}
              </Fragment>
            ))}
          </ul>
        )}
        <Separator />
        <p className="text-muted-foreground text-xs leading-relaxed">
          The control API does not expose filesystem paths or artifact contents
          through this endpoint, so this page does not offer unverified download
          links.
        </p>
      </CardContent>
    </Card>
  );
}
