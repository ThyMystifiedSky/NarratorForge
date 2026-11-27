import { useEffect, useRef, useState } from "react";

import type { TrainingMetric } from "@/lib/api";

const HEIGHT = 220;
const PAD = { top: 12, right: 12, bottom: 24, left: 44 };

const SERIES = [
  { split: "train", label: "Training", color: "var(--chart-1)" },
  { split: "val", label: "Held out", color: "var(--chart-2)" },
] as const;

type Point = { step: number; value: number };

/** The diffusion loss over steps: every training step, and the held-out chapters. */
export function LossChart({ metrics }: { metrics: TrainingMetric[] }) {
  const box = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(600);
  const [hover, setHover] = useState<number | null>(null);

  useEffect(() => {
    if (!box.current || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(([entry]) => setWidth(Math.max(240, entry?.contentRect.width ?? 600)));
    observer.observe(box.current);
    return () => observer.disconnect();
  }, []);

  const series = SERIES.map((s) => ({
    ...s,
    points: metrics
      .filter((m) => m.split === s.split && m.name === "loss/diff")
      .map((m): Point => ({ step: m.step, value: m.value }))
      .sort((a, b) => a.step - b.step),
  }));
  const all = series.flatMap((s) => s.points);
  if (all.length === 0) {
    return <p className="text-sm text-muted-foreground">No measurements yet.</p>;
  }

  const lastStep = Math.max(1, ...all.map((p) => p.step));
  const low = Math.min(...all.map((p) => p.value));
  const high = Math.max(...all.map((p) => p.value));
  const room = Math.max((high - low) * 0.08, 0.01);
  const [min, max] = [low - room, high + room];
  const x = (step: number) => PAD.left + (step / lastStep) * (width - PAD.left - PAD.right);
  const y = (value: number) => PAD.top + ((max - value) / (max - min)) * (HEIGHT - PAD.top - PAD.bottom);
  const nearest = (points: Point[], step: number) =>
    points.reduce<Point | undefined>(
      (best, p) => (!best || Math.abs(p.step - step) < Math.abs(best.step - step) ? p : best),
      undefined,
    );
  const ticks = [0, 0.5, 1].map((f) => min + f * (max - min));
  const [train, held] = series;

  return (
    <div ref={box} className="space-y-2">
      <ul className="flex gap-4 text-xs text-muted-foreground">
        {series.map((s) => (
          <li key={s.split} className="flex items-center gap-1.5">
            <span className="inline-block h-0.5 w-4" style={{ background: s.color }} aria-hidden />
            {s.label}
          </li>
        ))}
      </ul>
      <div className="relative">
        <svg
          width={width}
          height={HEIGHT}
          role="img"
          aria-label={`Diffusion loss over ${lastStep + 1} steps; the table below has the values.`}
          className="block max-w-full"
          onPointerMove={(event) => {
            const left = event.currentTarget.getBoundingClientRect().left;
            const f = (event.clientX - left - PAD.left) / (width - PAD.left - PAD.right);
            setHover(Math.round(Math.min(1, Math.max(0, f)) * lastStep));
          }}
          onPointerLeave={() => setHover(null)}
        >
          {ticks.map((tick) => (
            <g key={tick}>
              <line x1={PAD.left} x2={width - PAD.right} y1={y(tick)} y2={y(tick)} className="stroke-border" />
              <text x={PAD.left - 6} y={y(tick) + 4} textAnchor="end" className="fill-muted-foreground text-[11px]">
                {tick.toFixed(2)}
              </text>
            </g>
          ))}
          <text x={PAD.left} y={HEIGHT - 6} className="fill-muted-foreground text-[11px]">
            step 0
          </text>
          <text x={width - PAD.right} y={HEIGHT - 6} textAnchor="end" className="fill-muted-foreground text-[11px]">
            {lastStep}
          </text>
          {series.map((s) => (
            <polyline
              key={s.split}
              fill="none"
              stroke={s.color}
              strokeWidth={2}
              strokeLinejoin="round"
              points={s.points.map((p) => `${x(p.step)},${y(p.value)}`).join(" ")}
            />
          ))}
          {held?.points.map((p) => (
            <circle key={p.step} cx={x(p.step)} cy={y(p.value)} r={4} fill="var(--chart-2)" stroke="var(--card)" strokeWidth={2} />
          ))}
          {hover !== null && (
            <line x1={x(hover)} x2={x(hover)} y1={PAD.top} y2={HEIGHT - PAD.bottom} className="stroke-muted-foreground" />
          )}
        </svg>
        {hover !== null && (
          <div
            className="pointer-events-none absolute top-1 rounded-lg border border-border bg-card px-2 py-1 text-xs shadow"
            style={x(hover) > width / 2 ? { right: width - x(hover) + 8 } : { left: x(hover) + 8 }}
          >
            {series.map((s) => {
              const point = nearest(s.points, hover);
              return (
                point && (
                  <p key={s.split} className="tabular-nums">
                    {s.label}: {point.value.toFixed(3)} <span className="text-muted-foreground">step {point.step}</span>
                  </p>
                )
              );
            })}
          </div>
        )}
      </div>
      <details className="text-xs text-muted-foreground">
        <summary className="cursor-pointer">Table of held-out measurements</summary>
        <table className="mt-1 w-full max-w-sm text-left tabular-nums">
          <thead>
            <tr>
              <th>Step</th>
              <th>Held out</th>
              <th>Training</th>
            </tr>
          </thead>
          <tbody>
            {held?.points.map((p) => (
              <tr key={p.step}>
                <td>{p.step}</td>
                <td>{p.value.toFixed(3)}</td>
                <td>{nearest(train?.points ?? [], p.step)?.value.toFixed(3) ?? "–"}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </details>
    </div>
  );
}
