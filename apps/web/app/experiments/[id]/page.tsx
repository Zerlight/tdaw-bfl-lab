import { AppShell } from "@/components/app-shell";
import { ExperimentDetail } from "@/components/experiment-detail/experiment-detail";

export default async function ExperimentDetailPage({
  params,
}: {
  params: Promise<{ id: string }>;
}) {
  const { id } = await params;

  return (
    <AppShell active="experiments">
      <ExperimentDetail experimentId={id} />
    </AppShell>
  );
}
