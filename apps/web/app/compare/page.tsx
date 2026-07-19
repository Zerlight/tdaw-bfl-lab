import { AppShell } from "@/components/app-shell";
import { CompareView } from "@/components/compare/compare-view";

export default async function ComparePage({
  searchParams,
}: {
  searchParams: Promise<{ ids?: string | string[] }>;
}) {
  const params = await searchParams;
  const rawIds = Array.isArray(params.ids) ? params.ids[0] : params.ids;
  const ids = rawIds
    ?.split(",")
    .map((id) => id.trim())
    .filter(Boolean);

  return (
    <AppShell active="compare">
      <CompareView ids={ids ?? []} />
    </AppShell>
  );
}
