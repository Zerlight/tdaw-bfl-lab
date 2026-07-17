import { Card, CardContent } from "@/components/ui/card";
import type { MetricPoint } from "@/lib/types";

export function StatusCards({ metrics }: { metrics: MetricPoint[] }) {
  const latest = metrics.at(-1);
  const cards = [
    [
      "Global accuracy",
      latest ? `${(latest.accuracy * 100).toFixed(1)}%` : "—",
    ],
    ["Validation/test loss", latest?.loss.toFixed(3) ?? "—"],
    [
      "Malicious weight mass",
      latest ? `${(latest.maliciousWeightMass * 100).toFixed(1)}%` : "—",
    ],
    ["False-positive rate", latest ? `${(latest.fpr * 100).toFixed(1)}%` : "—"],
  ];
  return (
    <div className="dashboard-grid metrics-grid">
      {cards.map(([label, value]) => (
        <Card key={label}>
          <CardContent>
            <div className="metric-label">{label}</div>
            <div className="metric-value">{value}</div>
          </CardContent>
        </Card>
      ))}
    </div>
  );
}
