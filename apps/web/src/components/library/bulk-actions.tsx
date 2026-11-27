import { useMutation, useQueryClient } from "@tanstack/react-query";
import { Link2, Mic, Text } from "lucide-react";
import { useState } from "react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/field";
import { ErrorNote } from "@/components/ui/layout";
import { api, type Dataset, type Job, type LibraryBook, type Recording } from "@/lib/api";
import { nextStep, suggestBooks, transcriptionHours } from "@/lib/library";

/** The things worth doing to many books at once. Renders nothing when there are none. */
export function BulkActions({
  recordings,
  books,
  jobs,
  datasets,
}: {
  recordings: Recording[];
  books: LibraryBook[];
  jobs: Job[];
  datasets: Dataset[];
}) {
  const client = useQueryClient();
  const [narrator, setNarrator] = useState("");
  const refresh = () => {
    void client.invalidateQueries({ queryKey: ["library"] });
    void client.invalidateQueries({ queryKey: ["jobs"] });
  };

  const unnamed = recordings.filter((r) => !r.narrator);
  const suggestions = suggestBooks(recordings, books);
  const untranscribed = recordings.filter(
    (r) => !r.transcribed && nextStep(r, jobs, datasets).kind === "transcribe",
  );

  const name = useMutation({
    mutationFn: async () => {
      for (const r of unnamed) await api.setNarrator(r.id, narrator);
    },
    onSettled: refresh,
  });
  const link = useMutation({
    mutationFn: async () => {
      for (const s of suggestions) await api.linkBook(s.recording.id, s.book.id);
    },
    onSettled: refresh,
  });
  const transcribe = useMutation({
    mutationFn: async () => {
      for (const r of untranscribed) await api.transcribe(r.id);
    },
    onSettled: refresh,
  });

  if (unnamed.length === 0 && suggestions.length === 0 && untranscribed.length < 2) return null;
  const hours = transcriptionHours(untranscribed);

  return (
    <div className="mb-4 space-y-3 rounded-lg bg-muted/50 p-3">
      {unnamed.length > 0 && (
        <form
          className="flex flex-wrap items-center gap-2 text-sm"
          onSubmit={(event) => {
            event.preventDefault();
            name.mutate();
          }}
        >
          <Mic className="size-4 text-muted-foreground" aria-hidden />
          <span>{unnamed.length} without a narrator:</span>
          <Input
            className="w-48"
            aria-label="Narrator for books without one"
            placeholder="Narrator"
            maxLength={300}
            value={narrator}
            onChange={(e) => setNarrator(e.target.value)}
          />
          <Button type="submit" size="sm" variant="outline" disabled={!narrator.trim() || name.isPending}>
            Set for all
          </Button>
        </form>
      )}
      {suggestions.length > 0 && (
        <div className="space-y-1 text-sm">
          <p>Ebooks that look like they belong to these audiobooks:</p>
          <ul className="text-xs text-muted-foreground">
            {suggestions.map((s) => (
              <li key={s.recording.id}>
                {s.recording.title} → {s.book.title}
              </li>
            ))}
          </ul>
          <Button size="sm" variant="outline" disabled={link.isPending} onClick={() => link.mutate()}>
            <Link2 /> Link {suggestions.length === 1 ? "it" : `all ${suggestions.length}`}
          </Button>
        </div>
      )}
      {untranscribed.length >= 2 && (
        <Button
          size="sm"
          variant="outline"
          disabled={transcribe.isPending}
          onClick={() => {
            const estimate = `about ${Math.max(1, Math.round(hours))} hours of GPU time on an RTX 5090`;
            if (
              window.confirm(
                `Queue ${untranscribed.length} audiobooks for transcription? That is ${estimate}, ` +
                  "one book after another. You can cancel them in the job queue.",
              )
            ) {
              transcribe.mutate();
            }
          }}
        >
          <Text /> Transcribe all {untranscribed.length}
        </Button>
      )}
      <ErrorNote error={name.error ?? link.error ?? transcribe.error} />
    </div>
  );
}
