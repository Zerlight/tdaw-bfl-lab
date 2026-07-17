import type { CSSProperties } from "react";

import { Card, CardContent, CardHeader } from "@/components/ui/card";

export function DigitSamples({
  samples,
}: {
  samples: Array<{
    id: string;
    label: number;
    clientId: string;
    pixels: number[];
  }>;
}) {
  return (
    <Card>
      <CardHeader>
        <h2 className="card-title">MNIST sample inspection</h2>
        <div className="muted">
          Demo pixels only; the real endpoint should return a tiny approved
          sample.
        </div>
      </CardHeader>
      <CardContent>
        <div className="digit-row">
          {samples.map((sample) => (
            <div className="digit-card" key={sample.id}>
              <div
                className="digit-canvas"
                role="img"
                aria-label={`Digit ${sample.label}`}
              >
                {sample.pixels.map((pixel, index) => (
                  <span
                    className="digit-pixel"
                    // A CSS custom property keeps 196 tiny elements simple and avoids canvas state.
                    style={{ "--pixel-opacity": pixel } as CSSProperties}
                    key={`${sample.id}-${index}`}
                  />
                ))}
              </div>
              <div>
                <strong>{sample.label}</strong> ·{" "}
                <span className="muted">{sample.clientId}</span>
              </div>
            </div>
          ))}
        </div>
      </CardContent>
    </Card>
  );
}
