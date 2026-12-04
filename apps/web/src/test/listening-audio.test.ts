import { expect, it } from "vitest";
import { measurePassage } from "@/lib/listening-audio";

it("measures low and high voiced tones and excludes silence at the ends from internal pauses", () => {
  for (const hz of [80, 210]) {
    const signal = Float32Array.from({ length: 8000 }, (_, i) =>
      (i >= 800 && i < 3200) || (i >= 4800 && i < 7200) ? 0.3 * Math.sin((2 * Math.PI * hz * i) / 8000) : 0,
    );
    const stats = measurePassage(signal);
    expect(stats.pitch).toBeDefined();
    expect(Math.abs((stats.pitch ?? 0) - hz)).toBeLessThan(5);
    expect(stats.pauseSeconds).toBeCloseTo(0.2);
    expect(stats.rms).toBeCloseTo(0.3 / Math.sqrt(2), 2);
  }
  expect(measurePassage(new Float32Array(8000)).pitch).toBeUndefined();
});
