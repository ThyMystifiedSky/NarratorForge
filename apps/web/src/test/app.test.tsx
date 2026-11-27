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
  "/api/jobs?limit=100": { jobs: [] },
  "/api/library/roots": { roots: ["D:\\Audio"], removable: [], can_edit: true, config_file: "config.toml" },
  "/api/library/recordings": { recordings: [] },
  "/api/library/books": { books: [] },
  "/api/datasets": { datasets: [] },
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
  it("shows real data and labels unbuilt features", async () => {
    mockApi();
    const { container } = renderAt("/");
    expect(await screen.findByText("Not installed")).toBeTruthy();
    expect(screen.getByRole("link", { name: /Training studios*soon/ })).toBeTruthy();
    expect(await violations(container)).toEqual([]);
  });

  it("marks a planned page as not built", async () => {
    mockApi();
    renderAt("/training");
    expect(await screen.findByText("Not built yet")).toBeTruthy();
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
    expect(await screen.findByText("text and audio differ")).toBeTruthy();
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

describe("helpers", () => {
  it("formats values", () => {
    expect(formatDuration(3.25)).toBe("3.3 s");
    expect(formatDuration(3700)).toBe("1 h 1 min");
    expect(formatMib(32607)).toBe("31.8 GB");
    expect(formatMib(null)).toBe("–");
  });

  it("mirrors the server's input limits", () => {
    const base = { provider: "", text: "x", voice_description: "", seed: "" };
    expect(speechSchema.safeParse(base).success).toBe(true);
    expect(speechSchema.safeParse({ ...base, voice_description: "(no)" }).success).toBe(false);
    expect(speechSchema.safeParse({ ...base, seed: "4294967296" }).success).toBe(false);
  });
});
