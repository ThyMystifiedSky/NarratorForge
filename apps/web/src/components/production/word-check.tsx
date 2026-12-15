import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Check, Ear, ListMusic, Pause, Play, RotateCcw, Square, Trash2, Volume2, X } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from "react";

import { Button } from "@/components/ui/button";
import { Input, Select } from "@/components/ui/field";
import { Badge, Card, Empty, ErrorNote } from "@/components/ui/layout";
import { api, type CheckedPassage, type NarratorReading, type WordCheck, type WordOccurrence } from "@/lib/api";
import { cn } from "@/lib/utils";

/** Played either side of the word, so its first and last sounds are not cut off. */
const PADDING_SECS = 0.3;
const ROUNDS = [1, 3, 5, 10, 20];

const running = (check: WordCheck | undefined) => check?.job?.status === "queued" || check?.job?.status === "running";

interface Clip {
  key: string;
  url: string;
  occurrence: WordOccurrence;
  /** The generated passage it comes from; absent for the narrator's own recordings. */
  passage?: CheckedPassage;
}

function clipsOf(passages: CheckedPassage[]): Clip[] {
  return passages.flatMap((passage) =>
    passage.occurrences.map((occurrence, index) => ({
      key: `${passage.segment_id}-${passage.takes_asked}-${index}`,
      url: api.segmentAudioUrl({ production_id: passage.production_id, id: passage.segment_id, takes_asked: passage.takes_asked }),
      passage,
      occurrence,
    })),
  );
}

/** The word where it was found in the narrator's sample, otherwise the whole sample. */
function narratorClip(reading: NarratorReading): Clip {
  return {
    key: reading.sample_id,
    url: api.sampleAudioUrl(reading.sample_id),
    occurrence: reading.occurrence ?? { heard: "", start_secs: 0, end_secs: Number.MAX_SAFE_INTEGER },
  };
}

/** One audio element that plays short stretches of passages, one after another. */
function useClipPlayer() {
  const audio = useRef<HTMLAudioElement | null>(null);
  const queue = useRef<Clip[]>([]);
  const [current, setCurrent] = useState<Clip | null>(null);

  const stop = useCallback(() => {
    audio.current?.pause();
    queue.current = [];
    setCurrent(null);
  }, []);

  const start = useCallback((clip: Clip | undefined) => {
    const player = audio.current;
    if (!player || !clip) {
      setCurrent(null);
      return;
    }
    setCurrent(clip);
    const url = clip.url;
    const begin = Math.max(0, clip.occurrence.start_secs - PADDING_SECS);
    const seekAndPlay = () => {
      player.currentTime = begin;
      void player.play().catch(() => setCurrent(null));
    };
    if (player.getAttribute("src") !== url) {
      player.setAttribute("src", url);
      player.addEventListener("loadedmetadata", seekAndPlay, { once: true });
      player.load();
    } else {
      seekAndPlay();
    }
  }, []);

  const play = useCallback(
    (clips: Clip[]) => {
      queue.current = clips.slice(1);
      start(clips[0]);
    },
    [start],
  );

  useEffect(() => {
    const player = audio.current;
    if (!player) return;
    const onTime = () => {
      if (!current || player.currentTime < current.occurrence.end_secs + PADDING_SECS) return;
      player.pause();
      // A short gap, so one clip is heard apart from the next.
      const next = queue.current.shift();
      if (next) window.setTimeout(() => start(next), 250);
      else setCurrent(null);
    };
    const onEnded = () => {
      const next = queue.current.shift();
      if (next) start(next);
      else setCurrent(null);
    };
    player.addEventListener("timeupdate", onTime);
    player.addEventListener("ended", onEnded);
    return () => {
      player.removeEventListener("timeupdate", onTime);
      player.removeEventListener("ended", onEnded);
    };
  }, [current, start]);

  // eslint-disable-next-line jsx-a11y/media-has-caption -- each clip's words are listed beside it
  const element = <audio ref={audio} preload="none" className="hidden" />;
  return { element, current, play, stop, left: () => queue.current.length };
}

function PassageRow({
  passage,
  playing,
  onPlay,
  onVerdict,
  busy,
}: {
  passage: CheckedPassage;
  playing: boolean;
  onPlay: () => void;
  onVerdict: (verdict: "right" | "wrong" | null) => void;
  busy: boolean;
}) {
  const heard = passage.occurrences.map((o) => o.heard || "(nothing)").join(" · ");
  return (
    <li className={cn("flex flex-wrap items-center gap-2 py-1.5", playing && "bg-primary/10")}>
      <Button size="icon" variant="ghost" aria-label={`Play passage ${passage.position + 1}`} onClick={onPlay} disabled={!passage.occurrences.length}>
        {playing ? <Pause /> : <Play />}
      </Button>
      <span className="min-w-0 flex-1">
        <span className="block truncate text-sm" title={passage.text}>
          {passage.right === null ? <span className="text-muted-foreground">not heard yet</span> : heard}
        </span>
        <span className="block truncate text-xs text-muted-foreground">
          {passage.chapter_title} · passage {passage.position + 1}
          {passage.takes_asked > 0 && ` · take ${passage.takes_asked + 1}`}
          {passage.verdict && ` · marked ${passage.verdict} by you`}
        </span>
      </span>
      {passage.right !== null && (
        <span className="flex gap-1">
          <Button
            size="sm"
            variant={passage.right ? "default" : "outline"}
            disabled={busy}
            aria-pressed={passage.verdict === "right"}
            title="Sounds right"
            onClick={() => onVerdict(passage.verdict === "right" ? null : "right")}
          >
            <Check />
          </Button>
          <Button
            size="sm"
            variant="outline"
            className={cn(passage.right === false && "border-danger bg-danger/15 text-danger")}
            disabled={busy}
            aria-pressed={passage.verdict === "wrong"}
            title="Sounds wrong"
            onClick={() => onVerdict(passage.verdict === "wrong" ? null : "wrong")}
          >
            <X />
          </Button>
        </span>
      )}
    </li>
  );
}

function Detail({ production, word, onRemoved }: { production: string; word: string; onRemoved: () => void }) {
  const client = useQueryClient();
  const key = ["productions", production, "word-checks", word];
  const check = useQuery({
    queryKey: key,
    queryFn: () => api.wordCheck(production, word),
    refetchInterval: (query) => (running(query.state.data) ? 2000 : false),
  });
  const refresh = () => {
    void client.invalidateQueries({ queryKey: ["productions", production] });
    void client.invalidateQueries({ queryKey: ["jobs"] });
  };
  const wasRunning = useRef(false);
  useEffect(() => {
    const now = running(check.data);
    if (wasRunning.current && !now) refresh();
    wasRunning.current = now;
  });
  const [show, setShow] = useState<"all" | "wrong" | "right">("all");
  const [rounds, setRounds] = useState(5);
  const player = useClipPlayer();
  const setAccepted = useMutation({
    mutationFn: (accepted: string[]) => api.setWordAccepted(production, word, accepted),
    onSuccess: (data) => client.setQueryData(key, data),
  });
  const verdict = useMutation({
    mutationFn: (v: { passage: CheckedPassage; verdict: "right" | "wrong" | null }) =>
      api.setWordVerdict(production, word, v.passage.segment_id, v.passage.takes_asked, v.verdict),
    onSettled: () => void client.invalidateQueries({ queryKey: key }),
  });
  const start = useMutation({
    mutationFn: (retakeRounds: number) => api.startWordCheck(production, word, retakeRounds),
    onSettled: refresh,
  });
  const pause = useMutation({ mutationFn: () => api.pauseProduction(production), onSettled: refresh });
  const remove = useMutation({ mutationFn: () => api.deleteWordCheck(production, word), onSuccess: () => { refresh(); onRemoved(); } });

  const narrator = useQuery({
    queryKey: ["productions", production, "narrator-says", word],
    queryFn: () => api.narratorSays(production, word),
    staleTime: Infinity,
  });
  const data = check.data;
  const passages = useMemo(
    () => (data?.passages ?? []).filter((p) => show === "all" || (show === "wrong" ? p.right === false : p.right === true)),
    [data, show],
  );
  const clips = useMemo(() => clipsOf(passages), [passages]);

  // While clips play in a row, W marks the one playing as wrong and G as right.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      const passage = player.current?.passage;
      if (!passage || target?.tagName === "INPUT" || target?.tagName === "SELECT" || event.ctrlKey || event.metaKey || event.altKey) return;
      const key = event.key.toLowerCase();
      if (key !== "w" && key !== "g") return;
      event.preventDefault();
      verdict.mutate({ passage, verdict: key === "w" ? "wrong" : "right" });
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [player, verdict]);

  if (!data) return check.error ? <ErrorNote error={check.error} /> : <p className="text-sm text-muted-foreground">Loading…</p>;
  const busy = running(data);
  const toggle = (readingKey: string, on: boolean) =>
    setAccepted.mutate(on ? [...data.accepted, readingKey] : data.accepted.filter((k) => k !== readingKey));

  return (
    <div className="space-y-5">
      {player.element}
      <div className="flex flex-wrap items-center gap-2 text-sm">
        <span className="font-medium">{data.word}</span>
        {data.spoken && <span className="text-muted-foreground">said as “{data.spoken}”</span>}
        <Badge>{data.passages.length} passages</Badge>
        {data.wrong > 0 ? <Badge tone="danger">{data.wrong} sound wrong</Badge> : data.unheard === 0 && <Badge tone="success">all sound right</Badge>}
        {data.unheard > 0 && <Badge tone="warning">{data.unheard} not heard yet</Badge>}
        <Button size="icon" variant="ghost" className="ml-auto" aria-label={`Stop checking ${data.word}`} title="Stop checking this word" disabled={busy || remove.isPending} onClick={() => remove.mutate()}>
          <Trash2 />
        </Button>
      </div>
      {busy && (
        <div className="flex items-center gap-3 rounded-lg bg-primary/10 p-3 text-sm">
          <span className="flex-1">{data.job?.message ?? "Waiting for the GPU"}</span>
          {data.job?.status === "running" && (
            <Button size="sm" variant="outline" disabled={pause.isPending} onClick={() => pause.mutate()}>
              <Pause /> Pause
            </Button>
          )}
        </div>
      )}

      <section className="space-y-2">
        <h3 className="text-sm font-semibold">How the narrator says it</h3>
        {narrator.data && narrator.data.length > 0 ? (
          <>
            <p className="text-xs text-muted-foreground">
              From the narrator’s own audiobooks in your datasets. Use it to judge the takes below, and to choose a
              respelling.
            </p>
            <div className="flex flex-wrap gap-2">
              <Button size="sm" variant="outline" onClick={() => player.play(narrator.data.map(narratorClip))}>
                <Play /> Hear the narrator say it {narrator.data.length === 1 ? "" : `${narrator.data.length} times`}
              </Button>
              {narrator.data.map((reading, index) => (
                <Button
                  key={reading.sample_id}
                  size="sm"
                  variant="ghost"
                  title={`${reading.dataset}: “${reading.text}”`}
                  onClick={() => player.play([{ ...narratorClip(reading), occurrence: { heard: "", start_secs: 0, end_secs: Number.MAX_SAFE_INTEGER } }])}
                >
                  <Volume2 /> Sentence {index + 1}
                </Button>
              ))}
            </div>
          </>
        ) : (
          <p className="text-xs text-muted-foreground">
            {narrator.isLoading
              ? "Looking for it in the narrator’s recordings…"
              : "Not found in the narrator’s recordings. Datasets built from their earlier books let you hear how they say a name."}
          </p>
        )}
      </section>

      <section className="space-y-2">
        <h3 className="text-sm font-semibold">1. What the recognizer heard</h3>
        <p className="text-xs text-muted-foreground">
          It was not told the name, so a name said badly is usually written differently. Play a few of each and tick the ones
          that sound right. The book’s spelling and its respelling start out ticked.
        </p>
        {data.readings.length === 0 ? (
          <Empty>Nothing heard yet.</Empty>
        ) : (
          <ul className="divide-y divide-border">
            {data.readings.map((reading) => {
              const group = clipsOf(data.passages).filter((c) => (c.occurrence.heard ? normalize(c.occurrence.heard) === reading.key : reading.key === ""));
              return (
                <li key={reading.key} className="flex flex-wrap items-center gap-3 py-1.5 text-sm">
                  <label className="flex flex-1 items-center gap-2">
                    <input type="checkbox" checked={reading.accepted} disabled={setAccepted.isPending || !reading.key} onChange={(e) => toggle(reading.key, e.target.checked)} />
                    <span className={cn(!reading.accepted && "text-danger")}>{reading.heard || "(nothing heard)"}</span>
                  </label>
                  <span className="text-xs tabular-nums text-muted-foreground">{reading.count}×</span>
                  <Button size="sm" variant="ghost" onClick={() => player.play(group.slice(0, 5))} disabled={!group.length}>
                    <Play /> Hear {Math.min(5, group.length)}
                  </Button>
                </li>
              );
            })}
          </ul>
        )}
      </section>

      <section className="space-y-2">
        <div className="flex flex-wrap items-center gap-2">
          <h3 className="flex-1 text-sm font-semibold">2. Listen to each</h3>
          <Select className="h-8 w-40" aria-label="Show passages" value={show} onChange={(e) => setShow(e.target.value as typeof show)}>
            <option value="all">All passages</option>
            <option value="wrong">Sounding wrong</option>
            <option value="right">Sounding right</option>
          </Select>
          {player.current ? (
            <Button size="sm" variant="outline" onClick={player.stop}>
              <Square /> Stop
            </Button>
          ) : (
            <Button size="sm" variant="outline" disabled={!clips.length} onClick={() => player.play(clips)}>
              <ListMusic /> Play all {clips.length} in a row
            </Button>
          )}
        </div>
        <p className="text-xs text-muted-foreground">
          Each clip is the word with a moment either side. While they play in a row, press <kbd>W</kbd> when one sounds wrong
          or <kbd>G</kbd> when it sounds good; your mark beats what was heard. A new take clears the mark.
        </p>
        {player.current?.passage && (
          <p className="rounded-lg bg-muted p-2 text-sm" role="status">
            Playing {player.current.passage.chapter_title} · passage {player.current.passage.position + 1}: “{player.current.passage.text}”
          </p>
        )}
        {passages.length === 0 ? (
          <Empty>No passages here.</Empty>
        ) : (
          <ul className="max-h-[28rem] divide-y divide-border overflow-y-auto pr-1">
            {passages.map((passage) => (
              <PassageRow
                key={`${passage.segment_id}-${passage.takes_asked}`}
                passage={passage}
                playing={player.current?.passage?.segment_id === passage.segment_id}
                busy={verdict.isPending}
                onPlay={() =>
                  player.current?.passage?.segment_id === passage.segment_id ? player.stop() : player.play(clipsOf([passage]))
                }
                onVerdict={(v) => verdict.mutate({ passage, verdict: v })}
              />
            ))}
          </ul>
        )}
      </section>

      <section className="space-y-2">
        <h3 className="text-sm font-semibold">3. Fix what sounds wrong</h3>
        <p className="text-xs text-muted-foreground">
          Each round gives every passage that still sounds wrong a new take and listens to it again, until all sound right
          or the rounds run out. From the second round a passage that opens with the word gets a short pause before it. The
          audiobook is exported again afterwards. If most takes come out wrong, try a respelling under{" "}
          <em>Names and pronunciation</em> first.
        </p>
        <div className="flex flex-wrap items-center gap-2">
          <Button disabled={busy || start.isPending || data.wrong === 0} onClick={() => start.mutate(rounds)}>
            <RotateCcw /> New takes for {data.wrong} {data.wrong === 1 ? "passage" : "passages"}
          </Button>
          <label className="flex items-center gap-2 text-sm text-muted-foreground">
            up to
            <Select className="h-9 w-20" aria-label="Rounds of new takes" value={rounds} onChange={(e) => setRounds(Number(e.target.value))}>
              {ROUNDS.map((n) => (
                <option key={n} value={n}>
                  {n}
                </option>
              ))}
            </Select>
            rounds
          </label>
          {data.unheard > 0 && (
            <Button variant="outline" disabled={busy || start.isPending} onClick={() => start.mutate(0)}>
              <Ear /> Listen to {data.unheard} new {data.unheard === 1 ? "take" : "takes"}
            </Button>
          )}
        </div>
      </section>
      <ErrorNote error={check.error ?? setAccepted.error ?? verdict.error ?? start.error ?? pause.error ?? remove.error} />
    </div>
  );
}

/** Mirrors the server's reading key: lower case, letters and digits, no possessive. */
function normalize(heard: string): string {
  const lower = heard.trim().replace(/[^\p{L}\p{N}]+$/u, "").toLowerCase();
  const base = lower.endsWith("'s") || lower.endsWith("’s") ? lower.slice(0, -2) : lower;
  return base.replace(/[^\p{L}\p{N}]/gu, "");
}

export function WordChecks({ production, word, onWord }: { production: string; word: string | null; onWord: (word: string | null) => void }) {
  const client = useQueryClient();
  const list = useQuery({ queryKey: ["productions", production, "word-checks"], queryFn: () => api.wordChecks(production) });
  const [typed, setTyped] = useState("");
  const start = useMutation({
    mutationFn: (w: string) => api.startWordCheck(production, w, 0),
    onSuccess: (_, w) => {
      setTyped("");
      onWord(w);
      void client.invalidateQueries({ queryKey: ["productions", production] });
    },
  });
  const checks = list.data ?? [];
  const selected = word && checks.find((c) => c.word.toLowerCase() === word.toLowerCase())?.word;
  // A name chosen elsewhere (the names list) starts being listened for straight away.
  const asked = useRef<string | null>(null);
  useEffect(() => {
    if (!word || !list.data || selected || asked.current === word.toLowerCase()) return;
    asked.current = word.toLowerCase();
    start.mutate(word);
  }, [word, list.data, selected, start]);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const w = typed.trim();
    if (!w) return;
    const existing = checks.find((c) => c.word.toLowerCase() === w.toLowerCase());
    if (existing) {
      setTyped("");
      onWord(existing.word);
    } else start.mutate(w);
  };

  return (
    <Card title="Check how a word sounds">
      <div className="space-y-4 text-sm">
        <p className="text-xs text-muted-foreground">
          For a name the voice may be saying wrong. NarratorForge listens to every passage that says it, groups what it heard,
          and lets you hear just that word in each one. Mark what sounds wrong, then let it make new takes until it sounds right.
        </p>
        <form className="flex flex-wrap gap-2" onSubmit={submit}>
          <Input className="h-9 min-w-40 flex-1" aria-label="Word to check" placeholder="A name, as the book spells it" value={typed} onChange={(e) => setTyped(e.target.value)} />
          <Button type="submit" disabled={!typed.trim() || start.isPending}>
            <Ear /> Listen for it
          </Button>
        </form>
        <ErrorNote error={list.error ?? start.error} />
        {checks.length > 0 && (
          <div className="flex flex-wrap gap-2">
            {checks.map((c) => (
              <Button key={c.word} size="sm" variant={c.word === selected ? "default" : "outline"} onClick={() => onWord(c.word)}>
                {c.word}
                {c.wrong > 0 ? <Badge tone="danger">{c.wrong} wrong</Badge> : c.unheard > 0 ? <Badge tone="warning">{c.unheard} new</Badge> : <Badge tone="success">ok</Badge>}
              </Button>
            ))}
          </div>
        )}
        {selected ? (
          <Detail key={selected} production={production} word={selected} onRemoved={() => onWord(null)} />
        ) : (
          checks.length > 0 && <p className="text-xs text-muted-foreground">Choose a word above to see how it sounds.</p>
        )}
      </div>
    </Card>
  );
}
