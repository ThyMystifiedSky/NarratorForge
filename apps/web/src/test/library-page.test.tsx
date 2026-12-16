import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { LibraryBook, Recording } from "@/lib/api";
import LibraryPage from "@/pages/library";

// The size of a real library that hung Chrome when every row drew every ebook.
const RECORDINGS = 1047;
const BOOKS = 274;

const books: LibraryBook[] = Array.from({ length: BOOKS }, (_, i) => ({
  id: `book-${i}`,
  title: `Ebook ${i}`,
  authors: ["A. Writer"],
  language: "en",
  words: 1000,
  chapter_count: 10,
  series_id: null,
  series_number: null,
}));

const recordings: Recording[] = Array.from({ length: RECORDINGS }, (_, i) => ({
  id: `recording-${i}`,
  title: `Recording ${i}`,
  author: "A. Writer",
  narrator: "A. Reader",
  duration_secs: 3600,
  size_bytes: 1024,
  managed: false,
  // The first row is linked to the last ebook.
  book_id: i === 0 ? `book-${BOOKS - 1}` : null,
  imported_at: 0,
  transcribed: false,
  transcribed_chapters: 0,
  chapter_count: 10,
}));

const responses: Record<string, unknown> = {
  "/api/library/recordings": { recordings },
  "/api/library/books": { books },
  "/api/library/roots": { roots: [], removable: [], can_edit: false, config_file: "config.toml" },
  "/api/jobs?limit=100": { jobs: [] },
  "/api/datasets": { datasets: [] },
};

beforeEach(() => {
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: string) => new Response(JSON.stringify(responses[input] ?? {}), { status: 200 })),
  );
});

async function open() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const view = render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <LibraryPage />
      </MemoryRouter>
    </QueryClientProvider>,
  );
  // Queries by role are far too slow on a large page, so these tests use selectors.
  await waitFor(() => expect(picker(view.container, 0)?.value).toBe(`book-${BOOKS - 1}`), {
    timeout: 120_000,
    interval: 250,
  });
  return view;
}

const picker = (container: HTMLElement, i: number) =>
  container.querySelector<HTMLSelectElement>(`select[aria-label="Ebook for Recording ${i}"]`);

function labelled<T extends Element = HTMLElement>(container: HTMLElement, label: string): T {
  const found = container.querySelector<T>(`[aria-label="${label}"]`);
  if (!found) throw new Error(`nothing is labelled "${label}"`);
  return found;
}

const list = (container: HTMLElement, i: number) =>
  labelled<HTMLSelectElement>(container, `Ebook for Recording ${i}`);

const type = (container: HTMLElement, label: string, value: string) =>
  fireEvent.change(labelled(container, label), { target: { value } });

describe("library page with a large library", () => {
  it("keeps the page small", { timeout: 180_000 }, async () => {
    const { container } = await open();
    const elements = container.querySelectorAll("*").length;
    const options = container.querySelectorAll("option").length;
    console.log(`DOM: ${elements} elements, ${options} options`);
    expect(options).toBeLessThan(200);
    expect(elements).toBeLessThan(5000);
  });

  it("builds an ebook list only while it is in use", async () => {
    const { container } = await open();
    const first = list(container, 0);
    expect(first.options).toHaveLength(2); // "No ebook linked" and the linked ebook

    fireEvent.focus(first);
    expect(first.options).toHaveLength(BOOKS + 1);
    expect(first.value).toBe(`book-${BOOKS - 1}`);

    fireEvent.blur(first);
    expect(first.options).toHaveLength(2);
  });

  it("fills the list on a press, before the browser can open it", async () => {
    const { container } = await open();
    const second = list(container, 1);
    fireEvent.pointerDown(second);
    expect(second.options).toHaveLength(BOOKS + 1);
  });

  it("pages through the audiobooks", async () => {
    const { container } = await open();
    expect(picker(container, 49)).not.toBeNull();
    expect(picker(container, 50)).toBeNull();
    expect(container.textContent).toContain(`1–50 of ${RECORDINGS.toLocaleString()}`);

    fireEvent.click(labelled(container, "Next page of audiobooks"));
    expect(picker(container, 50)).not.toBeNull();
    expect(picker(container, 0)).toBeNull();
    expect(container.textContent).toContain(`51–100 of ${RECORDINGS.toLocaleString()}`);
  });

  it("pages and filters the ebooks", async () => {
    const { container } = await open();
    const rows = () => container.querySelectorAll('button[aria-label^="Remove Ebook "]');
    expect(rows()).toHaveLength(50);
    expect(container.textContent).toContain("1–50 of 274");

    type(container, "Find ebooks", "ebook 273");
    expect(rows()).toHaveLength(1);
  });

  it("finds an audiobook on any page", async () => {
    const { container } = await open();
    fireEvent.click(labelled(container, "Next page of audiobooks"));
    type(container, "Find audiobooks", "recording 1046");
    expect(picker(container, 1046)).not.toBeNull();
    expect(container.textContent).toContain("1–1 of 1");

    type(container, "Find audiobooks", "no such book");
    expect(container.textContent).toContain("No audiobooks match.");
  });
});
