import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import axe from "axe-core";
import { MemoryRouter } from "react-router";
import { describe, expect, it, vi } from "vitest";

import { App } from "@/app";
import { speechSchema } from "@/lib/speech-schema";
import { formatDuration, formatMib } from "@/lib/utils";

const model = {
  spec: {
    id: "voxcpm2",
    display_name: "VoxCPM2 2B",
    repo: "openbmb/VoxCPM2",
    revision: "0123456789abcdef",
    weights_license: "Apache-2.0",
    sample_rate: 48000,
    files: [{ name: "model.safetensors", size: 1024 * 1024 }],
  },
  installed: false,
  verified: false,
  source: null,
  path: null,
};

const provider = {
  id: "voxcpm2-native",
  display_name: "VoxCPM2",
  model_id: "voxcpm2",
  capabilities: { synthesis: true, training: false },
  estimated_vram_mib: 9216,
  available: true,
  unavailable_reason: null,
  loaded: false,
};

const responses: Record<string, unknown> = {
  "/api/dashboard": {
    library: { recordings: 0, total_duration_secs: 0, books: 0 },
    generations: { count: 0, total_duration_secs: 0 },
    job_counts: { queued: 0, running: 0, succeeded: 0, failed: 0, cancelled: 0, interrupted: 0 },
    recent_jobs: [],
    models: [model],
    providers: [provider],
  },
  "/api/system": {
    host: {
      os: "Test OS",
      cpu: "Test CPU",
      logical_cpus: 8,
      memory_total_mib: 1000,
      memory_used_mib: 500,
      disk_total_mib: 2048,
      disk_free_mib: 1024,
    },
    tools: [],
    data_dir: "/data",
    models_dir: "/data/models",
  },
  "/api/gpus": { available: false, error: "no NVML", driver_version: null, cuda_driver_version: null, gpus: [] },
  "/api/providers": {
    providers: [provider],
    transcriber: {
      model_id: "whisper-large-v3",
      available: false,
      unavailable_reason: "the transcription model is not installed",
      loaded: false,
    },
  },
  "/api/models": { models: [model] },
  "/api/nodes": { nodes: [], using: null, version: "0.1.0" },
  "/api/jobs?limit=100": { jobs: [] },
  "/api/library/roots": { roots: ["D:\\Audio"], removable: [], can_edit: true, config_file: "config.toml" },
  "/api/library/recordings": { recordings: [] },
  "/api/library/books": { books: [] },
  "/api/datasets": { datasets: [] },
  "/api/productions": { productions: [] },
  "/api/training": {
    runs: [],
    available: true,
    unavailable_reason: null,
    defaults: {
      steps: 1000,
      batch_size: 4,
      grad_accum_steps: 4,
      learning_rate: 0.0001,
      lora_rank: 32,
      lora_alpha: 32,
      save_interval: 250,
      valid_interval: 250,
    },
  },
  "/api/generations?limit=25": { generations: [] },
};

function mockApi(override?: (url: string, init?: RequestInit) => Response | undefined) {
  const fetchMock = vi.fn(async (url: string, init?: RequestInit) => {
    const custom = override?.(url, init);
    if (custom) return custom;
    return Response.json(responses[url] ?? {}, { status: url in responses ? 200 : 404 });
  });
  vi.stubGlobal("fetch", fetchMock);
  return fetchMock;
}

function renderAt(path: string) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[path]}>
        <App />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

async function violations(container: Element) {
  // jsdom has no layout, so contrast cannot be computed here.
  const result = await axe.run(container, { rules: { "color-contrast": { enabled: false } } });
  return result.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.html).join(", ")}`);
}

describe("application", () => {
  it("shows real data", async () => {
    mockApi();
    const { container } = renderAt("/");
    expect(await screen.findByText("Not installed")).toBeTruthy();
    expect(await violations(container)).toEqual([]);
  });

  it("says what to do next and where each audiobook stands", async () => {
    const production = {
      production: { id: "p-1", title: "The Long Road", narrator: "N", settings: { provider: "x", voice: null }, created_at: 0 },
      voices: [],
      voice_preview_text: "",
      counts: { total: 10, pending: 0, needs_review: 3, failed: 0, duration_secs: 60, pending_chars: 0 },
      render_job: null,
      export_job: null,
      files: [],
      folder: "",
    };
    mockApi((url) => (url === "/api/productions" ? Response.json({ productions: [production] }) : undefined));
    const { container } = renderAt("/");
    expect(await screen.findByText("Getting started")).toBeTruthy();
    expect(screen.getByRole("link", { name: "Download the speech model" }).getAttribute("href")).toBe("/models");
    const open = await screen.findByRole("link", { name: "Open The Long Road: 3 passages to review" });
    expect(open.getAttribute("href")).toBe("/quality?production=p-1");
    expect(screen.getByText("Make an audiobook", { selector: "p" })).toBeTruthy();
    expect(await violations(container)).toEqual([]);
  });

  it("has a page for every navigation entry", async () => {
    mockApi();
    renderAt("/narrators");
    expect(await screen.findByRole("heading", { level: 1, name: "Narrators" })).toBeTruthy();
    expect(screen.queryByText(/soon/i)).toBeNull();
  });

  it("validates and submits a generation request", async () => {
    const fetchMock = mockApi((url, init) =>
      url === "/api/speech" && init?.method === "POST" ? Response.json({ id: "1" }, { status: 202 }) : undefined,
    );
    const { container } = renderAt("/speech");
    const button = await screen.findByRole("button", { name: /Generate speech/ });
    fireEvent.click(button);
    expect(await screen.findByText("Enter some text.")).toBeTruthy();
    expect(fetchMock.mock.calls.some(([url]) => url === "/api/speech")).toBe(false);

    fireEvent.change(screen.getByLabelText("Text"), { target: { value: " A line. " } });
    fireEvent.click(button);
    await waitFor(() => {
      const call = fetchMock.mock.calls.find(([url]) => url === "/api/speech");
      expect(JSON.parse(String(call?.[1]?.body))).toEqual({ text: "A line." });
    });
    expect(await violations(container)).toEqual([]);
  });

  it("asks for a token when the server requires one", async () => {
    mockApi(() => Response.json({ error: { code: "unauthorized", message: "no" } }, { status: 401 }));
    renderAt("/");
    expect(await screen.findByLabelText("API token")).toBeTruthy();
  });

  it("surfaces server error messages", async () => {
    mockApi((url) =>
      url === "/api/models"
        ? Response.json({ error: { code: "internal", message: "disk is on fire" } }, { status: 500 })
        : undefined,
    );
    renderAt("/models");
    expect(await screen.findByText("disk is on fire")).toBeTruthy();
  });
});

describe("library", () => {
  const entry = (name: string, imported: boolean) => ({
    name,
    path: `D:\\Audio\\${name}`,
    kind: "audio",
    size_bytes: 2048,
    imported,
  });

  it("imports every new file in a folder and skips those already there", async () => {
    const fetchMock = mockApi((url, init) => {
      if (url.startsWith("/api/library/browse")) {
        return Response.json({ entries: [entry("a.m4b", false), entry("b.m4b", false), entry("c.m4b", true)] });
      }
      return init?.method === "POST" ? Response.json({ id: "1" }, { status: 202 }) : undefined;
    });
    const { container } = renderAt("/library");
    fireEvent.click(await screen.findByRole("button", { name: /Audio/ }));
    fireEvent.click(await screen.findByRole("checkbox", { name: "Select all new files (2)" }));
    fireEvent.click(screen.getByRole("button", { name: "Import 2 selected" }));
    await waitFor(() => {
      const sent = fetchMock.mock.calls
        .filter(([, init]) => init?.method === "POST")
        .map(([, init]) => JSON.parse(String(init?.body)));
      expect(sent).toEqual([
        { kind: "audio", path: "D:\\Audio\\a.m4b", copy: false },
        { kind: "audio", path: "D:\\Audio\\b.m4b", copy: false },
      ]);
    });
    expect(await violations(container)).toEqual([]);
  });

  it("adds a folder chosen in the app", async () => {
    const roots = { roots: [], removable: [], can_edit: true, config_file: "config.toml" };
    const fetchMock = mockApi((url, init) => {
      if (url === "/api/library/roots") {
        return Response.json(init?.method === "POST" ? { ...roots, roots: ["D:\\"] } : roots);
      }
      if (url === "/api/library/folders?path=") {
        return Response.json({ folders: [{ name: "Books", path: "D:\\Books" }] });
      }
      if (url.startsWith("/api/library/folders")) return Response.json({ folders: [] });
      return undefined;
    });
    const { container } = renderAt("/library");
    fireEvent.click(await screen.findByRole("button", { name: "Add folder" }));
    fireEvent.click(await screen.findByRole("button", { name: "Books" }));
    expect(await violations(container)).toEqual([]);
    fireEvent.click(screen.getByRole("button", { name: "Use this folder" }));
    await waitFor(() => {
      const call = fetchMock.mock.calls.find(([, init]) => init?.method === "POST");
      expect(JSON.parse(String(call?.[1]?.body))).toEqual({ path: "D:\\Books" });
    });
  });

  it("offers no folder picker when the server is open to the network", async () => {
    mockApi((url) =>
      url === "/api/library/roots"
        ? Response.json({ roots: [], removable: [], can_edit: false, config_file: "C:/x/config.toml" })
        : undefined,
    );
    renderAt("/library");
    expect(await screen.findByText("C:/x/config.toml")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Add folder" })).toBeNull();
  });

  it("shows each book's next step and links matching ebooks", async () => {
    const book = { id: "b2", title: "Shore 2", authors: [], language: "en", words: 5, chapter_count: 1 };
    const recording = {
      id: "r2",
      title: "Shore 2",
      author: null,
      narrator: "A. Reader",
      duration_secs: 3600,
      size_bytes: 1,
      managed: false,
      book_id: null,
      imported_at: 0,
    };
    const fetchMock = mockApi((url, init) => {
      if (url === "/api/library/recordings") {
        return Response.json({
          recordings: [recording],
          transcribed_chapters: { r2: 1 },
          chapter_counts: { r2: 4 },
        });
      }
      if (url === "/api/library/books") return Response.json({ books: [book] });
      return init?.method === "PUT" ? Response.json({ ok: true }) : undefined;
    });
    const { container } = renderAt("/library");
    expect(await screen.findByText("Transcribed 1 of 4 chapters")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Transcribe Shore 2" }).textContent).toBe("Continue");
    expect(await violations(container)).toEqual([]);
    fireEvent.click(screen.getByRole("button", { name: "Link it" }));
    await waitFor(() => {
      const call = fetchMock.mock.calls.find(([, init]) => init?.method === "PUT");
      expect([call?.[0], JSON.parse(String(call?.[1]?.body))]).toEqual([
        "/api/library/recordings/r2/book",
        { book_id: "b2" },
      ]);
    });
  });
});

describe("datasets", () => {
  const dataset = {
    id: "d1",
    name: "Series",
    narrator: "A Reader",
    text_source: "ebook",
    sources: [],
    created_at: 0,
    exported_at: null,
    samples: 1,
    included: 0,
    included_secs: 0,
    validation_secs: 0,
  };
  const sample = {
    id: "s1",
    position: 0,
    chapter: 0,
    start_secs: 1,
    end_secs: 5,
    text: "The old wall.",
    heard: "The ancient wall.",
    corrected: null,
    differences: [{ written: "old", heard: "ancient" }],
    confidence: 0.66,
    rejection: "low_confidence",
    included: false,
    split: "train",
  };

  it("shows why a sample was held back and records the review", async () => {
    const fetchMock = mockApi((url, init) => {
      if (url === "/api/datasets") return Response.json({ datasets: [dataset] });
      if (url.startsWith("/api/datasets/d1/samples")) return Response.json({ samples: [sample] });
      if (init?.method === "PATCH") return Response.json({ ...sample, included: true });
      return undefined;
    });
    const { container } = renderAt("/datasets");
    expect(await screen.findByText("low text match")).toBeTruthy();
    expect(screen.getByText(/book “old”, heard “ancient”/)).toBeTruthy();
    fireEvent.click(screen.getByRole("checkbox", { name: "Include" }));
    await waitFor(() => {
      const call = fetchMock.mock.calls.find(([, init]) => init?.method === "PATCH");
      expect([call?.[0], JSON.parse(String(call?.[1]?.body))]).toEqual([
        "/api/samples/s1",
        { included: true },
      ]);
    });
    expect(await violations(container)).toEqual([]);
  });
});

describe("production", () => {
  const book = { id: "b1", title: "Tide", authors: [], language: "en", words: 9, chapter_count: 2 };
  const sections = [
    { position: 0, title: "Copyright", words: 5 },
    { position: 1, title: "One", words: 4 },
  ];

  it("queues an audiobook without the sections that were left out", async () => {
    const fetchMock = mockApi((url, init) => {
      if (url === "/api/library/books") return Response.json({ books: [book] });
      if (url === "/api/library/books/b1") return Response.json({ book, chapters: sections });
      return init?.method === "POST" ? Response.json({ id: "p1" }, { status: 201 }) : undefined;
    });
    const { container } = renderAt("/production");
    fireEvent.click(await screen.findByRole("button", { name: "Clear selection" }));
    expect((screen.getByRole("button", { name: "Generate audiobook" }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Select all sections" }));
    expect((screen.getByRole("checkbox", { name: /Copyright/ }) as HTMLInputElement).checked).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Clear selection" }));
    fireEvent.click(screen.getByRole("checkbox", { name: /One/ }));
    expect(screen.getByText(/exports a chaptered M4B/)).toBeTruthy();
    expect(await violations(container)).toEqual([]);
    fireEvent.click(screen.getByRole("button", { name: "Generate audiobook" }));
    await waitFor(() => {
      const call = fetchMock.mock.calls.find(([, init]) => init?.method === "POST");
      expect(JSON.parse(String(call?.[1]?.body))).toEqual({ book_id: "b1", automatic: true, chapters: [1], consent: false });
    });
  });

  it("can use a later reference clip in audio-only mode", async () => {
    const clips = Array.from({ length: 7 }, (_, i) => ({ id: String(i), text: `Reference ${i + 1}` }));
    const fetchMock = mockApi((url, init) => {
      if (url === "/api/library/books") return Response.json({ books: [book] });
      if (url === "/api/library/books/b1") return Response.json({ book, chapters: sections });
      if (url === "/api/datasets") return Response.json({ datasets: [{ id: "d1", name: "Narration" }] });
      if (url.startsWith("/api/datasets/d1/samples?")) {
        const offset = Number(new URL(url, "http://localhost").searchParams.get("offset"));
        return Response.json({ samples: clips.slice(offset) });
      }
      return init?.method === "POST" ? Response.json({ id: "p1" }, { status: 201 }) : undefined;
    });
    renderAt("/production");
    fireEvent.click(await screen.findByText("Voice and production settings"));
    fireEvent.change(screen.getByLabelText(/Reference clip from a dataset/), { target: { value: "d1" } });
    fireEvent.click(await screen.findByRole("button", { name: "Next clips" }));
    fireEvent.click(await screen.findByRole("radio", { name: "Reference 7" }));
    fireEvent.change(screen.getByLabelText("How to use the reference"), { target: { value: "audio" } });
    fireEvent.click(screen.getByRole("checkbox", { name: /rights to this recording/ }));
    fireEvent.click(screen.getByRole("button", { name: "Generate audiobook" }));
    await waitFor(() => {
      const call = fetchMock.mock.calls.find(([, init]) => init?.method === "POST");
      expect(JSON.parse(String(call?.[1]?.body))).toMatchObject({
        reference_sample_id: "6", audio_only_reference: true, consent: true,
      });
    });
  });

  it("lets a flagged passage be rewritten and redone, and blocks export meanwhile", async () => {
    const summary = {
      production: { id: "p1", title: "Tide", narrator: "x", settings: { voice: null }, created_at: 0 },
      voices: [],
      voice_preview_text: "",
      counts: { total: 2, pending: 0, needs_review: 1, failed: 1, duration_secs: 3, pending_chars: 0 },
      render_job: null,
      export_job: null,
      files: [],
      folder: "D:/p",
    };
    const segment = {
      id: "s1",
      production_id: "p1",
      position: 0,
      chapter_title: "One",
      text: "It turned.",
      status: "needs_review",
      audio: "a.wav",
      duration_secs: 1,
      heard: "It turned. It turned.",
      error: null,
      takes_asked: 0,
    };
    const fetchMock = mockApi((url, init) => {
      if (url === "/api/productions") return Response.json({ productions: [summary] });
      if (url.startsWith("/api/productions/p1/segments?")) return Response.json({ segments: [segment] });
      return init?.method === "PATCH" ? Response.json(segment) : undefined;
    });
    const { container } = renderAt("/production");
    expect(await screen.findByText("Heard: It turned. It turned.")).toBeTruthy();
    expect(screen.getByRole("button", { name: "M4B" }).hasAttribute("disabled")).toBe(true);
    expect(screen.getByRole("button", { name: "Continue" })).toBeTruthy();
    expect(await violations(container)).toEqual([]);
    fireEvent.change(screen.getByLabelText("Text of passage 1"), { target: { value: "It turned back." } });
    fireEvent.click(screen.getByRole("button", { name: "Save and redo" }));
    await waitFor(() => {
      const call = fetchMock.mock.calls.find(([, init]) => init?.method === "PATCH");
      expect([call?.[0], JSON.parse(String(call?.[1]?.body))]).toEqual([
        "/api/productions/p1/segments/s1",
        { text: "It turned back." },
      ]);
    });
  });

  it("auditions a replacement voice without generating passages", async () => {
    const summary = {
      production: { id: "p1", title: "Tide", narrator: "x", settings: { voice: null }, created_at: 0 },
      voices: [{ key: "narrator", name: "Narrator", description: "Warm", take: 1, ready: true }],
      voice_preview_text: "The morning was quiet.",
      counts: { total: 2, pending: 2, needs_review: 0, failed: 0, duration_secs: 0, pending_chars: 25 },
      render_job: null,
      export_job: null,
      files: [],
      folder: "D:/p",
    };
    const fetchMock = mockApi((url, init) => {
      if (url === "/api/productions") return Response.json({ productions: [summary] });
      if (init?.method === "POST") return Response.json({ id: "j1" });
    });
    const { container } = renderAt("/production");
    const player = await screen.findByLabelText("Narrator voice preview");
    expect(player.getAttribute("src")).toBe("/api/productions/p1/voices/narrator/audio?take=1");
    expect(screen.getByText(summary.voice_preview_text)).toBeTruthy();
    expect(await violations(container)).toEqual([]);
    fireEvent.click(screen.getByRole("button", { name: "Try another voice for Narrator" }));
    await waitFor(() => {
      const requests = fetchMock.mock.calls.filter(([, init]) => init?.method === "POST");
      expect(requests.map(([url]) => url)).toEqual([
        "/api/productions/p1/voices/narrator/redo",
        "/api/productions/p1/voices",
      ]);
    });
  });
});

describe("trained voices", () => {
  it("speaks with a chosen checkpoint", async () => {
    const run = { id: "t1", name: "First", narrator: "A. Reader", config: { steps: 100 } };
    const checkpoints = [100, 50, 0].map((step) => ({ step, path: "x" }));
    const fetchMock = mockApi((url, init) => {
      if (url === "/api/training") {
        return Response.json({ runs: [{ run, job: null, checkpoints, folder: "x" }], defaults: {} });
      }
      return init?.method === "POST" ? Response.json({ id: "j" }, { status: 202 }) : undefined;
    });
    renderAt("/speech");
    const voice = await screen.findByLabelText("Trained voice");
    expect(screen.queryByRole("option", { name: "First, step 0" })).toBeNull();
    fireEvent.change(voice, { target: { value: "t1:50" } });
    fireEvent.change(screen.getByLabelText("Text"), { target: { value: "Hello." } });
    fireEvent.click(screen.getByRole("button", { name: "Generate speech" }));
    await waitFor(() => {
      const call = fetchMock.mock.calls.find(([, init]) => init?.method === "POST");
      expect(JSON.parse(String(call?.[1]?.body))).toEqual({
        text: "Hello.",
        voice_run: "t1",
        voice_step: 50,
      });
    });
  });
});

describe("training", () => {
  const dataset = {
    id: "d1",
    name: "Book 14",
    narrator: "A. Reader",
    text_source: "transcript",
    sources: [],
    exported_at: 1,
    included_secs: 3600,
    created_at: 0,
    samples: 1,
    included: 1,
    validation_secs: 0,
  };

  it("will not start training a voice without its narrator's consent", async () => {
    mockApi((url) => {
      if (url === "/api/datasets") return Response.json({ datasets: [dataset] });
      if (url === "/api/narrators") {
        return Response.json({
          narrators: [
            { name: "a. reader", profile: null, consent: null, recordings: 1, recorded_secs: 1, datasets: 1, voices: 0, productions: 0 },
          ],
        });
      }
      return undefined;
    });
    renderAt("/training");
    fireEvent.change(await screen.findByLabelText("Name"), { target: { value: "First" } });
    const link = await screen.findByRole("link", { name: /Record it on the Narrators page/ });
    expect(link.getAttribute("href")).toBe("/narrators?name=A.%20Reader");
    expect((screen.getByRole("button", { name: "Start training" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("asks before taking the GPU, then starts with the shown settings", async () => {
    const confirm = vi.fn(() => false);
    vi.stubGlobal("confirm", confirm);
    const fetchMock = mockApi((url, init) => {
      if (url === "/api/datasets") return Response.json({ datasets: [dataset] });
      return init?.method === "POST" ? Response.json({ run: {}, job: {} }, { status: 202 }) : undefined;
    });
    const { container } = renderAt("/training");
    fireEvent.change(await screen.findByLabelText("Name"), { target: { value: "First" } });
    fireEvent.change(screen.getByLabelText("Steps"), { target: { value: "50" } });
    expect(screen.getByText(/names may be misspelled/)).toBeTruthy();
    expect(await violations(container)).toEqual([]);

    fireEvent.click(screen.getByRole("button", { name: "Start training" }));
    expect(confirm).toHaveBeenCalledWith(expect.stringContaining("50 steps"));
    expect(fetchMock.mock.calls.some(([, init]) => init?.method === "POST")).toBe(false);

    confirm.mockReturnValue(true);
    fireEvent.click(screen.getByRole("button", { name: "Start training" }));
    await waitFor(() => {
      const call = fetchMock.mock.calls.find(([, init]) => init?.method === "POST");
      const body = JSON.parse(String(call?.[1]?.body));
      expect([body.dataset_id, body.name, body.config.steps, body.config.lora_rank]).toEqual([
        "d1",
        "First",
        50,
        32,
      ]);
    });
  });

  it("shows a stopped run with its losses and offers to resume it", async () => {
    const run = {
      id: "t1",
      name: "First",
      narrator: "A. Reader",
      dataset_id: "d1",
      dataset_name: "Book 14",
      config: { steps: 100, lora_rank: 32 },
      created_at: 0,
    };
    const summary = {
      run,
      job: { id: "j", status: "cancelled", progress: 0.2, message: null, error: null },
      checkpoints: [{ step: 20, path: "x" }],
      folder: "D:/voices/A. Reader/First",
    };
    const fetchMock = mockApi((url, init) => {
      if (url === "/api/training") {
        return Response.json({ runs: [summary], available: true, unavailable_reason: null, defaults: {} });
      }
      if (url === "/api/training/t1") {
        return Response.json({
          ...summary,
          losses: [
            { split: "train", name: "loss/diff", step: 0, value: 1.2 },
            { split: "val", name: "loss/diff", step: 0, value: 1.25 },
          ],
        });
      }
      return init?.method === "POST" ? Response.json({ id: "j2" }, { status: 202 }) : undefined;
    });
    const { container } = renderAt("/training");
    expect(await screen.findByText("Steps 20")).toBeTruthy();
    expect(screen.getByRole("img", { name: /Diffusion loss/ })).toBeTruthy();
    expect(screen.getByText("1.250")).toBeTruthy();
    expect(await violations(container)).toEqual([]);
    fireEvent.click(screen.getByRole("button", { name: "Resume" }));
    await waitFor(() => {
      expect(fetchMock.mock.calls.some(([url]) => url === "/api/training/t1/resume")).toBe(true);
    });
  });
});

describe("word check", () => {
  const clip = (verification: object) => ({
    id: "g1",
    job_id: "j1",
    provider: "voxcpm2-native",
    model_revision: "r",
    request: { text: "A line.", voice_description: null, cfg_value: 2, inference_timesteps: 10, seed: 1 },
    sample_rate: 48000,
    channels: 1,
    duration_secs: 1,
    metrics: { generate_seconds: 1, real_time_factor: 1, peak_reserved_mib: 1, dtype: "bf16" },
    verification,
    created_at: 0,
  });

  it("shows a flagged clip with what was heard", async () => {
    mockApi((url) =>
      url === "/api/generations?limit=25"
        ? Response.json({
            generations: [
              clip({
                status: "needs_review",
                reason: null,
                kept: 0,
                takes: [{ seed: 1, heard: "A line. A line.", comparison: { passed: false } }],
              }),
            ],
          })
        : undefined,
    );
    renderAt("/speech");
    expect(await screen.findByText("needs review")).toBeTruthy();
    expect(screen.getByText("Heard: A line. A line.")).toBeTruthy();
    expect(screen.getByText(/will not be checked/)).toBeTruthy();
  });

  it("keeps both check settings when saving", async () => {
    const settings = {
      idle_unload_seconds: 300,
      vram_safety_margin_mib: 1024,
      default_cfg_value: 2,
      default_inference_timesteps: 10,
      verify_speech: false,
      max_regenerations: 4,
      llm_url: "http://127.0.0.1:11434/v1",
      llm_model: "qwen",
      llm_allow_remote: false,
      gpu_target: "auto",
    };
    const fetchMock = mockApi((url) =>
      url === "/api/settings" ? Response.json(settings) : undefined,
    );
    renderAt("/settings");
    fireEvent.change(await screen.findByLabelText("Retakes before flagging a clip"), {
      target: { value: "3" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save settings" }));
    await waitFor(() => {
      const call = fetchMock.mock.calls.find(([, init]) => init?.method === "PUT");
      expect(JSON.parse(String(call?.[1]?.body))).toEqual({ ...settings, max_regenerations: 3 });
    });
  });
});

const book = {
  id: "b1",
  title: "The Door",
  authors: [],
  language: "en",
  words: 20,
  chapter_count: 1,
  series_id: "s1",
  series_number: null,
};

const character = (id: string, name: string, quotes: number) => ({
  id,
  series_id: "s1",
  name,
  aliases: [],
  description: "",
  voice_description: "",
  quotes,
});

describe("characters", () => {
  const data: Record<string, unknown> = {
    "/api/library/books": { books: [book] },
    "/api/series": { series: [{ id: "s1", name: "Doors", books: 1, characters: 2 }] },
    "/api/series/s1/characters": { characters: [character("c1", "Mara", 2), character("c2", "Pell", 1)] },
    "/api/llm": { url: "", model: "qwen", this_machine: true, reachable: true, models: ["qwen"], error: null },
    "/api/library/books/b1/quotes?unknown=false&offset=0&limit=25": {
      quotes: [
        {
          id: "q1",
          chapter: 0,
          text: "\u201cOnly me,\u201d",
          before: "",
          after: " said the old man.",
          character_id: "c1",
          source: "model",
        },
      ],
      counts: { total: 1, unknown: 0, corrected: 0, analyzed_chapters: 1 },
    },
  };
  const mock = () =>
    mockApi((url, init) => {
      if (url === "/api/series/s1/acronyms") return Response.json(JSON.parse(String(init?.body)));
      if (init?.method && init.method !== "GET") return Response.json({});
      return url in data ? Response.json(data[url]) : undefined;
    });
  const sent = (calls: [string, RequestInit?][], path: string) => {
    const call = calls.find(([url, init]) => url === path && init?.method !== undefined);
    return call && JSON.parse(String(call[1]?.body));
  };

  it("records who really speaks a quote and starts an analysis", async () => {
    const fetchMock = mock();
    const { container } = renderAt("/characters");
    fireEvent.change(await screen.findByLabelText("Speaker of quote 1"), { target: { value: "c2" } });
    await waitFor(() => expect(sent(fetchMock.mock.calls, "/api/quotes/q1")).toEqual({ character_id: "c2" }));
    fireEvent.click(screen.getByRole("button", { name: "Analyze new chapters" }));
    await waitFor(() =>
      expect(sent(fetchMock.mock.calls, "/api/library/books/b1/analyze")).toEqual({ restart: false }),
    );
    expect(await violations(container)).toEqual([]);
  });

  it("merges one character into another", async () => {
    const fetchMock = mock();
    renderAt("/characters");
    fireEvent.change(await screen.findByLabelText("Merge Pell into"), { target: { value: "c1" } });
    await waitFor(() => expect(sent(fetchMock.mock.calls, "/api/characters/c2/merge")).toEqual({ into: "c1" }));
  });

  it("saves a spoken acronym on the selected series", async () => {
    const fetchMock = mock();
    renderAt("/series");
    fireEvent.click(await screen.findByText(/Acronyms \(0\)/));
    fireEvent.click(screen.getByText("Add acronym"));
    fireEvent.change(screen.getByLabelText("Acronym"), { target: { value: "PP" } });
    fireEvent.change(screen.getByLabelText("Read aloud as"), { target: { value: "Path Points" } });
    fireEvent.click(screen.getByText("Save acronyms"));
    await waitFor(() => expect(sent(fetchMock.mock.calls, "/api/series/s1/acronyms")).toEqual({
      acronyms: [{ written: "PP", spoken: "Path Points" }],
    }));
  });

  it("puts a book in a series", async () => {
    const fetchMock = mock();
    const { container } = renderAt("/series");
    fireEvent.change(await screen.findByLabelText("Series of The Door"), { target: { value: "" } });
    await waitFor(() =>
      expect(sent(fetchMock.mock.calls, "/api/library/books/b1/series")).toEqual({
        series_id: null,
        number: null,
      }),
    );
    expect(await violations(container)).toEqual([]);
  });
});

describe("helpers", () => {
  it("formats values", () => {
    expect(formatDuration(3.25)).toBe("3.3 s");
    expect(formatDuration(3700)).toBe("1 h 1 min");
    expect(formatMib(32607)).toBe("31.8 GB");
    expect(formatMib(null)).toBe("–");
  });

  it("mirrors the server's input limits", () => {
    const base = { provider: "", voice: "", text: "x", voice_description: "", seed: "" };
    expect(speechSchema.safeParse(base).success).toBe(true);
    expect(speechSchema.safeParse({ ...base, voice_description: "(no)" }).success).toBe(false);
    expect(speechSchema.safeParse({ ...base, seed: "4294967296" }).success).toBe(false);
  });
});
