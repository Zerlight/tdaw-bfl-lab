import { AppShell } from "@/components/app-shell";
import { ExperimentsOverview } from "@/components/experiments/experiments-overview";

export default function HomePage() {
  return (
    <AppShell active="experiments">
      <ExperimentsOverview />
    </AppShell>
  );
}
