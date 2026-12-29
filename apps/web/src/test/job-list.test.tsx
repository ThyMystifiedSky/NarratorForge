import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { JobList } from "@/components/job-list";
import { isPaused, isPausing, PAUSING_MESSAGE, type Job } from "@/lib/api";

function job(overrides: Partial<Job>): Job {
  return {
    id: "job-1",
    kind: "production_render",
    status: "running",
    params: {},
    result: null,
    error: null,
    progress: 0.25,
    message: "passage 3 of 12",
    attempts: 1,
    max_attempts: 2,
    cancel_requested: false,
    created_at: 0,
    started_at: 0,
    finished_at: null,
    ...overrides,
  };
}

function show(jobs: Job[]) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <JobList jobs={jobs} />
    </QueryClientProvider>,
  );
}

afterEach(() => vi.unstubAllGlobals());

describe("pausing jobs", () => {
  it("recognises a paused job only by its recorded result", () => {
    expect(isPaused(job({ status: "interrupted", result: { paused: true } }))).toBe(true);
    expect(isPaused(job({ status: "interrupted", result: null }))).toBe(false);
    expect(isPausing(job({ message: PAUSING_MESSAGE }))).toBe(true);
    expect(isPausing(job({ status: "queued", message: PAUSING_MESSAGE }))).toBe(false);
  });

  it("offers Pause on running audiobook generation and asks the server to pause it", async () => {
    const fetch = vi.fn(async () => new Response(JSON.stringify(job({ message: PAUSING_MESSAGE }))));
    vi.stubGlobal("fetch", fetch);
    show([job({})]);
    fireEvent.click(screen.getByRole("button", { name: /pause/i }));
    await waitFor(() => expect(fetch).toHaveBeenCalledWith("/api/jobs/job-1/pause", expect.anything()));
  });

  it("does not offer Pause for jobs that cannot stop at a safe point", () => {
    show([job({ kind: "lora_training" })]);
    expect(screen.queryByRole("button", { name: /pause/i })).toBeNull();
    expect(screen.getByRole("button", { name: /cancel/i })).toBeTruthy();
  });

  it("shows a pausing job without offering Pause twice", () => {
    show([job({ message: PAUSING_MESSAGE })]);
    expect(screen.getByText("pausing")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^pause$/i })).toBeNull();
  });

  it("labels a paused job and resumes it with a retry", async () => {
    const fetch = vi.fn(async () => new Response(JSON.stringify(job({ status: "queued" }))));
    vi.stubGlobal("fetch", fetch);
    show([job({ status: "interrupted", result: { paused: true }, message: "Paused" })]);
    expect(screen.getByText("paused")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /retry/i })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /resume/i }));
    await waitFor(() => expect(fetch).toHaveBeenCalledWith("/api/jobs/job-1/retry", expect.anything()));
  });

  it("still offers Retry for a job that was interrupted by a shutdown", () => {
    show([job({ status: "interrupted", error: "NarratorForge stopped while this job was running" })]);
    expect(screen.getByRole("button", { name: /retry/i })).toBeTruthy();
  });
});
