import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ChevronDown, ChevronRight, Trash2 } from "lucide-react";
import { useState } from "react";
import { Link } from "react-router";

import { JobList } from "@/components/job-list";
import { BulkActions } from "@/components/library/bulk-actions";
import { Importer } from "@/components/library/importer";
import { Button } from "@/components/ui/button";
import { Input, Select } from "@/components/ui/field";
import { Badge, Card, Empty, ErrorNote, Loading, PageHeader } from "@/components/ui/layout";
import { api, type Dataset, type Job, type LibraryBook, type Recording } from "@/lib/api";
import { nextStep } from "@/lib/library";
import { formatBytes, formatDuration } from "@/lib/utils";

function NarratorForm({ recording }: { recording: Recording }) {
  const client = useQueryClient();
  const [name, setName] = useState(recording.narrator ?? "");
  const save = useMutation({
    mutationFn: () => api.setNarrator(recording.id, name),
    onSettled: () => client.invalidateQueries({ queryKey: ["library"] }),
  });

  return (
    <form
      className="ml-11 flex flex-wrap items-center gap-2"
      onSubmit={(event) => {
        event.preventDefault();
        save.mutate();
      }}
    >
      <Input
        className="w-56"
        aria-label={`Narrator of ${recording.title}`}
        placeholder="Narrator"
        maxLength={300}
        value={name}
        onChange={(e) => setName(e.target.value)}
      />
      <Button
        type="submit"
        variant="outline"
        size="sm"
        disabled={save.isPending || name.trim() === (recording.narrator ?? "")}
      >
        Save narrator
      </Button>
      <ErrorNote error={save.error} />
    </form>
  );
}

function RecordingRow({
  recording,
  books,
  jobs,
  datasets,
}: {
  recording: Recording;
  books: LibraryBook[];
  jobs: Job[];
  datasets: Dataset[];
}) {
  const step = nextStep(recording, jobs, datasets);
  const client = useQueryClient();
  const [open, setOpen] = useState(false);
  const refresh = () => client.invalidateQueries({ queryKey: ["library"] });
  const detail = useQuery({
    queryKey: ["library", "recording", recording.id],
    queryFn: () => api.recording(recording.id),
    enabled: open,
  });
  const link = useMutation({
    mutationFn: (bookId: string | null) => api.linkBook(recording.id, bookId),
    onSettled: refresh,
  });
  const remove = useMutation({ mutationFn: () => api.deleteRecording(recording.id), onSettled: refresh });
  const transcribe = useMutation({
    mutationFn: () => api.transcribe(recording.id),
    onSettled: () => client.invalidateQueries({ queryKey: ["jobs"] }),
  });

  return (
    <li className="space-y-2 py-3">
      <div className="flex flex-wrap items-start gap-2">
        <Button
          variant="ghost"
          size="icon"
          aria-expanded={open}
          aria-label={`Chapters of ${recording.title}`}
          onClick={() => setOpen(!open)}
        >
          {open ? <ChevronDown /> : <ChevronRight />}
        </Button>
        <div className="min-w-0 flex-1 basis-48">
          <p className="truncate text-sm font-medium">{recording.title}</p>
          <p className="text-xs text-muted-foreground">
            {[recording.author, recording.narrator && `read by ${recording.narrator}`]
              .filter(Boolean)
              .join(" · ")}
            {(recording.author || recording.narrator) && " · "}
            {formatDuration(recording.duration_secs)} · {formatBytes(recording.size_bytes)} ·{" "}
            {recording.managed ? "copied" : "referenced"}
            {!recording.narrator && " · narrator not set"}
          </p>
        </div>
        <Select
          className="w-48"
          aria-label={`Ebook for ${recording.title}`}
          value={recording.book_id ?? ""}
          onChange={(e) => link.mutate(e.target.value || null)}
        >
          <option value="">No ebook linked</option>
          {books.map((book) => (
            <option key={book.id} value={book.id}>
              {book.title}
            </option>
          ))}
        </Select>
        <Button
          variant="ghost"
          size="icon"
          aria-label={`Remove ${recording.title} from the library`}
          onClick={() => {
            if (window.confirm(`Remove "${recording.title}" from the library? Your original files stay.`)) {
              remove.mutate();
            }
          }}
        >
          <Trash2 />
        </Button>
      </div>
      <div className="ml-11 flex flex-wrap items-center gap-2 text-sm">
        <Badge tone={step.kind === "done" ? "success" : step.kind === "transcribing" ? "primary" : "neutral"}>
          {step.label}
        </Badge>
        {recording.transcribed && <span className="text-xs text-muted-foreground">transcribed</span>}
        {step.kind === "narrator" && !open && (
          <Button variant="outline" size="sm" onClick={() => setOpen(true)}>
            Set narrator
          </Button>
        )}
        {step.kind === "transcribe" && (
          <Button
            variant="outline"
            size="sm"
            disabled={transcribe.isPending}
            aria-label={`Transcribe ${recording.title}`}
            onClick={() => transcribe.mutate()}
          >
            {recording.transcribed_chapters ? "Continue" : "Transcribe"}
          </Button>
        )}
        {(step.kind === "ebook" || step.kind === "dataset") && (
          <Link
            className="text-xs text-primary underline"
            to={`/datasets?recording=${recording.id}${step.kind === "ebook" ? "&source=transcript" : ""}`}
          >
            {step.kind === "ebook" ? "or build from the transcript" : "Build dataset"}
          </Link>
        )}
        {step.kind === "done" && (
          <Link className="text-xs text-primary underline" to="/datasets">
            View
          </Link>
        )}
      </div>
      <ErrorNote error={link.error ?? remove.error ?? detail.error ?? transcribe.error} />
      {open && <NarratorForm key={recording.narrator} recording={recording} />}
      {open && (
        <ol className="ml-11 space-y-0.5 text-xs text-muted-foreground">
          {detail.data?.chapters.map((chapter) => (
            <li key={chapter.position}>
              {chapter.title ?? `Chapter ${chapter.position + 1}`} ·{" "}
              {formatDuration(chapter.end_secs - chapter.start_secs)}
            </li>
          ))}
        </ol>
      )}
    </li>
  );
}

export default function LibraryPage() {
  const client = useQueryClient();
  const recordings = useQuery({ queryKey: ["library", "recordings"], queryFn: api.recordings });
  const books = useQuery({ queryKey: ["library", "books"], queryFn: api.books });
  const jobs = useQuery({ queryKey: ["jobs"], queryFn: api.jobs });
  const datasets = useQuery({ queryKey: ["datasets"], queryFn: api.datasets });
  const removeBook = useMutation({
    mutationFn: api.deleteBook,
    onSettled: () => client.invalidateQueries({ queryKey: ["library"] }),
  });
  const imports = (jobs.data ?? []).filter(
    (j) =>
      ["audio_import", "book_import", "recording_transcribe"].includes(j.kind) &&
      j.status !== "succeeded",
  );

  return (
    <>
      <PageHeader
        title="Audiobook library"
        description="Audiobooks and ebooks you are authorized to use. Originals are never changed."
      />
      <div className="grid gap-4 xl:grid-cols-5">
        <div className="min-w-0 space-y-4 xl:col-span-2">
          <Card title="Import">
            <Importer />
          </Card>
          <Card title="Imports and transcriptions">
            <JobList jobs={imports.slice(0, 5)} empty="Nothing is waiting." />
          </Card>
        </div>
        <div className="min-w-0 space-y-4 xl:col-span-3">
          <Card title="Audiobooks">
            <ErrorNote error={recordings.error} />
            {!recordings.data && !recordings.error && <Loading />}
            {recordings.data?.length === 0 && <Empty>No audiobooks yet.</Empty>}
            <BulkActions
              recordings={recordings.data ?? []}
              books={books.data ?? []}
              jobs={jobs.data ?? []}
              datasets={datasets.data ?? []}
            />
            <ul className="divide-y divide-border">
              {recordings.data?.map((recording) => (
                <RecordingRow
                  key={recording.id}
                  recording={recording}
                  books={books.data ?? []}
                  jobs={jobs.data ?? []}
                  datasets={datasets.data ?? []}
                />
              ))}
            </ul>
          </Card>
          <Card title="Ebooks">
            <ErrorNote error={books.error ?? removeBook.error} />
            {books.data?.length === 0 && <Empty>No ebooks yet.</Empty>}
            <ul className="divide-y divide-border">
              {books.data?.map((book) => (
                <li key={book.id} className="flex items-center gap-3 py-2">
                  <div className="min-w-0 flex-1">
                    <p className="truncate text-sm font-medium">{book.title}</p>
                    <p className="text-xs text-muted-foreground">
                      {book.authors.join(", ")}
                      {book.authors.length > 0 && " · "}
                      {book.chapter_count} sections · {book.words.toLocaleString()} words
                    </p>
                  </div>
                  <Button
                    variant="ghost"
                    size="icon"
                    aria-label={`Remove ${book.title} from the library`}
                    onClick={() => {
                      if (window.confirm(`Remove "${book.title}" from the library? Your original file stays.`)) {
                        removeBook.mutate(book.id);
                      }
                    }}
                  >
                    <Trash2 />
                  </Button>
                </li>
              ))}
            </ul>
          </Card>
        </div>
      </div>
    </>
  );
}
