import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { BookOpen, ChevronDown, ChevronRight, CornerLeftUp, FileAudio, Folder, Trash2 } from "lucide-react";
import { useState } from "react";

import { JobList } from "@/components/job-list";
import { Button } from "@/components/ui/button";
import { Input, Select } from "@/components/ui/field";
import { Badge, Card, Empty, ErrorNote, Loading, PageHeader } from "@/components/ui/layout";
import { api, type BrowseEntry, type LibraryBook, type Recording } from "@/lib/api";
import { formatBytes, formatDuration } from "@/lib/utils";

const icons = { directory: Folder, audio: FileAudio, book: BookOpen };

function parentOf(path: string): string {
  const trimmed = path.replace(/[\\/]+$/, "");
  return trimmed.slice(0, Math.max(trimmed.lastIndexOf("\\"), trimmed.lastIndexOf("/")));
}

function Importer() {
  const client = useQueryClient();
  const roots = useQuery({ queryKey: ["library", "roots"], queryFn: api.libraryRoots });
  const [path, setPath] = useState<string | null>(null);
  const [copy, setCopy] = useState(false);
  const listing = useQuery({
    queryKey: ["library", "browse", path],
    queryFn: () => api.browse(path ?? ""),
    enabled: path !== null,
  });
  const submit = useMutation({
    mutationFn: (item: { kind: "audio" | "book"; path: string }) => api.importItem({ ...item, copy }),
    onSuccess: () => client.invalidateQueries({ queryKey: ["jobs"] }),
  });
  const isRoot = path !== null && roots.data?.roots.includes(path);

  if (roots.data && roots.data.roots.length === 0) {
    return (
      <div className="space-y-2 text-sm text-muted-foreground">
        <p>No library folders are set up yet, so there is nothing to browse.</p>
        <p>
          Add the folders that hold your audiobooks and ebooks to{" "}
          <code className="break-all">{roots.data.config_file}</code>, then restart:
        </p>
        <pre className="overflow-x-auto rounded-lg bg-muted p-3">
          {"library_roots = [\"D:/Audiobooks\", \"D:/Ebooks\"]"}
        </pre>
        <p>
          You can also import any file from the command line:{" "}
          <code>narratorforge import audio &lt;path&gt;</code>
        </p>
      </div>
    );
  }

  const importButton = (entry: BrowseEntry) => {
    const kind = entry.kind === "book" ? "book" : "audio";
    const label = entry.kind === "directory" ? "Import folder as one audiobook" : "Import";
    return (
      <Button
        variant="outline"
        size="sm"
        disabled={submit.isPending}
        aria-label={`${label}: ${entry.name}`}
        onClick={() => submit.mutate({ kind, path: entry.path })}
      >
        {entry.kind === "directory" ? "Import folder" : "Import"}
      </Button>
    );
  };

  return (
    <div className="space-y-3">
      <ErrorNote error={roots.error ?? listing.error ?? submit.error} />
      <label className="flex items-center gap-2 text-sm">
        <input type="checkbox" checked={copy} onChange={(e) => setCopy(e.target.checked)} />
        Copy files into the NarratorForge library (otherwise they are referenced where they are)
      </label>
      {path === null ? (
        <ul className="min-w-0 space-y-1">
          {roots.data?.roots.map((root) => (
            <li key={root}>
              <Button
                variant="ghost"
                size="sm"
                className="max-w-full justify-start"
                title={root}
                onClick={() => setPath(root)}
              >
                <Folder />
                <span className="truncate">{root}</span>
              </Button>
            </li>
          ))}
        </ul>
      ) : (
        <>
          <div className="flex items-center gap-2">
            <Button variant="outline" size="sm" onClick={() => setPath(isRoot ? null : parentOf(path))}>
              <CornerLeftUp /> Up
            </Button>
            <span className="min-w-0 truncate text-xs text-muted-foreground">{path}</span>
          </div>
          {listing.data?.length === 0 && <Empty>No audiobooks or ebooks here.</Empty>}
          <ul className="max-h-96 divide-y divide-border overflow-y-auto">
            {listing.data?.map((entry) => {
              const Icon = icons[entry.kind];
              return (
                <li key={entry.path} className="flex items-center gap-3 py-1.5 text-sm">
                  <Icon className="size-4 shrink-0 text-muted-foreground" aria-hidden />
                  {entry.kind === "directory" ? (
                    <button
                      type="button"
                      className="min-w-0 flex-1 cursor-pointer truncate text-left hover:underline"
                      onClick={() => setPath(entry.path)}
                    >
                      {entry.name}
                    </button>
                  ) : (
                    <span className="min-w-0 flex-1 truncate">{entry.name}</span>
                  )}
                  {entry.size_bytes !== null && (
                    <span className="text-xs text-muted-foreground">{formatBytes(entry.size_bytes)}</span>
                  )}
                  {importButton(entry)}
                </li>
              );
            })}
          </ul>
        </>
      )}
    </div>
  );
}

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

function RecordingRow({ recording, books }: { recording: Recording; books: LibraryBook[] }) {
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
      <div className="flex items-start gap-2">
        <Button
          variant="ghost"
          size="icon"
          aria-expanded={open}
          aria-label={`Chapters of ${recording.title}`}
          onClick={() => setOpen(!open)}
        >
          {open ? <ChevronDown /> : <ChevronRight />}
        </Button>
        <div className="min-w-0 flex-1">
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
        {recording.transcribed ? (
          <Badge tone="success">transcribed</Badge>
        ) : (
          <Button
            variant="outline"
            size="sm"
            disabled={transcribe.isPending}
            aria-label={`Transcribe ${recording.title}`}
            onClick={() => transcribe.mutate()}
          >
            Transcribe
          </Button>
        )}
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
        <div className="space-y-4 xl:col-span-2">
          <Card title="Import">
            <Importer />
          </Card>
          <Card title="Imports and transcriptions">
            <JobList jobs={imports.slice(0, 5)} empty="Nothing is waiting." />
          </Card>
        </div>
        <div className="space-y-4 xl:col-span-3">
          <Card title="Audiobooks">
            <ErrorNote error={recordings.error} />
            {!recordings.data && !recordings.error && <Loading />}
            {recordings.data?.length === 0 && <Empty>No audiobooks yet.</Empty>}
            <ul className="divide-y divide-border">
              {recordings.data?.map((recording) => (
                <RecordingRow key={recording.id} recording={recording} books={books.data ?? []} />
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
