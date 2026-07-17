import type { ClientDecision, MetricPoint } from "@/lib/types";

export const demoMetrics: MetricPoint[] = Array.from(
  { length: 20 },
  (_, index) => {
    const round = index + 1;
    return {
      round,
      accuracy: Math.min(0.98, 0.73 + 0.24 * (1 - Math.exp(-round / 5))),
      loss: 0.95 * Math.exp(-round / 5) + 0.08,
      maliciousWeightMass: Math.max(0.015, 0.18 * Math.exp(-round / 3)),
      fpr: round < 3 ? 0.1 : 0,
      aggregationMs: 3.2 + (round % 4) * 0.35,
    };
  },
);

export const demoClients: ClientDecision[] = Array.from(
  { length: 10 },
  (_, index) => {
    const malicious = index === 3 || index === 8;
    return {
      clientId: `client-${String(index).padStart(2, "0")}`,
      malicious,
      attack: malicious ? "sign_flip" : "none",
      accepted: !malicious,
      anomaly: malicious ? 0.91 - index * 0.01 : 0.04 + index * 0.006,
      innovation: malicious ? 0.31 : -0.02,
      trust: malicious ? 0.16 : 0.88 - index * 0.008,
      weight: malicious ? 0 : 0.125,
      validationDelta: malicious ? 0.73 : -0.015,
    };
  },
);

function digitSeven(variant: number): number[] {
  return Array.from({ length: 14 * 14 }, (_, index) => {
    const row = Math.floor(index / 14);
    const column = index % 14;
    const top = row >= 2 && row <= 3 && column >= 3 && column <= 11;
    const diagonal =
      row >= 3 &&
      row <= 11 &&
      Math.abs(column - (12 - Math.floor(row * 0.65))) <= 1;
    const noise = ((row * 17 + column * 13 + variant * 7) % 31) / 180;
    return Math.min(1, (top || diagonal ? 0.72 + variant * 0.04 : 0) + noise);
  });
}

export const demoDigits = Array.from({ length: 5 }, (_, index) => ({
  id: `sample-${index}`,
  label: 7,
  clientId: `client-${String(index).padStart(2, "0")}`,
  pixels: digitSeven(index),
}));
