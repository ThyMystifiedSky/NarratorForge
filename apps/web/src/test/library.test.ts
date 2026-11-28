import { describe, expect, it } from "vitest";

import type { Dataset, Job, LibraryBook, Recording } from "@/lib/api";
import { nextStep, suggestBooks, transcriptionHours } from "@/lib/library";

const recording = (over: Partial<Recording>): Recording => ({
  id: "r",
  title: "The Quiet Shore 2: A LitRPG Adventure",
  author: "A. Writer",
  narrator: "A. Reader",
  duration_secs: 36_000,
  size_bytes: 1,
  managed: false,
  book_id: null,
  imported_at: 0,
  transcribed: false,
  transcribed_chapters: 0,
  chapter_count: 10,
  ...over,
});

const book = (id: string, title: string): LibraryBook => ({
  id,
  title,
  authors: [],
  language: "en",
  words: 1,
  chapter_count: 1,
  series_id: null,
  series_number: null,
});

describe("ebook suggestions", () => {
  const books = [
    book("b1", "The Quiet Shore"),
    book("b2", "The Quiet Shore, Book 2"),
    book("b12", "The Quiet Shore 12 (Unabridged)"),
    book("other", "A Different Story 2"),
  ];

  it("matches the same series number, never a neighbouring one", () => {
    const found = suggestBooks(
      [
        recording({ id: "two" }),
        recording({ id: "twelve", title: "The Quiet Shore 12" }),
        recording({ id: "three", title: "The Quiet Shore 3" }),
      ],
      books,
    );
    expect(found.map((s) => [s.recording.id, s.book.id])).toEqual([
      ["two", "b2"],
      ["twelve", "b12"],
    ]);
  });

  it("leaves linked recordings and ambiguous matches alone", () => {
    expect(suggestBooks([recording({ book_id: "b1" })], books)).toEqual([]);
    const twins = [book("x", "The Quiet Shore 2"), book("y", "The Quiet Shore Book 2")];
    expect(suggestBooks([recording({})], twins)).toEqual([]);
    // Two recordings claiming one ebook: neither is certain.
    expect(suggestBooks([recording({ id: "a" }), recording({ id: "b" })], books)).toEqual([]);
  });
});

describe("next step", () => {
  const job = (status: Job["status"], progress = 0) =>
    ({ kind: "recording_transcribe", status, progress, params: { recording_id: "r" } }) as unknown as Job;
  const dataset = { name: "Shore", sources: [{ recording_id: "r" }] } as unknown as Dataset;

  it("walks a book from narrator to dataset", () => {
    expect(nextStep(recording({ narrator: null }), [], []).kind).toBe("narrator");
    expect(nextStep(recording({}), [], []).kind).toBe("transcribe");
    expect(nextStep(recording({ transcribed_chapters: 3 }), [], []).label).toContain("3 of 10");
    expect(nextStep(recording({}), [job("queued")], []).label).toBe("Waiting to transcribe");
    expect(nextStep(recording({}), [job("running", 0.42)], []).label).toBe("Transcribing, 42%");
    expect(nextStep(recording({}), [job("failed")], []).kind).toBe("transcribe");
    expect(nextStep(recording({ transcribed: true }), [], []).kind).toBe("ebook");
    expect(nextStep(recording({ transcribed: true, book_id: "b" }), [], []).kind).toBe("dataset");
    expect(nextStep(recording({ transcribed: true }), [], [dataset]).kind).toBe("done");
  });

  it("asks for a rebuild once an ebook arrives for a transcript-only dataset", () => {
    const heard = { name: "Heard", text_source: "transcript", sources: [{ recording_id: "r" }] };
    const done = recording({ transcribed: true, book_id: "b" });
    const step = nextStep(done, [], [heard as unknown as Dataset]);
    expect(step).toEqual({ kind: "dataset", label: "Ready to rebuild with the ebook" });
    const read = { ...heard, name: "Read", text_source: "ebook" };
    expect(nextStep(done, [], [heard, read] as unknown as Dataset[]).label).toBe("In dataset “Read”");
  });

  it("estimates transcription time for what is left", () => {
    const half = recording({ transcribed_chapters: 5 });
    expect(transcriptionHours([half])).toBeCloseTo(0.25);
    expect(transcriptionHours([recording({ transcribed: true })])).toBe(0);
  });
});
