import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import { Link } from "react-router";
import { Button } from "@/components/ui/button";
import { Field, Input, Select } from "@/components/ui/field";
import { Card, ErrorNote, Loading } from "@/components/ui/layout";
import { api, type ListeningCheck, type TrainingSummary } from "@/lib/api";

import { analyzeRecording } from "@/lib/listening-audio";

function Player({ label, url, volume = 1 }: { label: string; url: string; volume?: number }) {
  const audio = useRef<HTMLAudioElement>(null);
  useEffect(() => {
    if (audio.current) audio.current.volume = volume;
  }, [volume]);
  return (
    <div>
      <p className="text-sm font-medium">{label}</p>
      {/* eslint-disable-next-line jsx-a11y/media-has-caption -- the passage transcript accompanies all three recordings */}
      <audio ref={audio} controls preload="none" aria-label={label} src={url} className="w-full" />
    </div>
  );
}

function Review({ check, refresh }: { check: ListeningCheck; refresh: () => void }) {
  const vote = useMutation({
    mutationFn: (choice: string) => api.voteListeningCheck(check.id, choice),
    onSuccess: refresh,
  });
  const measurements = useMutation({
    mutationFn: async () => {
      const urls = check.takes.map((t) => {
        if (!t.generation) throw new Error("Wait for both takes.");
        return api.audioUrl(t.generation);
      });
      return Promise.all([api.sampleAudioUrl(check.sample), ...urls].map(analyzeRecording));
    },
  });
  const stats = measurements.data ?? [];
  const targetRms = Math.min(...stats.filter((s) => s.rms > 0).map((s) => s.rms));
  const volume = (i: number) => (stats[i]?.rms ? Math.min(1, targetRms / stats[i].rms) : 1);
  return (
    <article className="space-y-3 border-t border-border pt-4">
      <p>{check.text}</p>
      <Player volume={volume(0)} label="Original recording" url={api.sampleAudioUrl(check.sample)} />
      {check.takes.map((take, i) => {
        const label = i === 0 ? "A" : "B";
        return (
          <div key={label}>
            {take.generation ? (
              <Player volume={volume(i + 1)} label={label} url={api.audioUrl(take.generation)} />
            ) : (
              <p>
                {label} ({take.status}) {take.error}{" "}
                {["failed", "interrupted", "cancelled"].includes(take.status) && (
                  <Link className="underline" to="/jobs">
                    View jobs
                  </Link>
                )}
              </p>
            )}
            {take.answer && (
              <p className="text-xs text-muted-foreground">
                {take.answer.voice}, step {take.answer.step}
                {take.answer.reference !== "none" && ` / ${take.answer.reference} reference`}
                {take.answer.style && ` / ${take.answer.style}`}
                {take.seconds != null &&
                  check.seconds > 0 &&
                  ` / ${Math.round((100 * take.seconds) / check.seconds)}% of original duration`}
              </p>
            )}
          </div>
        );
      })}
      {check.takes.every((t) => t.generation) && !measurements.data && (
        <Button variant="outline" disabled={measurements.isPending} onClick={() => measurements.mutate()}>
          {measurements.isPending ? "Measuring recordings..." : "Match levels and measure audio"}
        </Button>
      )}
      <ErrorNote error={measurements.error} />
      {measurements.data && (
        <div>
          <p className="mb-2">Playback levels matched by active speech volume.</p>
          <details>
            <summary className="cursor-pointer">Compare pitch, pauses and duration</summary>
            <table className="mt-2 text-left text-xs">
              <thead>
                <tr>
                  {["Recording", "Median pitch", "Internal pauses", "Duration"].map((h) => (
                    <th className="pr-4" key={h}>
                      {h}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {stats.map((s, i) => (
                  <tr key={i}>
                    <td>{["Original", "A", "B"][i]}</td>
                    <td>{s.pitch ? `${Math.round(s.pitch)} Hz` : "Unvoiced"}</td>
                    <td>{s.pauseSeconds.toFixed(2)} s</td>
                    <td>{(i ? check.takes[i - 1]?.seconds : check.seconds)?.toFixed(2)} s</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </details>
        </div>
      )}
      {check.takes.every((t) => t.generation) && (
        <details>
          <summary className="cursor-pointer">Compare transcribed words</summary>
          <p className="my-2 text-xs">Differences from the passage text can include recognition errors.</p>
          {[
            check.original_words,
            ...check.takes.map((t) => t.verification?.takes[t.verification.kept]?.comparison),
          ].map((c, i) => (
            <p key={i}>
              {["Original alignment", "A", "B"][i]} &mdash;{" "}
              {c ? `${c.substituted} substituted, ${c.missing} missing, ${c.added} added` : "Words unchecked"}
            </p>
          ))}
        </details>
      )}
      {check.choice ? (
        <p>Saved preference: {check.choice === "tie" ? "No preference" : check.choice}</p>
      ) : (
        check.takes.every((t) => t.generation) && (
          <div>
            <p className="mb-2">Which sounds closer to the original?</p>
            <div className="flex gap-2">
              {["A", "B", "tie"].map((value) => (
                <Button
                  key={value}
                  size="sm"
                  variant="outline"
                  disabled={vote.isPending}
                  onClick={() => vote.mutate(value)}
                >
                  {value === "tie" ? "No preference" : `Prefer ${value}`}
                </Button>
              ))}
            </div>
          </div>
        )
      )}
      <ErrorNote error={vote.error} />
    </article>
  );
}

export function ListeningStudio({ current, runs }: { current: TrainingSummary; runs: TrainingSummary[] }) {
  const client = useQueryClient();
  const key = ["listening-checks", current.run.id];
  const checks = useQuery({
    queryKey: key,
    queryFn: () => api.listeningChecks(current.run.id),
    refetchInterval: (q) =>
      q.state.data?.some((c) => c.takes.some((t) => ["running", "queued"].includes(t.status))) ? 2000 : false,
  });
  const [offset, setOffset] = useState(0);
  const [sampleId, setSampleId] = useState("");
  const samples = useQuery({
    queryKey: ["datasets", current.run.dataset_id, "validation", offset],
    queryFn: () => api.samples(current.run.dataset_id, "validation", offset, 21),
  });
  const passages = samples.data?.slice(0, 20) ?? [];
  const sample = passages.find((s) => s.id === sampleId) ?? passages[0];
  const options = [current, ...runs.filter((r) => r.run.id !== current.run.id)].flatMap(
    ({ run, checkpoints }) =>
      checkpoints
        .filter((c) => c.step > 0)
        .map((c) => ({
          value: `${run.id}:${c.step}`,
          label: `${run.name}, step ${c.step}`,
          run: run.id,
          step: c.step,
        })),
  );
  const [selected, setSelected] = useState(["", ""]);
  const [styles, setStyles] = useState(["", ""]);
  const [modes, setModes] = useState(["none", "none"]);
  const needsReference = modes.some((m) => m !== "none");
  const [referenceOffset, setReferenceOffset] = useState(0);
  const [referenceId, setReferenceId] = useState("");
  const [consent, setConsent] = useState(false);
  const references = useQuery({
    queryKey: ["datasets", current.run.dataset_id, "train", referenceOffset],
    queryFn: () => api.samples(current.run.dataset_id, "train", referenceOffset, 21),
    enabled: needsReference,
  });
  const clips = references.data?.slice(0, 20) ?? [];
  const reference = clips.find((s) => s.id === referenceId) ?? clips[0];
  const defaults = [
    options[0],
    options.find((o) => o.run !== current.run.id && o.step === options[0]?.step) ?? options[1],
  ];
  const candidates = selected
    .map((value, i) => options.find((o) => o.value === value) ?? defaults[i] ?? options[0])
    .filter((c) => c !== undefined);
  const refresh = () => client.invalidateQueries({ queryKey: key });
  const start = useMutation({
    mutationFn: () => {
      if (!sample) throw new Error("Choose a held-out passage.");
      return api.startListeningCheck(
        current.run.id,
        sample.id,
        candidates.map((c, i) => ({
          run: c.run,
          step: c.step,
          style: styles[i]?.trim() ?? "",
          reference: modes[i] ?? "none",
        })),
        needsReference ? reference?.id : undefined,
        needsReference && consent,
      );
    },
    onSuccess: refresh,
  });
  return (
    <Card title="Blind listening check">
      <div className="space-y-4 text-sm">
        <p>
          Compare two checkpoints or delivery descriptions against a held-out passage. Both takes use the
          official engine and seed 1.
        </p>
        <ErrorNote error={samples.error ?? checks.error ?? start.error} />
        {samples.isPending && <Loading />}
        {samples.data && !sample && <p>This dataset has no included validation passages on this page.</p>}
        {sample && (
          <Field label="Held-out passage">
            {(a) => (
              <Select {...a} value={sample.id} onChange={(e) => setSampleId(e.target.value)}>
                {passages.map((s) => (
                  <option key={s.id} value={s.id}>
                    {s.corrected ?? s.text}
                  </option>
                ))}
              </Select>
            )}
          </Field>
        )}
        {(offset > 0 || (samples.data?.length ?? 0) > 20) && (
          <div className="flex gap-2">
            <Button size="sm" variant="outline" disabled={!offset} onClick={() => setOffset(offset - 20)}>
              Previous passages
            </Button>
            <Button
              size="sm"
              variant="outline"
              disabled={(samples.data?.length ?? 0) <= 20}
              onClick={() => setOffset(offset + 20)}
            >
              Next passages
            </Button>
          </div>
        )}
        {options.length === 0 ? (
          <p>Save a training checkpoint to generate takes.</p>
        ) : (
          sample && (
            <>
              <div className="grid gap-3 sm:grid-cols-2">
                {candidates.map((candidate, i) => (
                  <div key={i} className="min-w-0 space-y-2">
                    <Field label={`Checkpoint ${i + 1}`}>
                      {(a) => (
                        <Select
                          {...a}
                          value={candidate.value}
                          onChange={(e) =>
                            setSelected(selected.map((v, j) => (j === i ? e.target.value : v)))
                          }
                        >
                          {options.map((o) => (
                            <option key={o.value} value={o.value}>
                              {o.label}
                            </option>
                          ))}
                        </Select>
                      )}
                    </Field>
                    <Field label={`Delivery ${i + 1} (optional)`}>
                      {(a) => (
                        <Input
                          {...a}
                          value={styles[i]}
                          onChange={(e) => setStyles(styles.map((v, j) => (j === i ? e.target.value : v)))}
                        />
                      )}
                    </Field>
                    <Field label={`Reference mode ${i + 1}`}>
                      {(a) => (
                        <Select
                          {...a}
                          value={modes[i]}
                          onChange={(e) => setModes(modes.map((m, j) => (j === i ? e.target.value : m)))}
                        >
                          <option value="none">No reference</option>
                          <option value="audio">Audio only</option>
                          <option value="continuation">Audio and transcript</option>
                        </Select>
                      )}
                    </Field>
                  </div>
                ))}
              </div>
              {needsReference && (
                <div className="space-y-2">
                  <Field label="Training reference clip">
                    {(a) => (
                      <Select
                        {...a}
                        value={reference?.id ?? ""}
                        onChange={(e) => setReferenceId(e.target.value)}
                      >
                        {clips.map((c) => (
                          <option key={c.id} value={c.id}>
                            {c.corrected ?? c.text}
                          </option>
                        ))}
                      </Select>
                    )}
                  </Field>
                  <div className="flex gap-2">
                    <Button
                      size="sm"
                      variant="outline"
                      disabled={!referenceOffset}
                      onClick={() => setReferenceOffset(referenceOffset - 20)}
                    >
                      Earlier clips
                    </Button>
                    <Button
                      size="sm"
                      variant="outline"
                      disabled={(references.data?.length ?? 0) <= 20}
                      onClick={() => setReferenceOffset(referenceOffset + 20)}
                    >
                      More clips
                    </Button>
                  </div>
                  {reference && <Player label="Reference preview" url={api.sampleAudioUrl(reference.id)} />}
                  <label>
                    <input type="checkbox" checked={consent} onChange={(e) => setConsent(e.target.checked)} />{" "}
                    I have the recording rights and the speaker's consent to adapt this voice.
                  </label>
                  <ErrorNote error={references.error} />
                </div>
              )}
              <Button
                disabled={
                  start.isPending ||
                  (needsReference && (!reference || !consent)) ||
                  (candidates[0]?.value === candidates[1]?.value &&
                    styles[0]?.trim() === styles[1]?.trim() &&
                    modes[0] === modes[1])
                }
                onClick={() => start.mutate()}
              >
                Generate blind comparison
              </Button>
            </>
          )
        )}
        {checks.data?.map((check) => (
          <Review key={check.id} check={check} refresh={refresh} />
        ))}
      </div>
    </Card>
  );
}
