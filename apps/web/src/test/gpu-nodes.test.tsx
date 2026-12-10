import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import axe from "axe-core";
import { afterEach, describe, expect, it, vi } from "vitest";

import { GpuNodes } from "@/components/gpu-nodes";
import type { GpuNode } from "@/lib/api";

const rig: GpuNode = {
  id: "n-1",
  name: "Gaming PC",
  created_at: 0,
  last_seen_at: 1_700_000_000_000,
  connected: true,
  version: "0.1.0",
  gpu: { name: "Test GPU", total_mib: 32_000, free_mib: 24_000 },
  workers: [
    { kind: "voxcpm2-native", problem: null },
    { kind: "transcription", problem: "Whisper large-v3 is not downloaded on this computer" },
  ],
  connected_at: 1_700_000_000_000,
  sessions: 1,
};

const attic: GpuNode = {
  ...rig,
  id: "n-2",
  name: "Attic box",
  connected: false,
  gpu: null,
  workers: [],
  connected_at: null,
  sessions: 0,
};

function mock(nodes: GpuNode[]) {
  const fetchMock = vi.fn(async (url: string, init?: RequestInit) => {
    if (url === "/api/nodes" && init?.method === "POST") {
      return Response.json(
        { node: { id: "n-3", name: "Den", created_at: 0, last_seen_at: null }, token: "nfn_secret" },
        { status: 201 },
      );
    }
    if (url.startsWith("/api/nodes/") && init?.method === "DELETE") return Response.json({ ok: true });
    return Response.json({ nodes, using: "Gaming PC", version: "0.1.0" });
  });
  vi.stubGlobal("fetch", fetchMock);
  return fetchMock;
}

function show() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <GpuNodes />
    </QueryClientProvider>,
  );
}

afterEach(() => vi.unstubAllGlobals());

describe("GPU nodes", () => {
  it("shows each computer's state and what it cannot run", async () => {
    mock([rig, attic]);
    const { container } = show();
    expect(await screen.findByText("Gaming PC")).toBeTruthy();
    expect(screen.getByText("GPU work runs here")).toBeTruthy();
    expect(screen.getByText("1 worker running")).toBeTruthy();
    expect(screen.getByText(/Test GPU: 23\.4 GB free of 31\.3 GB/)).toBeTruthy();
    expect(screen.getByText(/Transcription: Whisper large-v3 is not downloaded/)).toBeTruthy();
    expect(screen.getByText("not connected")).toBeTruthy();
    expect(screen.getByText(/Last seen/)).toBeTruthy();
    const result = await axe.run(container, { rules: { "color-contrast": { enabled: false } } });
    expect(result.violations.map((v) => v.id)).toEqual([]);
  });

  it("shows a new computer's token once, with the commands to use it", async () => {
    const fetchMock = mock([]);
    show();
    expect(await screen.findByText("No GPU nodes yet.")).toBeTruthy();
    fireEvent.change(screen.getByLabelText("Add a computer"), { target: { value: " Den " } });
    fireEvent.click(screen.getByRole("button", { name: "Add" }));
    expect(await screen.findByText(/Added Den/)).toBeTruthy();
    const post = fetchMock.mock.calls.find(([, init]) => init?.method === "POST");
    expect(JSON.parse(String(post?.[1]?.body))).toEqual({ name: "Den" });
    expect(screen.getByText("nfn_secret")).toBeTruthy();
    // PowerShell and POSIX shells.
    expect(screen.getAllByText(/narratorforge node --hub http:\/\/localhost:3000/)).toHaveLength(2);
  });

  it("asks before removing a computer", async () => {
    const fetchMock = mock([rig]);
    const confirm = vi.fn(() => false);
    vi.stubGlobal("confirm", confirm);
    show();
    fireEvent.click(await screen.findByRole("button", { name: "Remove Gaming PC" }));
    expect(confirm).toHaveBeenCalled();
    expect(fetchMock.mock.calls.some(([, init]) => init?.method === "DELETE")).toBe(false);
    confirm.mockReturnValue(true);
    fireEvent.click(screen.getByRole("button", { name: "Remove Gaming PC" }));
    await waitFor(() =>
      expect(fetchMock.mock.calls.some(([url, init]) => url === "/api/nodes/n-1" && init?.method === "DELETE")).toBe(
        true,
      ),
    );
  });
});
