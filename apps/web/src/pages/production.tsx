import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Download, Pause, Play, RotateCcw, Square, Trash2 } from "lucide-react";
import { useState } from "react";
import { Link, useSearchParams } from "react-router";

import { NewProduction } from "@/components/production/new-production";
import { Button } from "@/components/ui/button";
import { Select } from "@/components/ui/field";
import { Badge, Card, Empty, ErrorNote, Loading, Meter, PageHeader, type Tone } from "@/components/ui/layout";
import { api, isPaused, isPausing, type ProductionSummary, type Segment, type SegmentStatus } from "@/lib/api";
import { formatBytes, formatDuration } from "@/lib/utils";

const PAGE = 25;
/** English narration runs at roughly this many characters per second. */
const CHARS_PER_SECOND = 15;

const statuses: Record<SegmentStatus, { label: string; tone: Tone }> = {
  pending: { label: "not generated", tone: "neutral" },
  passed: { label: "words checked", tone: "success" },
  needs_review: { label: "needs review", tone: "warning" },
  not_checked: { label: "not checked", tone: "neutral" },
  failed: { label: "failed", tone: "danger" },
};

function SegmentRow({ segment }: { segment: Segment }) {
  const client = useQueryClient();
  const [text, setText] = useState(segment.text);
  const [playing, setPlaying] = useState(false);
  const redo = useMutation({
    mutationFn: () =>
      api.redoSegment(segment.production_id, segment.id, text === segment.text ? {} : { text }),
    onSettled: () => client.invalidateQueries({ queryKey: ["productions"] }),
  });
  const status = statuses[segment.status];
  const changed = text !== segment.text;

  return (
    <li className="space-y-1.5 py-3">
      <div className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
        <Badge tone={status.tone}>{status.label}</Badge>
        <span>
          {segment.chapter_title}
          {segment.speaker && ` · ${segment.speaker}`}
          {segment.duration_secs !== null && ` · ${formatDuration(segment.duration_secs)}`}
        </span>
      </div>
      <textarea
        aria-label={`Text of passage ${segment.position + 1}`}
        className="w-full rounded-lg border border-border bg-background px-3 py-1.5 text-sm"
        rows={Math.min(5, Math.ceil(text.length / 70) || 1)}
        value={text}
        onChange={(e) => setText(e.target.value)}
      />
      {segment.status === "needs_review" && segment.heard && (
        <p className="text-xs text-muted-foreground">Heard: {segment.heard}</p>
      )}
      {segment.error && <p className="text-xs text-danger">{segment.error}</p>}
      <div className="flex flex-wrap items-center gap-2">
        {segment.audio &&
          (playing ? (
            // eslint-disable-next-line jsx-a11y/media-has-caption -- the text is shown above
            <audio controls autoPlay src={api.segmentAudioUrl(segment)} className="h-8 w-full" />
          ) : (
            <Button variant="outline" size="sm" onClick={() => setPlaying(true)}>
              <Play /> Listen
            </Button>
          ))}
        {(segment.status !== "pending" || changed) && (
          <Button variant="outline" size="sm" disabled={redo.isPending} onClick={() => redo.mutate()}>
            <RotateCcw /> {changed ? "Save and redo" : "Redo"}
          </Button>
        )}
      </div>
      <ErrorNote error={redo.error} />
    </li>
  );
}

function Segments({ id }: { id: string }) {
  const [status, setStatus] = useState<SegmentStatus | "">("");
  const [offset, setOffset] = useState(0);
  const segments = useQuery({
    queryKey: ["productions", id, "segments", status, offset],
    queryFn: () => api.segments(id, status, offset, PAGE),
  });
  return (
    <div>
      <div className="flex flex-wrap items-center gap-2">
        <Select
          className="w-44"
          aria-label="Show passages"
          value={status}
          onChange={(e) => {
            setStatus(e.target.value as SegmentStatus | "");
            setOffset(0);
          }}
        >
          <option value="">All passages</option>
          {Object.entries(statuses).map(([value, { label }]) => (
            <option key={value} value={value}>
              {label}
            </option>
          ))}
        </Select>
        <Button variant="outline" size="sm" disabled={offset === 0} onClick={() => setOffset(offset - PAGE)}>
          Previous
        </Button>
        <Button
          variant="outline"
          size="sm"
          disabled={(segments.data?.length ?? 0) < PAGE}
          onClick={() => setOffset(offset + PAGE)}
        >
          Next
        </Button>
      </div>
      <ErrorNote error={segments.error} />
      {segments.data?.length === 0 && <Empty>No passages here.</Empty>}
      <ul className="divide-y divide-border">
        {segments.data?.map((segment) => (
          // A new take replaces the row, so its text and player start afresh.
          <SegmentRow key={`${segment.id}-${segment.takes_asked}-${segment.status}`} segment={segment} />
        ))}
      </ul>
    </div>
  );
}

function VoicePreviews({
  summary,
  busy,
  refresh,
}: {
  summary: ProductionSummary;
  busy: boolean;
  refresh: () => void;
}) {
  const { production, voices, counts } = summary;
  const design = useMutation({
    mutationFn: () => api.designProductionVoices(production.id),
    onSettled: refresh,
  });
  const redo = useMutation({
    mutationFn: async (key: string) => {
      await api.redoProductionVoice(production.id, key);
      await api.designProductionVoices(production.id);
    },
    onSettled: refresh,
  });
  const disabled = busy || design.isPending || redo.isPending;

  return (
    <section aria-label="Voice previews" className="space-y-2 rounded-lg border border-border p-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="font-medium">Voice previews</h3>
        {voices.some((voice) => !voice.ready) && (
          <Button size="sm" variant="outline" disabled={disabled} onClick={() => design.mutate()}>
            Generate previews
          </Button>
        )}
      </div>
      <ul className="max-h-80 divide-y divide-border overflow-y-auto">
        {voices.map((voice) => (
          <li key={voice.key} className="space-y-2 py-2">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div>
                <p>{voice.name}</p>
                {voice.recorded
                  ? <p className="text-xs text-muted-foreground">Recorded reference</p>
                  : voice.description && <p className="text-xs text-muted-foreground">{voice.description}</p>}
              </div>
              {!voice.recorded && <Button
                size="sm"
                variant="outline"
                disabled={disabled || (!voice.ready && !summary.render_job?.error)}
                aria-label={`Try another voice for ${voice.name}`}
                onClick={() => {
                  if (counts.duration_secs === 0 || window.confirm(
                    `Try another voice for ${voice.name}? Any passages spoken by this voice will need to be generated again.`,
                  )) redo.mutate(voice.key);
                }}
              >
                <RotateCcw /> Try another
              </Button>}
            </div>
            {voice.ready && <p className="text-xs text-muted-foreground">{voice.transcript ?? summary.voice_preview_text}</p>}
            {voice.ready && (
              // eslint-disable-next-line jsx-a11y/media-has-caption -- the preview text is shown above
              <audio
                controls
                preload="none"
                aria-label={`${voice.name} voice preview`}
                src={api.productionVoiceAudioUrl(production.id, voice.key, voice.take)}
                className="h-8 w-full"
              />
            )}
          </li>
        ))}
      </ul>
      <ErrorNote error={redo.error ?? design.error} />
    </section>
  );
}

function CastRevision({ summary, onCreated }: { summary: ProductionSummary; onCreated: (id: string) => void }) {
  const client = useQueryClient();
  const [open, setOpen] = useState(false);
  const [bookId, setBookId] = useState(summary.production.settings.book_id ?? "");
  const books = useQuery({ queryKey: ["library", "books"], queryFn: api.books, enabled: open && !summary.production.settings.book_id });
  const revise = useMutation({
    mutationFn: () => api.reviseProductionCast(summary.production.id, bookId),
    onSuccess: (production) => {
      onCreated(production.id);
      void client.invalidateQueries({ queryKey: ["productions"] });
    },
  });
  return (
    <details onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary className="cursor-pointer">Prepare a cast revision</summary>
      <p className="my-2 text-xs text-muted-foreground">Make a separate draft with the current cast and reuse matching narration.</p>
      {!summary.production.settings.book_id && (
        <Select aria-label="Original ebook" value={bookId} onChange={(event) => setBookId(event.target.value)}>
          <option value="">Choose the ebook used in this audiobook</option>
          {books.data?.map((book) => <option key={book.id} value={book.id}>{book.title}</option>)}
        </Select>
      )}
      <Button className="my-2" variant="outline" size="sm" disabled={!bookId || revise.isPending} onClick={() => revise.mutate()}>
        {revise.isPending ? "Preparing…" : "Create draft"}
      </Button>
      <ErrorNote error={books.error ?? revise.error} />
    </details>
  );
}

function Detail({ summary, onCreated }: { summary: ProductionSummary; onCreated: (id: string) => void }) {
  const client = useQueryClient();
  const { production, counts, render_job: render, export_job: exporting, files } = summary;
  const refresh = () => {
    void client.invalidateQueries({ queryKey: ["productions"] });
    void client.invalidateQueries({ queryKey: ["jobs"] });
  };
  const generate = useMutation({ mutationFn: () => api.renderProduction(production.id), onSettled: refresh });
  const cancel = useMutation({ mutationFn: api.cancelJob, onSettled: refresh });
  const pause = useMutation({ mutationFn: () => api.pauseProduction(production.id), onSettled: refresh });
  const encode = useMutation({
    mutationFn: (format: string) => api.exportProduction(production.id, format),
    onSettled: refresh,
  });
  const remove = useMutation({ mutationFn: () => api.deleteProduction(production.id), onSettled: refresh });

  const active = (status?: string) => status === "queued" || status === "running";
  const rendering = active(render?.status);
  const paused = render ? isPaused(render) : false;
  const pausing = render ? isPausing(render) : false;
  const unfinished = counts.pending + counts.failed;
  const made = counts.total - counts.pending;
  const left = formatDuration(counts.pending_chars / CHARS_PER_SECOND);

  return (
    <Card
      title={production.title}
      actions={
        <div className="flex gap-2">
          {rendering && render ? (
            <>
              {render.status === "running" && (
                <Button
                  size="sm"
                  disabled={pausing || pause.isPending}
                  title="Finish the current passage, then stop and free the GPU. Resume continues where it stopped."
                  onClick={() => pause.mutate()}
                >
                  <Pause /> {pausing ? "Pausing…" : "Pause"}
                </Button>
              )}
              <Button
                size="sm"
                variant="outline"
                onClick={() => {
                  if (
                    window.confirm(
                      "Stop generating? Finished passages are kept, but a queued export is cancelled. Use Pause to stop for a while.",
                    )
                  )
                    cancel.mutate(render.id);
                }}
              >
                <Square /> Stop
              </Button>
            </>
          ) : (
            unfinished > 0 && (
              <Button size="sm" disabled={generate.isPending} onClick={() => generate.mutate()}>
                <Play /> {paused ? "Resume" : made > 0 ? "Continue" : "Generate"}
              </Button>
            )
          )}
          <Button
            size="icon"
            variant="ghost"
            disabled={rendering}
            aria-label={`Delete ${production.title}`}
            onClick={() => {
              if (window.confirm(`Delete "${production.title}" with its audio and exports?`)) remove.mutate();
            }}
          >
            <Trash2 />
          </Button>
        </div>
      }
    >
      <div className="space-y-3 text-sm">
        <p className="text-muted-foreground">
          {made} of {counts.total} passages · {formatDuration(counts.duration_secs)} generated
          {counts.pending > 0 && ` · about ${left} of audio to go`}
          {production.settings.voice && ` · voice ${production.settings.voice.name}`}
        </p>
        <Meter label="Passages generated" value={made} max={counts.total} />
        {counts.needs_review + counts.failed > 0 && (
          <p className="flex gap-2">
            {counts.needs_review > 0 && (
              <Link to={`/quality?production=${production.id}`} className="inline-flex items-center gap-1">
                <Badge tone="warning">{counts.needs_review} to review</Badge>
                <span className="text-xs text-primary underline">Open quality review</span>
              </Link>
            )}
            {counts.failed > 0 && <Badge tone="danger">{counts.failed} failed</Badge>}
          </p>
        )}
        {render && render.status !== "succeeded" && (
          <p className="text-xs text-muted-foreground">
            {paused
              ? "paused · press Resume to continue where it stopped"
              : `${render.status}${render.message ? ` · ${render.message}` : ""}`}
          </p>
        )}
        {render?.error && <p className="break-words text-xs text-danger">{render.error}</p>}
        {summary.voices.length > 0 && (
          <VoicePreviews summary={summary} busy={rendering || active(exporting?.status)} refresh={refresh} />
        )}
        <div className="flex flex-wrap items-center gap-2">
          <span className="font-medium">Export</span>
          {["m4b", "mp3", "flac"].map((format) => (
            <Button
              key={format}
              size="sm"
              variant="outline"
              disabled={unfinished > 0 || active(exporting?.status)}
              onClick={() => encode.mutate(format)}
            >
              {format.toUpperCase()}
            </Button>
          ))}
          {unfinished > 0 && <span className="text-xs text-muted-foreground">after every passage has audio</span>}
          {active(exporting?.status) && <span className="text-xs text-muted-foreground">{exporting?.message}</span>}
        </div>
        {exporting?.error && <p className="break-words text-xs text-danger">{exporting.error}</p>}
        {unfinished === 0 && !rendering && !active(exporting?.status) && <CastRevision summary={summary} onCreated={onCreated} />}
        {files.length > 0 && (
          <ul className="max-h-40 space-y-1 overflow-y-auto">
            {files.map((file) => (
              <li key={`${file.format}/${file.name}`}>
                <a
                  className="inline-flex items-center gap-1.5 text-primary underline"
                  href={api.productionFileUrl(production.id, file.format, file.name)}
                  download={file.name}
                >
                  <Download className="size-3.5" aria-hidden />
                  <span className="break-all">{file.name}</span>
                </a>{" "}
                <span className="text-xs text-muted-foreground">{formatBytes(file.size_bytes)}</span>
              </li>
            ))}
          </ul>
        )}
        <p className="break-all text-xs text-muted-foreground">{summary.folder}</p>
        <ErrorNote error={generate.error ?? cancel.error ?? pause.error ?? encode.error ?? remove.error} />
        <Segments id={production.id} />
      </div>
    </Card>
  );
}

export default function ProductionPage() {
  const productions = useQuery({ queryKey: ["productions"], queryFn: api.productions });
  const [params, setParams] = useSearchParams();
  const selected = params.get("production");
  const setSelected = (id: string) => setParams({ production: id });
  const list = productions.data ?? [];
  const current = list.find((p) => p.production.id === selected) ?? list[0];

  return (
    <>
      <PageHeader title="Production studio" description="Turn an ebook into a chaptered audiobook." />
      <ErrorNote error={productions.error} />
      <div className="grid gap-4 xl:grid-cols-5">
        <div className="min-w-0 space-y-4 xl:col-span-2">
          <Card title="New audiobook">
            <NewProduction onCreated={setSelected} />
          </Card>
          <Card title="Audiobooks in production">
            {!productions.data && !productions.error && <Loading />}
            {productions.data?.length === 0 && <Empty>None yet.</Empty>}
            <ul className="space-y-1">
              {list.map(({ production, counts }) => (
                <li key={production.id}>
                  <Button
                    variant={current?.production.id === production.id ? "outline" : "ghost"}
                    className="w-full justify-between"
                    onClick={() => setSelected(production.id)}
                  >
                    <span className="truncate">{production.title}</span>
                    <span className="text-xs text-muted-foreground">
                      {counts.total - counts.pending}/{counts.total}
                    </span>
                  </Button>
                </li>
              ))}
            </ul>
          </Card>
        </div>
        <div className="min-w-0 xl:col-span-3">
          {current && <Detail key={current.production.id} summary={current} onCreated={setSelected} />}
        </div>
      </div>
    </>
  );
}
