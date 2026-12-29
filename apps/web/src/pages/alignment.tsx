import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Check, ChevronLeft, ChevronRight, Magnet, Pause, Play, Save, Undo2, X } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { Link, useSearchParams } from "react-router";
import WaveSurfer from "wavesurfer.js";
import RegionsPlugin, { type Region } from "wavesurfer.js/dist/plugins/regions.js";

import { Button } from "@/components/ui/button";
import { Input, Select } from "@/components/ui/field";
import { Badge, Card, Empty, ErrorNote, Loading, PageHeader } from "@/components/ui/layout";
import { api, type AlignedWord, type Alignment, type Sample, type SampleFilter, type TextSource } from "@/lib/api";
import { useTheme } from "@/lib/theme";
import { cn, sampleRejectionLabel } from "@/lib/utils";

/** Seconds of recording shown either side of a cut. */
const PAD = 2;
/** One press of a nudge key, in seconds. */
const NUDGE = 0.05;
/** Room left before the first word and after the last when snapping, in seconds. */
const SNAP_MARGIN = 0.04;
const PAGE = 100;
/** Words heard with less probability than this are marked. */
const UNSURE = 0.6;

function clock(secs: number): string {
  const minutes = Math.floor(secs / 60);
  const rest = secs - minutes * 60;
  return `${minutes}:${rest.toFixed(2).padStart(5, "0")}`;
}

function isTyping(target: EventTarget | null): boolean {
  const element = target as HTMLElement | null;
  return !!element && (element.tagName === "INPUT" || element.tagName === "TEXTAREA" || element.tagName === "SELECT");
}

/** The cut that just encloses the words inside it, with a little room. */
export function snapToWords(words: AlignedWord[], start: number, end: number): [number, number] | null {
  const inside = words.filter((w) => w.end_secs > start && w.start_secs < end);
  const first = inside[0];
  const last = inside[inside.length - 1];
  if (!first || !last) return null;
  return [Math.max(0, first.start_secs - SNAP_MARGIN), last.end_secs + SNAP_MARGIN];
}

function CharacterReference({ sampleId, disabled }: { sampleId: string; disabled: boolean }) {
  const client = useQueryClient();
  const [open, setOpen] = useState(false);
  const [seriesId, setSeriesId] = useState("");
  const [characterId, setCharacterId] = useState("");
  const [consent, setConsent] = useState(false);
  const series = useQuery({ queryKey: ["series"], queryFn: api.series, enabled: open });
  const cast = useQuery({
    queryKey: ["characters", seriesId],
    queryFn: () => api.characters(seriesId),
    enabled: open && !!seriesId,
  });
  const assign = useMutation({
    mutationFn: () => api.setCharacterReference(characterId, sampleId, consent),
    onSuccess: () => void client.invalidateQueries({ queryKey: ["characters", seriesId] }),
  });

  return (
    <details onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary className="cursor-pointer text-sm">Use as a character voice reference</summary>
      <div className="mt-2 grid gap-2 text-sm">
        <p className="text-xs text-muted-foreground">Review the clip and its text before saving. Choose a clip containing only the character’s speech.</p>
        <div className="flex flex-wrap gap-2">
          <Select aria-label="Reference series" value={seriesId} onChange={(event) => {
            setSeriesId(event.target.value);
            setCharacterId("");
            setConsent(false);
            assign.reset();
          }}>
            <option value="">Choose this recording’s series</option>
            {series.data?.map((item) => <option key={item.id} value={item.id}>{item.name}</option>)}
          </Select>
          <Select aria-label="Reference character" value={characterId} disabled={!seriesId} onChange={(event) => {
            setCharacterId(event.target.value);
            setConsent(false);
            assign.reset();
          }}>
            <option value="">Choose a character</option>
            {cast.data?.map((item) => <option key={item.id} value={item.id}>{item.name}</option>)}
          </Select>
        </div>
        <label className="flex items-start gap-2">
          <input type="checkbox" checked={consent} onChange={(event) => setConsent(event.target.checked)} />
          I have the rights and the narrator’s consent to use this performance as a reference.
        </label>
        <div>
          <Button size="sm" variant="outline" disabled={disabled || !characterId || !consent || assign.isPending}
            onClick={() => assign.mutate()}>
            Save character reference
          </Button>
        </div>
        {disabled && <p className="text-xs text-muted-foreground">Save your cut and text edits first.</p>}
        {assign.isSuccess && <p role="status" className="text-xs text-success">Reference saved for {assign.data.name}.</p>}
        <ErrorNote error={series.error ?? cast.error ?? assign.error} />
      </div>
    </details>
  );
}

function Editor({ alignment, source, onSaved }: { alignment: Alignment; source: TextSource; onSaved: () => void }) {
  const { sample, window_start: offset, words } = alignment;
  const container = useRef<HTMLDivElement>(null);
  const wave = useRef<WaveSurfer | null>(null);
  const region = useRef<Region | null>(null);
  const [cut, setCut] = useState<[number, number]>([sample.start_secs, sample.end_secs]);
  const [playing, setPlaying] = useState(false);
  const [duration, setDuration] = useState(alignment.window_end - offset);
  const [corrected, setCorrected] = useState(sample.corrected ?? "");
  const theme = useTheme((state) => state.theme);
  const save = useMutation({
    mutationFn: (change: Parameters<typeof api.reviewSample>[1]) => api.reviewSample(sample.id, change),
    onSuccess: onSaved,
  });
  const moved = Math.abs(cut[0] - sample.start_secs) > 0.0005 || Math.abs(cut[1] - sample.end_secs) > 0.0005;
  const cutTranscript = words
    .filter((word) => word.start_secs >= cut[0] - 0.01 && word.end_secs <= cut[1] + 0.01)
    .map((word) => word.text.trim())
    .join(" ");

  // Times in the waveform count from the start of the padded audio.
  const place = (start: number, end: number) => {
    setCut([start, end]);
    region.current?.setOptions({ start: start - offset, end: end - offset });
  };

  useEffect(() => {
    if (!container.current) return;
    const style = getComputedStyle(document.documentElement);
    const regions = RegionsPlugin.create();
    const player = WaveSurfer.create({
      container: container.current,
      url: api.sampleAudioUrl(sample.id, PAD),
      height: 96,
      barWidth: 2,
      barGap: 1,
      waveColor: style.getPropertyValue("--wave").trim(),
      progressColor: style.getPropertyValue("--primary").trim(),
      plugins: [regions],
    });
    player.on("ready", (length) => {
      setDuration(length);
      region.current = regions.addRegion({
        start: sample.start_secs - offset,
        end: sample.end_secs - offset,
        color: "color-mix(in oklab, var(--primary) 22%, transparent)",
        drag: true,
        resize: true,
        minLength: 0.3,
      });
    });
    regions.on("region-updated", (changed) => setCut([changed.start + offset, changed.end + offset]));
    player.on("play", () => setPlaying(true));
    player.on("pause", () => setPlaying(false));
    wave.current = player;
    return () => {
      wave.current = null;
      region.current = null;
      player.destroy();
    };
  }, [sample.id, sample.start_secs, sample.end_secs, offset, theme]);

  const playCut = () => {
    const player = wave.current;
    if (!player) return;
    if (player.isPlaying()) player.pause();
    else void player.play(cut[0] - offset, cut[1] - offset);
  };
  const playAll = () => {
    const player = wave.current;
    if (player) void (player.isPlaying() ? Promise.resolve(player.pause()) : player.play(0));
  };
  const snap = () => {
    const snapped = snapToWords(words, cut[0], cut[1]);
    if (snapped) place(snapped[0], snapped[1]);
  };
  const store = () => save.mutate({ start_secs: cut[0], end_secs: cut[1] });

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (isTyping(event.target) || event.ctrlKey || event.metaKey || event.altKey) return;
      const [start, end] = cut;
      switch (event.key) {
        case " ":
          playCut();
          break;
        case "c":
          playAll();
          break;
        case "s":
          snap();
          break;
        case "[":
          place(Math.max(0, start - NUDGE), end);
          break;
        case "]":
          place(Math.min(start + NUDGE, end - 0.3), end);
          break;
        case ";":
          place(start, Math.max(end - NUDGE, start + 0.3));
          break;
        case "'":
          place(start, end + NUDGE);
          break;
        case "Enter":
          if (moved) store();
          break;
        case "x":
          save.mutate({ included: !sample.included });
          break;
        default:
          return;
      }
      event.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
        <span>Sample {sample.position + 1}</span>
        <span>· chapter {sample.chapter + 1}</span>
        <span>· {sample.split === "validation" ? "validation" : "training"}</span>
        <Badge tone={sample.confidence >= 0.92 ? "success" : sample.confidence >= 0.8 ? "warning" : "danger"}>
          {Math.round(sample.confidence * 100)}% {source === "ebook" ? "text match" : "transcript certainty"}
        </Badge>
        <Badge tone={sample.included ? "success" : "neutral"}>{sample.included ? "included" : "excluded"}</Badge>
        {sample.rejection && <span className="text-warning">{sampleRejectionLabel(sample.rejection, source)}</span>}
      </div>

      <div>
        <div ref={container} className="min-w-0" role="group" aria-label="Waveform of the sample with two seconds either side" />
        <div className="relative mt-1 h-10 overflow-hidden rounded bg-muted/40 text-[11px]" role="group" aria-label="Words the transcript heard">
          {words.map((word, index) => {
            const left = ((word.start_secs - offset) / duration) * 100;
            const width = Math.max(((word.end_secs - word.start_secs) / duration) * 100, 0.5);
            const inCut = word.end_secs > cut[0] + 0.01 && word.start_secs < cut[1] - 0.01;
            const unsure = word.confidence !== null && word.confidence < UNSURE;
            return (
              <button
                type="button"
                key={`${index}-${word.start_secs}`}
                className={cn(
                  "absolute truncate rounded px-0.5 text-left",
                  index % 2 ? "top-5" : "top-1",
                  inCut ? "bg-primary/15 text-foreground" : "text-muted-foreground",
                  unsure && "text-warning underline decoration-dotted",
                )}
                style={{ left: `${left}%`, width: `${width}%`, minWidth: "1.5rem" }}
                title={`${word.text.trim()} · ${clock(word.start_secs)}–${clock(word.end_secs)}${word.confidence !== null ? ` · heard with ${Math.round(word.confidence * 100)}%` : ""}`}
                onClick={() => void wave.current?.play(word.start_secs - offset, word.end_secs - offset)}
              >
                {word.text.trim()}
              </button>
            );
          })}
        </div>
      </div>

      <div className="flex flex-wrap items-center gap-2 text-sm">
        <Button size="sm" onClick={playCut} title="Play the cut (Space)">
          {playing ? <Pause /> : <Play />} Cut <kbd className="ml-1 text-[10px] opacity-70">Space</kbd>
        </Button>
        <Button size="sm" variant="outline" onClick={playAll} title="Play with the recording around it (C)">
          <Play /> With context <kbd className="ml-1 text-[10px] opacity-70">C</kbd>
        </Button>
        <Button size="sm" variant="outline" onClick={snap} title="Fit the cut to the words inside it (S)">
          <Magnet /> Snap to words <kbd className="ml-1 text-[10px] opacity-70">S</kbd>
        </Button>
        <span className="tabular-nums text-xs text-muted-foreground">
          {clock(cut[0])} → {clock(cut[1])} · {(cut[1] - cut[0]).toFixed(2)} s
        </span>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <Button size="sm" disabled={!moved || save.isPending} onClick={store} title="Save the new cut (Enter)">
          <Save /> Save cut <kbd className="ml-1 text-[10px] opacity-70">Enter</kbd>
        </Button>
        <Button size="sm" variant="ghost" disabled={!moved} onClick={() => place(sample.start_secs, sample.end_secs)}>
          <Undo2 /> Undo changes
        </Button>
        <Button
          size="sm"
          variant="outline"
          disabled={save.isPending}
          onClick={() => save.mutate({ included: !sample.included })}
          title="Include or exclude this sample (X)"
        >
          {sample.included ? <X /> : <Check />} {sample.included ? "Exclude" : "Include"}{" "}
          <kbd className="ml-1 text-[10px] opacity-70">X</kbd>
        </Button>
      </div>
      {moved && alignment.dataset_exported && (
        <p className="text-xs text-warning">
          Saving a new cut means exporting this dataset again before training uses it.
        </p>
      )}

      <dl className="grid gap-2 text-sm">
        <div>
          <dt className="text-xs font-medium text-muted-foreground">Ebook text</dt>
          <dd>{sample.text}</dd>
        </div>
        <div>
          <dt className="text-xs font-medium text-muted-foreground">Transcript inside the clip</dt>
          <dd className="text-muted-foreground">{cutTranscript || "—"}</dd>
        </div>
        {sample.differences.length > 0 && (
          <div>
            <dt className="text-xs font-medium text-muted-foreground">Differences recorded during alignment</dt>
            <dd className="text-xs">
              {sample.differences.map((d, i) => (
                <span key={i} className="mr-2">
                  <span className="line-through">{d.written || "—"}</span> → {d.heard || "—"}
                </span>
              ))}
            </dd>
          </div>
        )}
      </dl>
      <form
        className="flex flex-wrap items-center gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          save.mutate({ corrected });
        }}
      >
        <Input
          className="min-w-48 flex-1"
          aria-label="Text to train on"
          placeholder="Text to train on, when the ebook differs from what was said"
          value={corrected}
          onChange={(e) => setCorrected(e.target.value)}
        />
        <Button size="sm" type="submit" variant="outline" disabled={save.isPending || corrected === (sample.corrected ?? "")}>
          Save text
        </Button>
      </form>
      <CharacterReference sampleId={sample.id} disabled={moved || corrected !== (sample.corrected ?? "")} />
      <ErrorNote error={save.error} />
      <p className="border-t border-border pt-3 text-xs text-muted-foreground">
        Drag the shaded cut or its edges. Keys: <kbd>Space</kbd> play cut · <kbd>C</kbd> with context ·{" "}
        <kbd>S</kbd> snap · <kbd>[</kbd> <kbd>]</kbd> move the start · <kbd>;</kbd> <kbd>&apos;</kbd> move the end ·{" "}
        <kbd>Enter</kbd> save · <kbd>X</kbd> include or exclude · <kbd>J</kbd> <kbd>K</kbd> next and previous sample.
        Click a word to hear it. Dotted words were heard with low confidence.
      </p>
    </div>
  );
}

function SampleRow({ sample, selected, onSelect }: { sample: Sample; selected: boolean; onSelect: () => void }) {
  return (
    <li>
      <button
        type="button"
        onClick={onSelect}
        aria-current={selected ? "true" : undefined}
        className={cn(
          "flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-sm",
          selected ? "bg-primary/15" : "hover:bg-muted",
          !sample.included && "text-muted-foreground",
        )}
      >
        <span className="w-10 text-xs tabular-nums text-muted-foreground">{sample.position + 1}</span>
        <span
          className={cn(
            "w-10 text-xs tabular-nums",
            sample.confidence >= 0.92 ? "text-success" : sample.confidence >= 0.8 ? "text-warning" : "text-danger",
          )}
        >
          {sample.confidence.toFixed(2)}
        </span>
        <span className="flex-1 truncate">{sample.corrected ?? sample.text}</span>
        {!sample.included && <span className="text-[10px] uppercase">excluded</span>}
      </button>
    </li>
  );
}

export default function AlignmentPage() {
  const client = useQueryClient();
  const [params, setParams] = useSearchParams();
  const datasets = useQuery({ queryKey: ["datasets"], queryFn: api.datasets });
  const list = datasets.data ?? [];
  const dataset = list.find((d) => d.id === params.get("dataset")) ?? list[0];
  const [filter, setFilter] = useState<SampleFilter>("all");
  const [weakest, setWeakest] = useState(true);
  const [offset, setOffset] = useState(0);
  const [selected, setSelected] = useState<string | null>(params.get("sample"));

  const samples = useQuery({
    queryKey: ["datasets", dataset?.id, "samples", filter, weakest, offset],
    queryFn: () => api.samples(dataset?.id ?? "", filter, offset, PAGE, weakest),
    enabled: !!dataset,
  });
  const rows = useMemo(() => samples.data ?? [], [samples.data]);
  const index = rows.findIndex((s) => s.id === selected);
  // A sample opened by link may sit on another page of the list.
  const currentId = selected ?? rows[0]?.id;
  const alignment = useQuery({
    queryKey: ["samples", currentId, "alignment"],
    queryFn: () => api.sampleAlignment(currentId ?? "", PAD),
    enabled: !!currentId,
  });

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (isTyping(event.target) || event.ctrlKey || event.metaKey || event.altKey) return;
      const at = Math.max(index, 0);
      if (event.key === "j") setSelected(rows[Math.min(at + 1, rows.length - 1)]?.id ?? null);
      else if (event.key === "k") setSelected(rows[Math.max(at - 1, 0)]?.id ?? null);
      else return;
      event.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [index, rows]);

  const refresh = () => {
    void client.invalidateQueries({ queryKey: ["datasets"] });
    void client.invalidateQueries({ queryKey: ["samples", currentId] });
  };

  return (
    <>
      <PageHeader
        title="Alignment editor"
        description="Review audio clips for training. Excluded clips are held out of the training export. Play with context to check a clip’s edges."
        actions={
          list.length > 0 && (
            <Select
              className="w-72"
              aria-label="Dataset"
              value={dataset?.id ?? ""}
              onChange={(e) => {
                setParams({ dataset: e.target.value });
                setOffset(0);
                setSelected(null);
              }}
            >
              {list.map((d) => (
                <option key={d.id} value={d.id}>
                  {d.name} ({d.samples} samples)
                </option>
              ))}
            </Select>
          )
        }
      />
      <ErrorNote error={datasets.error ?? samples.error} />
      {!datasets.data && !datasets.error && <Loading />}
      {datasets.data?.length === 0 && (
        <Card>
          <Empty>
            No datasets yet. Build one on the <Link className="text-primary underline" to="/datasets">datasets page</Link>.
          </Empty>
        </Card>
      )}
      {dataset && (
        <div className="grid gap-4 xl:grid-cols-5">
          <Card
            className="xl:col-span-2"
            title="Samples"
            actions={
              <div className="flex items-center gap-1">
                <Button
                  size="icon"
                  variant="ghost"
                  aria-label="Previous page"
                  disabled={offset === 0}
                  onClick={() => setOffset(Math.max(0, offset - PAGE))}
                >
                  <ChevronLeft />
                </Button>
                <Button
                  size="icon"
                  variant="ghost"
                  aria-label="Next page"
                  disabled={rows.length < PAGE}
                  onClick={() => setOffset(offset + PAGE)}
                >
                  <ChevronRight />
                </Button>
              </div>
            }
          >
            <div className="mb-3 flex flex-wrap gap-2">
              <Select
                className="w-40"
                aria-label="Show samples"
                value={filter}
                onChange={(e) => {
                  setFilter(e.target.value as SampleFilter);
                  setOffset(0);
                }}
              >
                <option value="all">All samples</option>
                <option value="included">Included</option>
                <option value="excluded">Excluded</option>
                <option value="train">Training</option>
                <option value="validation">Validation</option>
              </Select>
              <Select
                className="w-48"
                aria-label="Order"
                value={weakest ? "confidence" : "position"}
                onChange={(e) => {
                  setWeakest(e.target.value === "confidence");
                  setOffset(0);
                }}
              >
                <option value="confidence">Least confident first</option>
                <option value="position">In reading order</option>
              </Select>
            </div>
            {!samples.data && !samples.error && <Loading />}
            {samples.data?.length === 0 && <Empty>No samples here.</Empty>}
            <ul className="max-h-[70vh] space-y-0.5 overflow-y-auto">
              {rows.map((sample) => (
                <SampleRow
                  key={sample.id}
                  sample={sample}
                  selected={sample.id === currentId}
                  onSelect={() => setSelected(sample.id)}
                />
              ))}
            </ul>
          </Card>
          <Card className="xl:col-span-3" title={currentId ? "Cut" : undefined}>
            <ErrorNote error={alignment.error} />
            {currentId && !alignment.data && !alignment.error && <Loading />}
            {alignment.data && (
              <Editor
                key={`${alignment.data.sample.id}-${alignment.data.sample.start_secs}-${alignment.data.sample.end_secs}`}
                alignment={alignment.data}
                  source={dataset.text_source}
                onSaved={refresh}
              />
            )}
            {!currentId && samples.data && <Empty>Choose a sample.</Empty>}
          </Card>
        </div>
      )}
    </>
  );
}
