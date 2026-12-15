import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import axe from "axe-core";
import { MemoryRouter } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { FlaggedSegment, ProductionSummary, Review } from "@/lib/api";
import QualityPage, { Marked } from "@/pages/quality";

const PRODUCTION = "prod-1";

function flagged(overrides: Partial<FlaggedSegment>): FlaggedSegment {
  return {
    id: "seg-1",
    production_id: PRODUCTION,
    position: 4,
    chapter_title: "Chapter One",
    text: "He looked at Esmira, then left.",
    speaker: null,
    status: "needs_review",
    audio: "000004-0.wav",
    duration_secs: 3,
    heard: "he looked at his mira then left",
    error: null,
    takes_asked: 0,
    review_note: null,
    original_text: null,
    spoken: null,
    parts: [
      { text: "He looked at ", mark: "same" },
      { text: "his", mark: "added" },
      { text: "Esmira", mark: "changed", heard: "mira" },
      { text: ", then left.", mark: "same" },
    ],
    errors: 2,
    ...overrides,
  };
}

const counts = {
  total: 10,
  pending: 0,
  passed: 8,
  needs_review: 2,
  not_checked: 0,
  failed: 0,
  duration_secs: 30,
  pending_chars: 0,
};

function review(overrides: Partial<Review> = {}): Review {
  return {
    counts,
    flagged: [
      flagged({}),
      flagged({ id: "seg-2", position: 7, text: "Rumble!", spoken: "Rumble!", parts: [{ text: "Rumble!", mark: "missing" }] }),
    ],
    kept: 0,
    outdated_readings: 0,
    settled_by_names: 3,
    edited: 0,
    names: [
      { name: "Esmira", count: 12, spoken: null, example: { segment_id: "seg-9", takes_asked: 0 } },
      { name: "Stormwarden", count: 7, spoken: "Storm-warden", example: null },
    ],
    pronunciations: [{ written: "Stormwarden", spoken: "Storm-warden" }],
    render_job: null,
    export_job: null,
    ...overrides,
  };
}

const summary = {
  production: { id: PRODUCTION, title: "Book Fifteen", narrator: "N", settings: { provider: "x", voice: null }, created_at: 0 },
  voices: [],
  voice_preview_text: "",
  counts,
  render_job: null,
  export_job: null,
  files: [],
  folder: "",
} as ProductionSummary;

type Call = { url: string; init?: RequestInit };

function serve(data: Review, calls: Call[]) {
  vi.stubGlobal(
    "fetch",
    vi.fn(async (url: string, init?: RequestInit) => {
      calls.push({ url, init });
      if (url === "/api/productions") return new Response(JSON.stringify({ productions: [summary] }));
      if (url.endsWith("/review")) return new Response(JSON.stringify(data));
      if (url.includes("/segments?")) return new Response(JSON.stringify({ segments: [] }));
      if (url.endsWith("/pronunciations")) return new Response(JSON.stringify({ redone: 12 }));
      return new Response(JSON.stringify({ id: "job-1", status: "queued" }));
    }),
  );
}

function show() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={["/quality"]}>
        <QualityPage />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  // jsdom cannot play audio.
  vi.spyOn(window.HTMLMediaElement.prototype, "play").mockImplementation(() => Promise.resolve());
  vi.spyOn(window.HTMLMediaElement.prototype, "pause").mockImplementation(() => undefined);
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("quality review", () => {
  it("marks what was missing, heard differently and added", () => {
    render(<Marked parts={flagged({}).parts} />);
    expect(screen.getByText("+his").tagName).toBe("INS");
    expect(screen.getByTitle('Heard as "mira"')).toBeTruthy();
  });

  it("shows the worst passage first and keeps it with one key", async () => {
    const calls: Call[] = [];
    serve(review(), calls);
    show();
    expect(await screen.findByText(/1 of 2, worst first/)).toBeTruthy();
    expect(screen.getByText("3 settled by names")).toBeTruthy();
    fireEvent.keyDown(window, { key: "k" });
    await waitFor(() =>
      expect(calls.some((c) => c.url === `/api/productions/${PRODUCTION}/segments/seg-1/keep`)).toBe(true),
    );
  });

  it("asks for a new take with R and moves on with the arrow keys", async () => {
    const calls: Call[] = [];
    serve(review(), calls);
    show();
    await screen.findByText(/1 of 2/);
    fireEvent.keyDown(window, { key: "ArrowRight" });
    expect(await screen.findByText(/2 of 2/)).toBeTruthy();
    fireEvent.keyDown(window, { key: "r" });
    await waitFor(() => {
      const redo = calls.find((c) => c.url === `/api/productions/${PRODUCTION}/segments/seg-2`);
      expect(redo?.init?.method).toBe("PATCH");
    });
  });

  it("only includes older passes when selected, even with no flags left", async () => {
    const calls: Call[] = [];
    serve(review({ counts: { ...counts, needs_review: 0 }, flagged: [], outdated_readings: 3 }), calls);
    show();
    const button = await screen.findByRole("button", { name: /fix automatically/i });
    expect(button.hasAttribute("disabled")).toBe(true);
    fireEvent.click(screen.getByRole("checkbox", { name: /also regenerate 3/i }));
    fireEvent.click(button);
    await waitFor(() => expect(calls.some((c) => c.url.endsWith("/fix?include_outdated=true"))).toBe(true));
  });

  it("starts the automatic fix from one button", async () => {
    const calls: Call[] = [];
    serve(review(), calls);
    show();
    fireEvent.click(await screen.findByRole("button", { name: /fix automatically/i }));
    await waitFor(() => expect(calls.some((c) => c.url === `/api/productions/${PRODUCTION}/fix`)).toBe(true));
  });

  it("saves a respelling together with the ones already kept", async () => {
    const calls: Call[] = [];
    serve(review(), calls);
    show();
    fireEvent.change(await screen.findByLabelText("Say Esmira as"), { target: { value: "Ez-meera" } });
    fireEvent.click(screen.getByRole("button", { name: /save respellings/i }));
    await waitFor(() => {
      const saved = calls.find((c) => c.url.endsWith("/pronunciations"));
      expect(JSON.parse(String(saved?.init?.body))).toEqual({
        pronunciations: [
          { written: "Stormwarden", spoken: "Storm-warden" },
          { written: "Esmira", spoken: "Ez-meera" },
        ],
      });
    });
    expect(await screen.findByText(/12 passages are being generated again/)).toBeTruthy();
  });

  it("says when nothing is left and passes automated accessibility checks", async () => {
    serve(review({ flagged: [], counts: { ...counts, needs_review: 0 } }), []);
    const { container } = show();
    expect(await screen.findByText(/Nothing is waiting for you/)).toBeTruthy();
    const result = await axe.run(container, { rules: { "color-contrast": { enabled: false } } });
    expect(result.violations.map((v) => v.id)).toEqual([]);
  });
});
