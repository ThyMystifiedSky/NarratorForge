import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Play, Square, Trash2 } from "lucide-react";
import { useState } from "react";
import { Link } from "react-router";

import { ListeningStudio } from "@/components/training/listening-studio";
import { LossChart } from "@/components/training/loss-chart";
import { Button } from "@/components/ui/button";
import { Field, Input, Select } from "@/components/ui/field";
import { Badge, Card, Empty, ErrorNote, Loading, Meter, PageHeader, type Tone } from "@/components/ui/layout";
import { api, type Dataset, type JobStatus, type TrainingConfig, type TrainingSummary } from "@/lib/api";
import { formatDuration, formatTime, sameName } from "@/lib/utils";

/** Measured on an RTX 5090: about 0.92 s per step of 16 clips at a batch of 4. */
const SECONDS_PER_CLIP = 0.06;

export function estimateSeconds(config: TrainingConfig): number {
  return config.steps * config.batch_size * config.grad_accum_steps * SECONDS_PER_CLIP;
}

const tone: Record<JobStatus, Tone> = {
  queued: "neutral",
  running: "primary",
  succeeded: "success",
  failed: "danger",
  cancelled: "neutral",
  interrupted: "warning",
};

const advanced: [keyof TrainingConfig, string][] = [
  ["lora_rank", "LoRA rank"],
  ["lora_alpha", "LoRA alpha"],
  ["learning_rate", "Learning rate"],
  ["batch_size", "Batch size"],
  ["grad_accum_steps", "Accumulation steps"],
  ["save_interval", "Steps between checkpoints"],
  ["valid_interval", "Steps between measurements"],
];

function NewRun({ datasets, defaults }: { datasets: Dataset[]; defaults: TrainingConfig }) {
  const client = useQueryClient();
  const usable = datasets.filter((d) => d.exported_at && d.narrator);
  const [datasetId, setDatasetId] = useState("");
  const [name, setName] = useState("");
  const [values, setValues] = useState<Record<string, string>>(() =>
    Object.fromEntries(Object.entries(defaults).map(([k, v]) => [k, String(v)])),
  );
  const dataset = usable.find((d) => d.id === datasetId) ?? usable[0];
  const narrators = useQuery({ queryKey: ["narrators"], queryFn: api.narrators });
  const owner = narrators.data?.find((n) => !!dataset?.narrator && sameName(n.name, dataset.narrator));
  // Training adapts a model to a voice, which the server refuses without the narrator's consent.
  const unconsented = !!narrators.data && !!dataset && !owner?.consent;
  const config = Object.fromEntries(
    Object.entries(values).map(([k, v]) => [k, Number(v)]),
  ) as unknown as TrainingConfig;
  const start = useMutation({
    mutationFn: () => api.startTraining({ dataset_id: dataset?.id ?? "", name, config }),
    onSuccess: () => {
      setName("");
      void client.invalidateQueries({ queryKey: ["training"] });
      void client.invalidateQueries({ queryKey: ["jobs"] });
    },
  });

  if (usable.length === 0) {
    return (
      <p className="text-sm text-muted-foreground">
        Training needs an exported dataset. Make one in <Link to="/datasets" className="underline">Datasets</Link>.
      </p>
    );
  }
  const set = (key: string, value: string) => setValues((now) => ({ ...now, [key]: value }));
  const estimate = formatDuration(estimateSeconds(config));

  return (
    <form
      className="space-y-3"
      onSubmit={(event) => {
        event.preventDefault();
        const question =
          `Start training "${name}" for ${config.steps} steps? It takes the whole GPU for roughly ` +
          `${estimate} on an RTX 5090. Speech and transcription wait until it ends.`;
        if (window.confirm(question)) start.mutate();
      }}
    >
      <Field label="Dataset">
        {(a11y) => (
          <Select {...a11y} value={dataset?.id ?? ""} onChange={(e) => setDatasetId(e.target.value)}>
            {usable.map((d) => (
              <option key={d.id} value={d.id}>
                {d.narrator} · {d.name} ({formatDuration(d.included_secs)})
              </option>
            ))}
          </Select>
        )}
      </Field>
      {dataset?.text_source === "transcript" && (
        <p className="text-xs text-warning">
          This dataset&apos;s text came from the transcript, so invented names may be misspelled.
        </p>
      )}
      {unconsented && dataset?.narrator && (
        <p className="text-sm text-warning">
          {dataset.narrator} has no consent to voice adaptation on record.{" "}
          <Link className="underline" to={`/narrators?name=${encodeURIComponent(dataset.narrator)}`}>
            Record it on the Narrators page
          </Link>{" "}
          before training this voice.
        </p>
      )}
      <Field label="Name">
        {(a11y) => <Input {...a11y} value={name} onChange={(e) => setName(e.target.value)} maxLength={200} />}
      </Field>
      <Field label="Steps" hint={`About ${estimate}. Try 50 first, then 1000.`}>
        {(a11y) => (
          <Input {...a11y} type="number" min={10} value={values.steps} onChange={(e) => set("steps", e.target.value)} />
        )}
      </Field>
      <details>
        <summary className="cursor-pointer text-sm">Advanced settings</summary>
        <div className="mt-2 grid gap-3 sm:grid-cols-2">
          {advanced.map(([key, label]) => (
            <Field key={key} label={label}>
              {(a11y) => (
                <Input {...a11y} type="number" step="any" value={values[key]} onChange={(e) => set(key, e.target.value)} />
              )}
            </Field>
          ))}
        </div>
        <p className="mt-2 text-xs text-muted-foreground">
          The model is never quantized. A larger batch trains faster but needs more GPU memory: about 21 GB at 4, 17 GB at 2. At 8 it did not fit in 32 GB.
        </p>
      </details>
      <ErrorNote error={start.error} />
      <Button type="submit" disabled={!name.trim() || start.isPending || unconsented}>
        <Play /> Start training
      </Button>
    </form>
  );
}

function CheckpointGuidance({ run, checkpoints }: { run: string; checkpoints: number[] }) {
  const [step, setStep] = useState(checkpoints[0] ?? 0);
  const [iterations, setIterations] = useState(10);
  const [value, setValue] = useState("");
  const client = useQueryClient();
  const key = ["checkpoint-guidance", run, step, iterations];
  const validSteps = Number.isInteger(iterations) && iterations >= 4 && iterations <= 50;
  const preset = useQuery({
    queryKey: key,
    queryFn: () => api.checkpointGuidance(run, step, iterations),
    enabled: validSteps,
  });
  const save = useMutation({
    mutationFn: (guidance: number | null) => api.setCheckpointGuidance(run, step, iterations, guidance),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: ["checkpoint-guidance", run] });
      setValue("");
    },
  });
  return (
    <details className="mt-2 space-y-2">
      <summary className="cursor-pointer">Narration guidance for a checkpoint</summary>
      <p className="text-xs text-muted-foreground">
        Applies to plain narration on the official engine at the selected generation step count.
      </p>
      <div className="grid gap-2 sm:grid-cols-3">
        <Field label="Checkpoint step">
          {(a) => (
            <Select
              {...a}
              value={step}
              onChange={(e) => {
                setStep(Number(e.target.value));
                setValue("");
              }}
            >
              {checkpoints.map((n) => (
                <option key={n} value={n}>
                  {n}
                </option>
              ))}
            </Select>
          )}
        </Field>
        <Field label="Generation steps">
          {(a) => (
            <Input
              {...a}
              type="number"
              min={4}
              max={50}
              value={iterations || ""}
              onChange={(e) => {
                setIterations(Number(e.target.value));
                setValue("");
              }}
            />
          )}
        </Field>
        <Field label="Guidance">
          {(a) => (
            <Input
              {...a}
              type="number"
              min={1}
              max={5}
              step="any"
              placeholder={preset.data?.guidance?.toString() ?? "App default"}
              value={value}
              onChange={(e) => setValue(e.target.value)}
            />
          )}
        </Field>
      </div>
      <div className="flex gap-2">
        <Button
          size="sm"
          disabled={!validSteps || Number(value) < 1 || Number(value) > 5 || save.isPending}
          onClick={() => save.mutate(Number(value))}
        >
          Save guidance
        </Button>
        <Button
          size="sm"
          variant="outline"
          disabled={preset.data?.guidance == null || save.isPending}
          onClick={() => save.mutate(null)}
        >
          Use app default
        </Button>
      </div>
      <ErrorNote error={preset.error ?? save.error} />
    </details>
  );
}

function RunDetail({ id }: { id: string }) {
  const client = useQueryClient();
  const detail = useQuery({ queryKey: ["training", id], queryFn: () => api.trainingRun(id) });
  const refresh = () => {
    void client.invalidateQueries({ queryKey: ["training"] });
    void client.invalidateQueries({ queryKey: ["jobs"] });
  };
  const cancel = useMutation({ mutationFn: api.cancelJob, onSettled: refresh });
  const resume = useMutation({ mutationFn: () => api.resumeTraining(id), onSettled: refresh });
  const remove = useMutation({ mutationFn: () => api.deleteTraining(id), onSettled: refresh });

  if (detail.error) return <ErrorNote error={detail.error} />;
  if (!detail.data) return <Loading />;
  const { run, job, checkpoints, losses, folder } = detail.data;
  const active = job?.status === "queued" || job?.status === "running";
  const reached = checkpoints[0]?.step ?? 0;

  return (
    <Card
      title={`${run.narrator} · ${run.name}`}
      actions={
        <div className="flex gap-2">
          {active && job && (
            <Button size="sm" variant="outline" onClick={() => cancel.mutate(job.id)}>
              <Square /> Stop
            </Button>
          )}
          {!active && reached < run.config.steps && (
            <Button size="sm" variant="outline" onClick={() => resume.mutate()}>
              <Play /> {checkpoints.length ? "Resume" : "Start again"}
            </Button>
          )}
          {!active && (
            <Button
              size="icon"
              variant="ghost"
              aria-label={`Delete run ${run.name}`}
              onClick={() => {
                if (window.confirm(`Delete "${run.name}" and its checkpoints?`)) remove.mutate();
              }}
            >
              <Trash2 />
            </Button>
          )}
        </div>
      }
    >
      <div className="space-y-3 text-sm">
        <p className="text-muted-foreground">
          {run.config.steps} steps · dataset “{run.dataset_name}” · rank {run.config.lora_rank} · started{" "}
          {formatTime(run.created_at)}
        </p>
        {job && (
          <div className="space-y-1">
            <p className="flex flex-wrap items-center gap-2">
              <Badge tone={tone[job.status]}>{job.status}</Badge>
              <span className="text-xs text-muted-foreground">{job.message}</span>
            </p>
            {job.status === "running" && <Meter label="Training progress" value={job.progress} max={1} />}
            {job.error && <p className="whitespace-pre-wrap break-words text-xs text-danger">{job.error}</p>}
          </div>
        )}
        <ErrorNote error={cancel.error ?? resume.error ?? remove.error} />
        <LossChart metrics={losses} />
        <div>
          <h3 className="font-medium">Checkpoints</h3>
          {checkpoints.length === 0 ? (
            <p className="text-xs text-muted-foreground">None saved yet.</p>
          ) : (
            <p className="text-xs text-muted-foreground">Steps {checkpoints.map((c) => c.step).join(", ")}</p>
          )}
          <p className="break-all text-xs text-muted-foreground">{folder}</p>
          {checkpoints.some(c => c.step > 0) && <CheckpointGuidance run={id} checkpoints={checkpoints.filter(c => c.step > 0).map(c => c.step)} />}
        </div>
        <p className="text-xs text-muted-foreground">
          A lower loss does not by itself mean better narration. Listen before choosing a checkpoint.
        </p>
      </div>
    </Card>
  );
}

function statusOf(summary: TrainingSummary) {
  return summary.job?.status ?? "queued";
}

export default function TrainingPage() {
  const training = useQuery({ queryKey: ["training"], queryFn: api.training });
  const datasets = useQuery({ queryKey: ["datasets"], queryFn: api.datasets });
  const [selected, setSelected] = useState<string | null>(null);
  const runs = training.data?.runs ?? [];
  const current = runs.find((r) => r.run.id === selected) ?? runs[0];

  return (
    <>
      <PageHeader title="Training studio" description="Fine-tune VoxCPM2 on a narrator with LoRA." />
      <ErrorNote error={training.error ?? datasets.error} />
      <div className="grid gap-4 xl:grid-cols-5">
        <div className="min-w-0 space-y-4 xl:col-span-2">
          <Card title="New run">
            {!training.data || !datasets.data ? (
              <Loading />
            ) : training.data.available ? (
              <NewRun datasets={datasets.data} defaults={training.data.defaults} />
            ) : (
              <p className="text-sm text-muted-foreground">{training.data.unavailable_reason}</p>
            )}
          </Card>
          <Card title="Runs">
            {training.data && runs.length === 0 && <Empty>No training runs yet.</Empty>}
            <ul className="space-y-1">
              {runs.map((summary) => (
                <li key={summary.run.id}>
                  <Button
                    variant={current?.run.id === summary.run.id ? "outline" : "ghost"}
                    className="w-full justify-between"
                    onClick={() => setSelected(summary.run.id)}
                  >
                    <span className="truncate">
                      {summary.run.narrator} · {summary.run.name}
                    </span>
                    <Badge tone={tone[statusOf(summary)]}>{statusOf(summary)}</Badge>
                  </Button>
                </li>
              ))}
            </ul>
          </Card>
        </div>
        <div className="min-w-0 xl:col-span-3">
          {current && <div className="space-y-4">
            <RunDetail key={current.run.id} id={current.run.id} />
            <ListeningStudio key={`checks-${current.run.id}`} current={current} runs={runs} />
          </div>}
        </div>
      </div>
    </>
  );
}
