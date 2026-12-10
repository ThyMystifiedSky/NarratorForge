import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import axe from "axe-core";
import { MemoryRouter } from "react-router";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { Consent, NarratorDetail, NarratorSummary } from "@/lib/api";
import { sameName } from "@/lib/utils";
import NarratorsPage from "@/pages/narrators";

const profile = { id: "n-1", name: "Ana Reyes", notes: "Warm and unhurried.", created_at: 0 };

const consent: Consent = {
  id: "c-1",
  narrator_id: "n-1",
  granted_by: "Ana Reyes",
  granted_on: "2026-01-15",
  scope: "Adapting a speech model to my voice",
  evidence: "Signed letter in the contracts folder",
  recorded_at: 1_700_000_000_000,
  withdrawn_at: null,
};

function summary(overrides: Partial<NarratorSummary>): NarratorSummary {
  return {
    name: "Ana Reyes",
    profile,
    consent: null,
    recordings: 3,
    recorded_secs: 36_000,
    datasets: 1,
    voices: 1,
    productions: 0,
    ...overrides,
  };
}

function detail(overrides: Partial<NarratorDetail> = {}): NarratorDetail {
  return {
    profile,
    consent: null,
    history: [],
    recordings: [],
    datasets: [],
    voices: [
      {
        id: "run-1",
        name: "Books one to three",
        narrator: "Ana Reyes",
        dataset_id: "d-1",
        dataset_name: "Three books",
        config: {} as never,
        created_at: 0,
        latest_step: 1000,
        series: [{ series_id: "s-1", series: "The Glass Coast", step: 1000 }],
      },
    ],
    productions: [],
    ...overrides,
  };
}

type Call = { url: string; init?: RequestInit };

function serve(list: NarratorSummary[], one: NarratorDetail, calls: Call[]) {
  vi.stubGlobal(
    "fetch",
    vi.fn(async (url: string, init?: RequestInit) => {
      calls.push({ url, init });
      if (url === "/api/narrators" && !init?.method) return Response.json({ narrators: list });
      if (url === "/api/narrators" && init?.method === "POST") {
        const body = JSON.parse(String(init.body));
        return Response.json({ ...profile, id: "n-2", name: body.name }, { status: 201 });
      }
      if (url === "/api/narrators/n-1" && !init?.method) return Response.json(one);
      if (url.endsWith("/consent")) return Response.json(consent, { status: 201 });
      if (url.endsWith("/withdraw")) return Response.json({ withdrawn: 1 });
      return Response.json({ error: { code: "not_found", message: "not found" } }, { status: 404 });
    }),
  );
}

function show(path = "/narrators") {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[path]}>
        <NarratorsPage />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

afterEach(() => vi.unstubAllGlobals());

describe("narrator names", () => {
  it("match ignoring case and outer spaces only", () => {
    expect(sameName(" Ana Reyes", "ana reyes ")).toBe(true);
    expect(sameName("Ana Reyes", "Ana Reyez")).toBe(false);
  });
});

describe("narrators page", () => {
  it("records consent only once the owner confirms they hold it", async () => {
    const calls: Call[] = [];
    serve([summary({})], detail(), calls);
    const { container } = show();
    expect(await screen.findByText("Training this voice is refused", { exact: false })).toBeTruthy();
    expect(screen.getByText(/reads The Glass Coast at step 1000/)).toBeTruthy();
    expect((screen.getByLabelText("Given by") as HTMLInputElement).value).toBe("Ana Reyes");
    const record = screen.getByRole("button", { name: /Record consent/ }) as HTMLButtonElement;
    fireEvent.change(screen.getByLabelText("Where the written consent is kept"), {
      target: { value: "Signed letter in the contracts folder" },
    });
    expect(record.disabled).toBe(true);
    fireEvent.click(screen.getByRole("checkbox"));
    expect(record.disabled).toBe(false);
    const result = await axe.run(container, { rules: { "color-contrast": { enabled: false } } });
    expect(result.violations.map((v) => v.id)).toEqual([]);

    fireEvent.click(record);
    await waitFor(() => expect(calls.some((c) => c.url === "/api/narrators/n-1/consent")).toBe(true));
    const sent = JSON.parse(String(calls.find((c) => c.url.endsWith("/consent"))?.init?.body));
    expect(sent.granted_by).toBe("Ana Reyes");
    expect(sent.granted_on).toMatch(/^\d{4}-\d{2}-\d{2}$/);
    expect(sent.evidence).toBe("Signed letter in the contracts folder");
  });

  it("shows the consent on record and asks before withdrawing it", async () => {
    const calls: Call[] = [];
    const confirm = vi.fn(() => true);
    vi.stubGlobal("confirm", confirm);
    const withdrawn = { ...consent, id: "c-0", withdrawn_at: 1_600_000_000_000 };
    serve([summary({ consent })], detail({ consent, history: [consent, withdrawn] }), calls);
    show();
    expect((await screen.findAllByText("Signed letter in the contracts folder")).length).toBe(2);
    expect(screen.getAllByText("Consent on record").length).toBeGreaterThan(0);
    expect(screen.getByText("Earlier records (1)")).toBeTruthy();
    // A profile holding consent is the record of it, so it cannot be removed.
    expect(screen.queryByRole("button", { name: /Remove profile/ })).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: /Withdraw consent/ }));
    expect(confirm).toHaveBeenCalledWith(expect.stringContaining("Training this voice will be refused"));
    await waitFor(() => expect(calls.some((c) => c.url === "/api/narrators/n-1/consent/withdraw")).toBe(true));
  });

  it("offers a profile for a narrator the library credits, chosen by link", async () => {
    const calls: Call[] = [];
    const credited = summary({ name: "Tomas Vell", profile: null, voices: 0 });
    serve([summary({}), credited], detail(), calls);
    show("/narrators?name=tomas%20vell");
    fireEvent.click(await screen.findByRole("button", { name: /Create profile/ }));
    await waitFor(() => {
      const created = calls.find((c) => c.url === "/api/narrators" && c.init?.method === "POST");
      expect(JSON.parse(String(created?.init?.body)).name).toBe("Tomas Vell");
    });
  });
});
