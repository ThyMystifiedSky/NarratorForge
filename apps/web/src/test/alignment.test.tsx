import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import axe from "axe-core";
import { MemoryRouter } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Alignment, Dataset, Sample } from "@/lib/api";
import AlignmentPage, { snapToWords } from "@/pages/alignment";

// jsdom cannot decode audio, so the waveform is replaced by a stand-in that is ready at once.
const fake = vi.hoisted(() => {
  const region = { setOptions: vi.fn() };
  const regions = { addRegion: vi.fn(() => region), on: vi.fn() };
  const wave = {
    on: vi.fn((event: string, handler: (length: number) => void) => {
      if (event === "ready") handler(7);
    }),
    play: vi.fn(async () => undefined),
    pause: vi.fn(),
    isPlaying: () => false,
    destroy: vi.fn(),
  };
  return { region, regions, wave };
});
vi.mock("wavesurfer.js", () => ({ default: { create: () => fake.wave } }));
vi.mock("wavesurfer.js/dist/plugins/regions.js", () => ({ default: { create: () => fake.regions } }));

const dataset: Dataset = {
  id: "ds-1",
  name: "Invented narrator",
  narrator: null,
  text_source: "ebook",
  sources: [],
  created_at: 0,
  exported_at: 1,
  samples: 2,
  included: 2,
  included_secs: 6,
  validation_secs: 0,
};

function sample(overrides: Partial<Sample> = {}): Sample {
  return {
    id: "s-1",
    position: 3,
    chapter: 0,
    start_secs: 10,
    end_secs: 13,
    text: "The dragon slept.",
    heard: "before the dragon slept",
    corrected: null,
    differences: [{ written: "", heard: "before" }],
    confidence: 0.71,
    rejection: null,
    included: true,
    split: "train",
    ...overrides,
  };
}

const words = [
  { text: " Before", start_secs: 9, end_secs: 9.6, confidence: 0.9, inside: false },
  { text: " the", start_secs: 10.2, end_secs: 10.4, confidence: 0.95, inside: true },
  { text: " dragon", start_secs: 10.45, end_secs: 10.9, confidence: 0.9, inside: true },
  { text: " slept.", start_secs: 11, end_secs: 12.5, confidence: 0.4, inside: true },
  { text: " After", start_secs: 13.3, end_secs: 13.8, confidence: 0.9, inside: false },
];

function alignment(of: Sample): Alignment {
  return { sample: of, window_start: 8, window_end: 15, words, dataset_exported: true };
}

type Call = { url: string; init?: RequestInit };

function serve(calls: Call[]) {
  vi.stubGlobal(
    "fetch",
    vi.fn(async (url: string, init?: RequestInit) => {
      calls.push({ url, init });
      if (url === "/api/datasets") return Response.json({ datasets: [dataset] });
      if (url.startsWith("/api/datasets/ds-1/samples")) {
        return Response.json({ samples: [sample(), sample({ id: "s-2", position: 4, confidence: 0.99 })] });
      }
      const opened = url.match(/^\/api\/samples\/([^/?]+)\/alignment/);
      if (opened) return Response.json(alignment(sample({ id: opened[1] })));
      if (init?.method === "PATCH") return Response.json(sample(JSON.parse(String(init.body))));
      return new Response("not found", { status: 404 });
    }),
  );
}

function show(path = "/alignment") {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[path]}>
        <AlignmentPage />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

function patches(calls: Call[]) {
  return calls.filter((c) => c.init?.method === "PATCH").map((c) => JSON.parse(String(c.init?.body)));
}

beforeEach(() => vi.clearAllMocks());
afterEach(() => vi.unstubAllGlobals());

describe("snapping", () => {
  it("fits the cut around the words it overlaps", () => {
    const snapped = snapToWords(words, 10, 13);
    expect(snapped?.[0]).toBeCloseTo(10.16);
    expect(snapped?.[1]).toBeCloseTo(12.54);
    expect(snapToWords(words, 14, 15)).toBeNull();
  });
});

describe("alignment editor", () => {
  it("lists the least confident samples first and shows the words around the cut", async () => {
    const calls: Call[] = [];
    serve(calls);
    const { container } = show();
    expect(await screen.findByRole("button", { name: "dragon" })).toBeTruthy();
    expect(calls.some((c) => c.url.includes("/samples?") && c.url.includes("order=confidence"))).toBe(true);
    expect(calls.some((c) => c.url === "/api/samples/s-1/alignment?pad=2")).toBe(true);
    // The cut sits two seconds into the padded audio.
    expect(fake.regions.addRegion).toHaveBeenCalledWith(expect.objectContaining({ start: 2, end: 5 }));
    expect(screen.getByText("The dragon slept.", { selector: "dd" })).toBeTruthy();
    expect(screen.getByText("the dragon slept.", { selector: "dd" })).toBeTruthy();
    expect(screen.queryByText("before the dragon slept", { selector: "dd" })).toBeNull();
    const result = await axe.run(container, { rules: { "color-contrast": { enabled: false } } });
    expect(result.violations.map((v) => v.id)).toEqual([]);
  });

  it("snaps the cut to the words and saves it from the keyboard", async () => {
    const calls: Call[] = [];
    serve(calls);
    show();
    await screen.findByRole("button", { name: "dragon" });
    const save = screen.getByRole("button", { name: /Save cut/ });
    expect((save as HTMLButtonElement).disabled).toBe(true);

    fireEvent.keyDown(window, { key: "s" });
    expect(fake.region.setOptions).toHaveBeenLastCalledWith({ start: expect.closeTo(2.16), end: expect.closeTo(4.54) });
    expect(await screen.findByText(/exporting this dataset again/)).toBeTruthy();
    fireEvent.keyDown(window, { key: "Enter" });
    await waitFor(() => expect(patches(calls)).toHaveLength(1));
    const [saved] = patches(calls);
    expect(saved.start_secs).toBeCloseTo(10.16);
    expect(saved.end_secs).toBeCloseTo(12.54);
  });

  it("nudges each end, undoes, and plays a word when clicked", async () => {
    const calls: Call[] = [];
    serve(calls);
    show();
    await screen.findByRole("button", { name: "dragon" });
    fireEvent.keyDown(window, { key: "[" });
    fireEvent.keyDown(window, { key: "'" });
    expect(await screen.findByText(/0:09.95 → 0:13.05/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /Undo changes/ }));
    expect(await screen.findByText(/0:10.00 → 0:13.00/)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "dragon" }));
    expect(fake.wave.play).toHaveBeenLastCalledWith(expect.closeTo(2.45), expect.closeTo(2.9));

    fireEvent.keyDown(window, { key: "x" });
    await waitFor(() => expect(patches(calls)).toEqual([{ included: false }]));
  });

  it("opens a sample linked from the datasets page", async () => {
    const calls: Call[] = [];
    serve(calls);
    show("/alignment?dataset=ds-1&sample=s-9");
    await screen.findByRole("button", { name: "dragon" });
    expect(calls.some((c) => c.url === "/api/samples/s-9/alignment?pad=2")).toBe(true);
    expect(calls.some((c) => c.url === "/api/samples/s-1/alignment?pad=2")).toBe(false);
  });
});
