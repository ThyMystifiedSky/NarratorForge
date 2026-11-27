// What to do next with each audiobook, and which ebook belongs to which.

import type { Dataset, Job, LibraryBook, Recording } from "@/lib/api";

/** Measured on an RTX 5090: 31.8 hours of narration took 92 minutes. */
const TRANSCRIPTION_SPEED = 20;

const FILLER = new Set(["a", "an", "the", "of", "book", "novel", "litrpg", "adventure", "unabridged", "volume", "vol"]);

function parse(title: string): { number: number; words: Set<string> } {
  const tokens = title.toLowerCase().match(/[\p{L}\p{N}']+/gu) ?? [];
  const numbered = tokens.find((t) => /^\d{1,3}$/.test(t));
  return {
    // A series' first book is usually not numbered.
    number: numbered ? Number(numbered) : 1,
    words: new Set(tokens.filter((t) => !FILLER.has(t) && !/^\d+$/.test(t))),
  };
}

function similar(a: Set<string>, b: Set<string>): number {
  const shared = [...a].filter((w) => b.has(w)).length;
  return shared / Math.max(1, Math.min(a.size, b.size));
}

export interface Suggestion {
  recording: Recording;
  book: LibraryBook;
}

/** Ebooks that plainly match an unlinked recording. Anything doubtful is left to the user. */
export function suggestBooks(recordings: Recording[], books: LibraryBook[]): Suggestion[] {
  const linked = new Set(recordings.map((r) => r.book_id));
  const free = books.filter((b) => !linked.has(b.id)).map((book) => ({ book, ...parse(book.title) }));
  const found = recordings.flatMap((recording) => {
    if (recording.book_id) return [];
    const wanted = parse(recording.title);
    const scored = free
      .filter((b) => b.number === wanted.number)
      .map((b) => ({ book: b.book, score: similar(wanted.words, b.words) }))
      .filter((b) => b.score >= 0.75)
      .sort((x, y) => y.score - x.score);
    const [best, second] = scored;
    return best && best.score !== second?.score ? [{ recording, book: best.book }] : [];
  });
  return found.filter((s) => found.filter((o) => o.book.id === s.book.id).length === 1);
}

export type StepKind = "narrator" | "transcribe" | "transcribing" | "ebook" | "dataset" | "done";

export interface Step {
  kind: StepKind;
  label: string;
}

export function nextStep(recording: Recording, jobs: Job[], datasets: Dataset[]): Step {
  const uses = datasets.filter((d) => d.sources.some((s) => s.recording_id === recording.id));
  const used = uses.find((d) => d.text_source === "ebook") ?? uses[0];
  // Text taken from the transcript is worth replacing once the ebook is there.
  if (used?.text_source === "transcript" && recording.book_id) {
    return { kind: "dataset", label: "Ready to rebuild with the ebook" };
  }
  if (used) return { kind: "done", label: `In dataset “${used.name}”` };
  if (!recording.narrator) return { kind: "narrator", label: "Set the narrator" };
  if (!recording.transcribed) {
    const active = jobs.find(
      (j) =>
        j.kind === "recording_transcribe" &&
        j.params.recording_id === recording.id &&
        (j.status === "queued" || j.status === "running"),
    );
    if (active?.status === "running") {
      return { kind: "transcribing", label: `Transcribing, ${Math.round(active.progress * 100)}%` };
    }
    if (active) return { kind: "transcribing", label: "Waiting to transcribe" };
    const done = recording.transcribed_chapters ?? 0;
    return {
      kind: "transcribe",
      label: done > 0 ? `Transcribed ${done} of ${recording.chapter_count} chapters` : "Not transcribed",
    };
  }
  if (!recording.book_id) return { kind: "ebook", label: "Add its ebook" };
  return { kind: "dataset", label: "Ready to build a dataset" };
}

/** Rough GPU hours needed to finish transcribing these recordings. */
export function transcriptionHours(recordings: Recording[]): number {
  const seconds = recordings.reduce((total, r) => {
    if (r.transcribed) return total;
    const left = 1 - (r.transcribed_chapters ?? 0) / Math.max(1, r.chapter_count);
    return total + r.duration_secs * left;
  }, 0);
  return seconds / TRANSCRIPTION_SPEED / 3600;
}
