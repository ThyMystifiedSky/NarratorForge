import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Check,
  ChevronLeft,
  ChevronRight,
  Ear,
  Pause,
  Pencil,
  Play,
  RotateCcw,
  Sparkles,
  Undo2,
  Volume2,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { Link, useSearchParams } from "react-router";

import { WordChecks } from "@/components/production/word-check";
import { Button } from "@/components/ui/button";
import { Input, Select, Textarea } from "@/components/ui/field";
import { Badge, Card, Empty, ErrorNote, Loading, PageHeader } from "@/components/ui/layout";
import {
  api,
  isPaused,
  type BookName,
  type FlaggedSegment,
  type Job,
  type Pronunciation,
  type Review,
  type ReviewPart,
} from "@/lib/api";
import { cn } from "@/lib/utils";

const AUTOPLAY_KEY = "narratorforge.review.autoplay";

function readAutoplay(): boolean {
  try {
    return window.localStorage.getItem(AUTOPLAY_KEY) !== "off";
  } catch {
    return true;
  }
}

function saveAutoplay(on: boolean) {
  try {
    window.localStorage.setItem(AUTOPLAY_KEY, on ? "on" : "off");
  } catch {
    // Only a convenience.
  }
}

const active = (job: Job | null | undefined) => job?.status === "queued" || job?.status === "running";

/** The spoken text with what went wrong marked in place. */
export function Marked({ parts }: { parts: ReviewPart[] }) {
  return (
    <p className="text-base leading-relaxed">
      {parts.map((part, index) => {
        switch (part.mark) {
          case "missing":
            return (
              <del key={index} className="rounded bg-danger/15 px-0.5 text-danger decoration-2" title="Not heard">
                {part.text}
              </del>
            );
          case "changed":
            return (
              <span key={index} className="rounded bg-warning/15 px-0.5" title={`Heard as "${part.heard}"`}>
                <span className="underline decoration-warning decoration-wavy">{part.text}</span>
                <span className="ml-1 text-xs text-warning">({part.heard})</span>
              </span>
            );
          case "added":
            return (
              <ins
                key={index}
                className="mx-0.5 rounded bg-primary/15 px-1 text-sm text-primary no-underline"
                title="Heard, but not in the text"
              >
                +{part.text}
              </ins>
            );
          default:
            return <span key={index}>{part.text}</span>;
        }
      })}
    </p>
  );
}

function Summary({ id, review, refresh }: { id: string; review: Review; refresh: () => void }) {
  const [includeOlder, setIncludeOlder] = useState(false);
  const extra = review.outdated_readings;
  const includeOutdated = includeOlder && extra > 0;
  const fix = useMutation({ mutationFn: () => api.fixFlagged(id, includeOutdated), onSettled: refresh });
  const pause = useMutation({ mutationFn: () => api.pauseProduction(id), onSettled: refresh });
  const resume = useMutation({ mutationFn: () => api.renderProduction(id), onSettled: refresh });
  const { counts, render_job: render, export_job: exporting } = review;
  const working = active(render);
  const paused = render ? isPaused(render) : false;
  const fixing = working && Array.isArray(render?.params.fix);

  return (
    <Card
      title="Where this book stands"
      actions={
        working ? (
          render?.status === "running" && (
            <Button size="sm" variant="outline" disabled={pause.isPending} onClick={() => pause.mutate()}>
              <Pause /> Pause
            </Button>
          )
        ) : paused ? (
          <Button size="sm" disabled={resume.isPending} onClick={() => resume.mutate()}>
            <Play /> Resume
          </Button>
        ) : (
          <Button
            size="sm"
            disabled={(!counts.needs_review && !includeOutdated) || fix.isPending}
            title="Listens to every flagged passage again knowing the book's names, then tries up to five new takes of the rest. The audiobook is exported again afterwards."
            onClick={() => fix.mutate()}
          >
            <Sparkles /> Fix automatically
          </Button>
        )
      }
    >
      <div className="space-y-2 text-sm">
        <p className="flex flex-wrap gap-2">
          <Badge tone={counts.needs_review > 0 ? "warning" : "success"}>{counts.needs_review} to review</Badge>
          {review.settled_by_names > 0 && <Badge tone="success">{review.settled_by_names} settled by names</Badge>}
          {review.kept > 0 && <Badge>{review.kept} kept by you</Badge>}
          {review.edited > 0 && <Badge>{review.edited} with edited text</Badge>}
          {counts.pending > 0 && <Badge tone="primary">{counts.pending} being generated</Badge>}
          {counts.failed > 0 && <Badge tone="danger">{counts.failed} failed</Badge>}
        </p>
        {!working && !paused && extra > 0 && (
          <label className="flex items-start gap-2 text-xs">
            <input type="checkbox" checked={includeOlder} disabled={fix.isPending}
              onChange={(event) => setIncludeOlder(event.target.checked)} />
            <span>
              Also regenerate {extra} previously passed {extra === 1 ? "passage" : "passages"}.
              These transcripts fail current checks for acronyms, headings, numbers, short lines, links or sound effects.
              Passages you kept or edited are excluded from this group.
            </span>
          </label>
        )}
        {working && (
          <p className="text-xs text-muted-foreground">
            {fixing ? "Fixing flagged passages" : "Generating"} · {render?.message ?? render?.status}
          </p>
        )}
        {paused && <p className="text-xs text-muted-foreground">Paused. Resume continues where it stopped.</p>}
        {!working && !paused && counts.needs_review > 0 && (
          <p className="text-xs text-muted-foreground">
            Start with <strong>Fix automatically</strong>. It settles what it can without you; listen to what
            is left below.
          </p>
        )}
        {exporting && (
          <p className="text-xs text-muted-foreground">
            {exporting.status === "succeeded"
              ? "The exported audiobook includes every change so far."
              : exporting.status === "queued"
                ? "The audiobook will be exported again when generation finishes."
                : exporting.status === "running"
                  ? `Exporting · ${exporting.message ?? ""}`
                  : `Last export ${exporting.status}${exporting.error ? `: ${exporting.error}` : ""}`}
          </p>
        )}
        <ErrorNote error={fix.error ?? pause.error ?? resume.error} />
      </div>
    </Card>
  );
}

function isTyping(target: EventTarget | null): boolean {
  const element = target as HTMLElement | null;
  return !!element && (element.tagName === "INPUT" || element.tagName === "TEXTAREA" || element.tagName === "SELECT" || element.isContentEditable);
}

function Passage({
  segment,
  autoplay,
  onDone,
}: {
  segment: FlaggedSegment;
  autoplay: boolean;
  onDone: () => void;
}) {
  const client = useQueryClient();
  const audio = useRef<HTMLAudioElement>(null);
  const before = useRef<HTMLAudioElement>(null);
  const editor = useRef<HTMLTextAreaElement>(null);
  const [editing, setEditing] = useState(false);
  // The keyboard brings the editor up, so the cursor goes straight into it.
  useEffect(() => {
    if (editing) editor.current?.focus();
  }, [editing]);
  const [text, setText] = useState(segment.text);
  const settle = () => {
    onDone();
    void client.invalidateQueries({ queryKey: ["productions"] });
  };
  const keep = useMutation({ mutationFn: () => api.keepSegment(segment.production_id, segment.id), onSuccess: settle });
  const redo = useMutation({
    mutationFn: (change: { text?: string }) => api.redoSegment(segment.production_id, segment.id, change),
    onSuccess: settle,
  });
  const previous = useQuery({
    queryKey: ["productions", segment.production_id, "segments", "at", segment.position - 1],
    queryFn: () => api.segments(segment.production_id, "", segment.position - 1, 1),
    enabled: segment.position > 0,
  });
  const prior = previous.data?.[0];
  const busy = keep.isPending || redo.isPending;

  useEffect(() => {
    if (autoplay) void audio.current?.play().catch(() => undefined);
  }, [autoplay, segment.id]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (editing || isTyping(event.target) || event.ctrlKey || event.metaKey || event.altKey || busy) return;
      const key = event.key.toLowerCase();
      if (key === "k") keep.mutate();
      else if (key === "r") redo.mutate({});
      else if (key === "e") setEditing(true);
      else if (key === "b" && before.current) void before.current.play();
      else if (key === " ") {
        event.preventDefault();
        const player = audio.current;
        if (player) void (player.paused ? player.play() : Promise.resolve(player.pause()));
      } else return;
      event.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const save = () => {
    if (text.trim() && text !== segment.text) redo.mutate({ text });
  };

  return (
    <div className="space-y-3">
      <section aria-label="Ebook text" className="space-y-1 rounded-md border border-border bg-background p-3">
        <h3 className="text-xs font-medium text-muted-foreground">Ebook text</h3>
        <p className="whitespace-pre-wrap break-words leading-relaxed">{segment.original_text ?? segment.text}</p>
      </section>
      {editing ? (
        <div className="space-y-2">
          <Textarea
            aria-label="Passage text"
            ref={editor}
            className="min-h-24 text-base"
            value={text}
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
                e.preventDefault();
                save();
              } else if (e.key === "Escape") {
                setEditing(false);
                setText(segment.text);
              }
            }}
          />
          <div className="flex flex-wrap gap-2">
            <Button size="sm" disabled={busy || !text.trim() || text === segment.text} onClick={save}>
              <RotateCcw /> Save and generate
            </Button>
            <Button size="sm" variant="ghost" onClick={() => { setEditing(false); setText(segment.text); }}>
              Cancel
            </Button>
            <span className="self-center text-xs text-muted-foreground">Ctrl+Enter saves · Esc cancels</span>
          </div>
        </div>
      ) : (
        <div className="space-y-1">
          <h3 className="text-xs font-medium text-muted-foreground">Audio comparison</h3>
          <Marked parts={segment.parts} />
          {segment.spoken && segment.original_text && (
            <p className="text-xs text-muted-foreground">
              Edited text: <span className="italic">{segment.text}</span>
            </p>
          )}
        </div>
      )}
      {/* eslint-disable-next-line jsx-a11y/media-has-caption -- the text is shown above */}
      <audio ref={audio} controls preload="auto" src={api.segmentAudioUrl(segment)} className="h-9 w-full" aria-label="Flagged passage" />
      {prior?.audio && (
        // eslint-disable-next-line jsx-a11y/media-has-caption -- context only
        <audio ref={before} preload="none" src={api.segmentAudioUrl(prior)} className="hidden" />
      )}
      <div className="flex flex-wrap gap-2">
        <Button size="sm" disabled={busy} onClick={() => keep.mutate()} title="It sounds right. (K)">
          <Check /> Sounds fine <kbd className="ml-1 text-[10px] opacity-70">K</kbd>
        </Button>
        <Button size="sm" variant="outline" disabled={busy} onClick={() => redo.mutate({})} title="Generate it again with a new take. (R)">
          <RotateCcw /> New take <kbd className="ml-1 text-[10px] opacity-70">R</kbd>
        </Button>
        <Button size="sm" variant="outline" disabled={busy || editing} onClick={() => setEditing(true)} title="Change the words the voice is given. (E)">
          <Pencil /> Edit text <kbd className="ml-1 text-[10px] opacity-70">E</kbd>
        </Button>
        {segment.original_text && (
          <Button size="sm" variant="ghost" disabled={busy} onClick={() => redo.mutate({ text: segment.original_text ?? undefined })}>
            <Undo2 /> Restore book text
          </Button>
        )}
        {prior?.audio && (
          <Button size="sm" variant="ghost" onClick={() => void before.current?.play()} title="Hear the passage before it. (B)">
            <Volume2 /> Before <kbd className="ml-1 text-[10px] opacity-70">B</kbd>
          </Button>
        )}
      </div>
      <ErrorNote error={keep.error ?? redo.error} />
    </div>
  );
}

function Queue({ review }: { review: Review }) {
  const [index, setIndex] = useState(0);
  const [autoplay, setAutoplay] = useState(readAutoplay);
  const flagged = review.flagged;
  const at = Math.min(index, Math.max(0, flagged.length - 1));
  const current = flagged[at];

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (isTyping(event.target) || event.ctrlKey || event.metaKey || event.altKey) return;
      if (event.key === "ArrowRight" || event.key.toLowerCase() === "n") setIndex(Math.min(at + 1, flagged.length - 1));
      else if (event.key === "ArrowLeft" || event.key.toLowerCase() === "p") setIndex(Math.max(at - 1, 0));
      else return;
      event.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [at, flagged.length]);

  return (
    <Card
      title={flagged.length > 0 ? `Listen · ${at + 1} of ${flagged.length}, worst first` : "Listen"}
      actions={
        <div className="flex items-center gap-1">
          <label className="mr-2 flex items-center gap-1.5 text-xs text-muted-foreground">
            <input
              type="checkbox"
              checked={autoplay}
              onChange={(e) => {
                setAutoplay(e.target.checked);
                saveAutoplay(e.target.checked);
              }}
            />
            Play automatically
          </label>
          <Button size="icon" variant="ghost" aria-label="Previous flagged passage" disabled={at === 0} onClick={() => setIndex(at - 1)}>
            <ChevronLeft />
          </Button>
          <Button
            size="icon"
            variant="ghost"
            aria-label="Next flagged passage"
            disabled={at >= flagged.length - 1}
            onClick={() => setIndex(at + 1)}
          >
            <ChevronRight />
          </Button>
        </div>
      }
    >
      {current ? (
        <div className="space-y-3">
          <p className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
            <span>{current.chapter_title}</span>
            <span>· passage {current.position + 1}</span>
            <span>· {current.errors} {current.errors === 1 ? "difference" : "differences"}</span>
          </p>
          {current.quality_issue && (
            <div className="space-y-2 rounded-md border border-warning/40 bg-warning/5 p-3 text-sm">
              <p>{current.quality_issue.message}</p>
              {current.quality_issue.sample_id && (
                <div className="space-y-1">
                  <p className="text-xs text-muted-foreground">Earlier recording by this narrator</p>
                  {/* eslint-disable-next-line jsx-a11y/media-has-caption -- an audio-only pronunciation reference */}
                  <audio controls preload="none" className="h-9 w-full" aria-label="Earlier narrator sample"
                    src={api.sampleAudioUrl(current.quality_issue.sample_id)} />
                </div>
              )}
            </div>
          )}
          <Passage key={`${current.id}-${current.takes_asked}`} segment={current} autoplay={autoplay} onDone={() => setIndex(at)} />
          <p className="border-t border-border pt-3 text-xs text-muted-foreground">
            Keys: <kbd>Space</kbd> play or pause · <kbd>K</kbd> sounds fine · <kbd>R</kbd> new take · <kbd>E</kbd> edit ·{" "}
            <kbd>B</kbd> passage before · <kbd>←</kbd> <kbd>→</kbd> move. A new take or an edit is generated straight away and
            the audiobook is exported again afterwards; if it is still flagged it comes back here.
          </p>
          <p className="text-xs text-muted-foreground">
            <span className="rounded bg-danger/15 px-1 text-danger line-through">not heard</span>{" "}
            <span className="rounded bg-warning/15 px-1">heard differently</span>{" "}
            <span className="rounded bg-primary/15 px-1 text-primary">+heard but not written</span>
          </p>
        </div>
      ) : (
        <Empty>Nothing is waiting for you. Every passage passed its check or was settled.</Empty>
      )}
    </Card>
  );
}

function NameRow({
  name,
  value,
  production,
  onChange,
  onCheck,
}: {
  name: BookName;
  value: string;
  production: string;
  onChange: (value: string) => void;
  onCheck: () => void;
}) {
  const player = useRef<HTMLAudioElement>(null);
  return (
    <li className="flex flex-wrap items-center gap-2 py-1.5">
      <span className="w-36 truncate font-medium" title={name.name}>
        {name.name}
      </span>
      <span className="w-12 text-right text-xs tabular-nums text-muted-foreground">{name.count}×</span>
      {name.example ? (
        <>
          <Button size="icon" variant="ghost" aria-label={`Hear ${name.name}`} onClick={() => void player.current?.play()}>
            <Volume2 />
          </Button>
          {/* eslint-disable-next-line jsx-a11y/media-has-caption -- a single word in context */}
          <audio
            ref={player}
            preload="none"
            className="hidden"
            src={api.segmentAudioUrl({ production_id: production, id: name.example.segment_id, takes_asked: name.example.takes_asked })}
          />
        </>
      ) : (
        <span className="size-9" />
      )}
      <Input
        className="h-8 min-w-32 flex-1"
        aria-label={`Say ${name.name} as`}
        placeholder="Say it as… (leave empty to keep)"
        value={value}
        onChange={(e) => onChange(e.target.value)}
      />
      <Button size="icon" variant="ghost" aria-label={`Check how ${name.name} sounds everywhere`} title="Hear this name in every passage" onClick={onCheck}>
        <Ear />
      </Button>
    </li>
  );
}

function Names({
  id,
  review,
  refresh,
  onCheck,
}: {
  id: string;
  review: Review;
  refresh: () => void;
  onCheck: (word: string) => void;
}) {
  const saved = useMemo(() => {
    const map: Record<string, string> = {};
    for (const entry of review.pronunciations) map[entry.written.toLowerCase()] = entry.spoken;
    return map;
  }, [review.pronunciations]);
  const [draft, setDraft] = useState<Record<string, string>>({});
  const [filter, setFilter] = useState("");
  const [showAll, setShowAll] = useState(false);
  const [extra, setExtra] = useState({ written: "", spoken: "" });
  const save = useMutation({
    mutationFn: (list: Pronunciation[]) => api.setPronunciations(id, list),
    onSuccess: () => {
      setDraft({});
      setExtra({ written: "", spoken: "" });
      refresh();
    },
  });

  const value = (written: string) => draft[written.toLowerCase()] ?? saved[written.toLowerCase()] ?? "";
  const changed = Object.keys(draft).some((key) => (draft[key] ?? "") !== (saved[key] ?? "")) || (extra.written.trim() && extra.spoken.trim());
  const shown = review.names.filter((n) => n.name.toLowerCase().includes(filter.toLowerCase()));
  const visible = showAll || filter ? shown : shown.slice(0, 30);

  const submit = () => {
    const merged = new Map<string, Pronunciation>();
    for (const entry of review.pronunciations) merged.set(entry.written.toLowerCase(), entry);
    for (const [key, spoken] of Object.entries(draft)) {
      const written = review.names.find((n) => n.name.toLowerCase() === key)?.name ?? merged.get(key)?.written ?? key;
      if (spoken.trim()) merged.set(key, { written, spoken: spoken.trim() });
      else merged.delete(key);
    }
    if (extra.written.trim() && extra.spoken.trim()) {
      merged.set(extra.written.trim().toLowerCase(), { written: extra.written.trim(), spoken: extra.spoken.trim() });
    }
    save.mutate([...merged.values()]);
  };

  const others = review.pronunciations.filter((p) => !review.names.some((n) => n.name.toLowerCase() === p.written.toLowerCase()));

  return (
    <Card title="Names and pronunciation">
      <div className="space-y-3 text-sm">
        <p className="text-xs text-muted-foreground">
          Names this book uses, most frequent first. Press the speaker to hear one in a passage, or the ear to hear it in
          every passage. If the voice says it wrong, type how it should sound (for example <em>Kay-vesh</em>) and save:
          every passage with it is generated again and the audiobook is exported again. Later books in the same series
          start with these respellings.
        </p>
        <Input aria-label="Find a name" placeholder="Find a name" value={filter} onChange={(e) => setFilter(e.target.value)} />
        {review.names.length === 0 && <Empty>No invented names were found.</Empty>}
        <ul className="divide-y divide-border">
          {visible.map((name) => (
            <NameRow
              key={name.name}
              name={name}
              production={id}
              value={value(name.name)}
              onChange={(spoken) => setDraft({ ...draft, [name.name.toLowerCase()]: spoken })}
              onCheck={() => onCheck(name.name)}
            />
          ))}
        </ul>
        {!filter && !showAll && shown.length > visible.length && (
          <Button size="sm" variant="ghost" onClick={() => setShowAll(true)}>
            Show all {shown.length} names
          </Button>
        )}
        {others.length > 0 && (
          <p className="text-xs text-muted-foreground">
            Other respellings: {others.map((p) => `${p.written} → ${p.spoken}`).join(", ")}
          </p>
        )}
        <div className="flex flex-wrap items-center gap-2">
          <Input
            className="h-8 w-36"
            aria-label="Another word"
            placeholder="Another word"
            value={extra.written}
            onChange={(e) => setExtra({ ...extra, written: e.target.value })}
          />
          <Input
            className="h-8 min-w-32 flex-1"
            aria-label="Say the other word as"
            placeholder="Say it as…"
            value={extra.spoken}
            onChange={(e) => setExtra({ ...extra, spoken: e.target.value })}
          />
        </div>
        <div className="flex items-center gap-3">
          <Button size="sm" disabled={!changed || save.isPending} onClick={submit}>
            Save respellings
          </Button>
          {save.data && (
            <span className="text-xs text-muted-foreground" role="status">
              {save.data.redone === 0
                ? "Saved. No passage needed generating again."
                : `Saved. ${save.data.redone} passages are being generated again.`}
            </span>
          )}
        </div>
        <ErrorNote error={save.error} />
      </div>
    </Card>
  );
}

type Tab = "flagged" | "names" | "words";

const TABS: { id: Tab; label: string; hint: string }[] = [
  {
    id: "flagged",
    label: "Flagged passages",
    hint: "Passages where the words heard did not match the text. Fix automatically first, then listen to what is left.",
  },
  {
    id: "names",
    label: "Names and pronunciation",
    hint: "Tell the voice how to say a name by typing a respelling. Every passage with it is generated again.",
  },
  {
    id: "words",
    label: "Check a word",
    hint: "Hear one name in every passage that says it, mark the ones that sound wrong, and retake them until they sound right.",
  },
];

export default function QualityPage() {
  const client = useQueryClient();
  const [params, setParams] = useSearchParams();
  const productions = useQuery({ queryKey: ["productions"], queryFn: api.productions });
  const list = productions.data ?? [];
  const wanted = params.get("production");
  const tab = (params.get("tab") ?? "flagged") as Tab;
  const word = params.get("word");
  const go = (next: { tab?: Tab; word?: string | null; production?: string }) => {
    const values: Record<string, string> = {};
    const production = next.production ?? id;
    if (production) values.production = production;
    values.tab = next.tab ?? tab;
    const w = next.word === undefined ? word : next.word;
    if (w && values.tab === "words" && !next.production) values.word = w;
    setParams(values);
  };
  const chosen =
    list.find((p) => p.production.id === wanted) ?? list.find((p) => p.counts.needs_review > 0) ?? list[0];
  const id = chosen?.production.id;
  const review = useQuery({
    queryKey: ["productions", id, "review"],
    queryFn: () => api.review(id ?? ""),
    enabled: !!id,
    refetchInterval: (query) => {
      const data = query.state.data;
      return data && (active(data.render_job) || active(data.export_job)) ? 3000 : false;
    },
  });
  const refresh = () => {
    void client.invalidateQueries({ queryKey: ["productions"] });
    void client.invalidateQueries({ queryKey: ["jobs"] });
  };

  return (
    <>
      <PageHeader
        title="Quality review"
        description="Find and fix what sounds wrong: passages the word check flagged, names, and single words heard across the book."
        actions={
          list.length > 1 && (
            <Select
              className="w-72"
              aria-label="Audiobook"
              value={id ?? ""}
              onChange={(e) => go({ production: e.target.value })}
            >
              {list.map(({ production, counts }) => (
                <option key={production.id} value={production.id}>
                  {production.title} ({counts.needs_review} to review)
                </option>
              ))}
            </Select>
          )
        }
      />
      <ErrorNote error={productions.error ?? review.error} />
      {!productions.data && !productions.error && <Loading />}
      {productions.data?.length === 0 && (
        <Card>
          <Empty>
            Nothing to review yet. Generate an audiobook in the <Link className="text-primary underline" to="/production">production studio</Link> first.
          </Empty>
        </Card>
      )}
      {id && review.data && (
        <div className="space-y-4">
          <div role="tablist" aria-label="What to review" className="flex flex-wrap gap-1 border-b border-border">
            {TABS.map((t) => (
              <button
                key={t.id}
                type="button"
                role="tab"
                aria-selected={tab === t.id}
                className={cn(
                  "-mb-px border-b-2 px-3 py-2 text-sm",
                  tab === t.id ? "border-primary font-medium text-primary" : "border-transparent text-muted-foreground hover:text-foreground",
                )}
                onClick={() => go({ tab: t.id })}
              >
                {t.label}
                {t.id === "flagged" && review.data.counts.needs_review > 0 && (
                  <span className="ml-2 rounded bg-warning/15 px-1.5 text-xs text-warning">{review.data.counts.needs_review}</span>
                )}
              </button>
            ))}
          </div>
          <p className="text-xs text-muted-foreground">{TABS.find((t) => t.id === tab)?.hint}</p>
          {tab === "flagged" && (
            <div className="max-w-4xl space-y-4">
              <Summary key={id} id={id} review={review.data} refresh={refresh} />
              <Queue key={id} review={review.data} />
            </div>
          )}
          {tab === "names" && (
            <div className="max-w-3xl">
              <Names key={id} id={id} review={review.data} refresh={refresh} onCheck={(w) => go({ tab: "words", word: w })} />
            </div>
          )}
          {tab === "words" && (
            <div className="max-w-4xl">
              <WordChecks key={id} production={id} word={word} onWord={(w) => go({ tab: "words", word: w })} />
            </div>
          )}
        </div>
      )}
      {id && !review.data && !review.error && <Loading />}
    </>
  );
}
