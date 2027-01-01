import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import axe from "axe-core";
import { MemoryRouter } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { FlaggedSegment, ProductionSummary, Review, WordCheck } from "@/lib/api";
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

const wordCheck: WordCheck = {
  word: "Esmira",
  spoken: null,
  accepted: ["esmira"],
  readings: [
    { key: "esmira", heard: "Esmira", count: 1, accepted: true },
    { key: "hismira", heard: "his Mira", count: 1, accepted: false },
  ],
  passages: [
    {
      segment_id: "seg-1",
      production_id: PRODUCTION,
      position: 4,
      chapter_title: "Chapter One",
      text: "He looked at Esmira, then left.",
      original_text: null,
      status: "passed",
      takes_asked: 0,
      occurrences: [{ heard: "his Mira", start_secs: 0.9, end_secs: 1.4 }],
      verdict: null,
      right: false,
    },
    {
      segment_id: "seg-9",
      production_id: PRODUCTION,
      position: 9,
      chapter_title: "Chapter One",
      text: "Esmira smiled.",
      original_text: null,
      status: "passed",
      takes_asked: 1,
      occurrences: [{ heard: "Esmira", start_secs: 0, end_secs: 0.5 }],
      verdict: null,
      right: true,
    },
  ],
  unheard: 0,
  wrong: 1,
  job: null,
};

function serve(data: Review, calls: Call[], checks: WordCheck[] = []) {
  vi.stubGlobal(
    "fetch",
    vi.fn(async (url: string, init?: RequestInit) => {
      calls.push({ url, init });
      if (url.endsWith("/word-checks") && !init?.method)
        return new Response(
          JSON.stringify(checks.map((c) => ({ word: c.word, spoken: c.spoken, passages: c.passages.length, unheard: c.unheard, wrong: c.wrong }))),
        );
      if (url.includes("/narrator-says?word="))
        return new Response(
          JSON.stringify([
            { sample_id: "s-1", dataset: "Book One", text: "Esmira laughed.", occurrence: { heard: "Esmira", start_secs: 0.1, end_secs: 0.6 } },
          ]),
        );
      const one = checks.find((c) => url.endsWith(`/word-checks/${c.word}`));
      if (one && (!init?.method || init.method === "PUT")) return new Response(JSON.stringify(one));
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
  it("shows plain ebook text and keeps the original visible while editing", async () => {
    const original = "RUMMMBLE!";
    serve(review({ flagged: [flagged({}), flagged({ id: "seg-2", original_text: original, text: "Rumble!" })] }), []);
    show();
    const source = () => screen.getByRole("region", { name: "Ebook text" });
    await screen.findByText(/1 of 2/);
    expect(source().querySelector("p")?.textContent).toBe(flagged({}).text);
    expect(source().querySelector("ins, del, mark")).toBeNull();
    fireEvent.keyDown(window, { key: "ArrowRight" });
    expect(source().querySelector("p")?.textContent).toBe(original);
    fireEvent.keyDown(window, { key: "e" });
    fireEvent.change(screen.getByLabelText("Passage text"), { target: { value: "A rumble!" } });
    expect(source().querySelector("p")?.textContent).toBe(original);
  });

  it("marks what was missing, heard differently and added", () => {
    render(<Marked parts={flagged({}).parts} />);
    expect(screen.getByText("+his").tagName).toBe("INS");
    expect(screen.getByTitle('Heard as "mira"')).toBeTruthy();
  });

  it("plays the earlier narrator sample for an unfamiliar reading", async () => {
    serve(review({ flagged: [flagged({ quality_issue: { message: "Check Tarvel.", sample_id: "source" } })] }), []);
    show();
    expect(await screen.findByText("Check Tarvel.")).toBeTruthy();
    expect(screen.getByLabelText("Earlier narrator sample").getAttribute("src")).toContain("source");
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
    fireEvent.click(await screen.findByRole("tab", { name: /names and pronunciation/i }));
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

  it("starts listening for a name from the names list", async () => {
    const calls: Call[] = [];
    serve(review(), calls);
    show();
    fireEvent.click(await screen.findByRole("tab", { name: /names and pronunciation/i }));
    fireEvent.click(await screen.findByRole("button", { name: "Check how Esmira sounds everywhere" }));
    await waitFor(() => {
      const started = calls.find((c) => c.url.endsWith("/word-checks") && c.init?.method === "POST");
      expect(JSON.parse(String(started?.init?.body))).toEqual({ word: "Esmira", retake_rounds: 0 });
    });
  });

  it("lets a person mark a take and retake what sounds wrong", async () => {
    const calls: Call[] = [];
    serve(review(), calls, [wordCheck]);
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const { container } = render(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={["/quality?tab=words&word=Esmira"]}>
          <QualityPage />
        </MemoryRouter>
      </QueryClientProvider>,
    );
    expect(await screen.findByText("1 sound wrong")).toBeTruthy();
    fireEvent.click(await screen.findByRole("button", { name: /hear the narrator say it/i }));
    await waitFor(() => expect(container.querySelector("audio")?.getAttribute("src")).toBe("/api/samples/s-1/audio"));
    fireEvent.click(screen.getByRole("button", { name: "Stop" }));
    expect(screen.getByRole("checkbox", { name: "his Mira" })).toHaveProperty("checked", false);
    expect(screen.getByRole("button", { name: /play all 2 in a row/i })).toBeTruthy();
    const [, secondWrong] = screen.getAllByTitle("Sounds wrong");
    if (!secondWrong) throw new Error("no second passage");
    fireEvent.click(secondWrong);
    await waitFor(() => {
      const marked = calls.find((c) => c.url.endsWith("/word-checks/Esmira/passages/seg-9"));
      expect(JSON.parse(String(marked?.init?.body))).toEqual({ takes_asked: 1, verdict: "wrong" });
    });
    fireEvent.click(screen.getByRole("checkbox", { name: "his Mira" }));
    await waitFor(() => {
      const accepted = calls.find((c) => c.url.endsWith("/word-checks/Esmira") && c.init?.method === "PUT");
      expect(JSON.parse(String(accepted?.init?.body))).toEqual({ accepted: ["esmira", "hismira"] });
    });
    fireEvent.click(screen.getByRole("button", { name: /new takes for 1 passage/i }));
    await waitFor(() => {
      const started = calls.find((c) => c.url.endsWith("/word-checks") && c.init?.method === "POST");
      expect(JSON.parse(String(started?.init?.body))).toEqual({ word: "Esmira", retake_rounds: 5 });
    });
    const result = await axe.run(container, { rules: { "color-contrast": { enabled: false } } });
    expect(result.violations.map((v) => v.id)).toEqual([]);
  });

  it("says when nothing is left and passes automated accessibility checks", async () => {
    serve(review({ flagged: [], counts: { ...counts, needs_review: 0 } }), []);
    const { container } = show();
    expect(await screen.findByText(/Nothing is waiting for you/)).toBeTruthy();
    const result = await axe.run(container, { rules: { "color-contrast": { enabled: false } } });
    expect(result.violations.map((v) => v.id)).toEqual([]);
  });
});
