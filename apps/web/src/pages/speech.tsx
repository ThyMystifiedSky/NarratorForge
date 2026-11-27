import { zodResolver } from "@hookform/resolvers/zod";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { AudioLines } from "lucide-react";
import { lazy, Suspense } from "react";
import { useForm } from "react-hook-form";
import { Link } from "react-router";

import { JobList } from "@/components/job-list";
import { Button } from "@/components/ui/button";
import { Field, Input, Select, Textarea } from "@/components/ui/field";
import { Badge, Card, Empty, ErrorNote, Loading, PageHeader } from "@/components/ui/layout";
import { api, type Generation, type Verification } from "@/lib/api";
import { speechSchema, type SpeechForm } from "@/lib/speech-schema";
import { formatDuration, formatMib, formatTime } from "@/lib/utils";

const Waveform = lazy(() => import("@/components/waveform"));

const statusBadge = {
  passed: { tone: "success", label: "words checked" },
  needs_review: { tone: "danger", label: "needs review" },
  not_checked: { tone: "neutral", label: "not checked" },
} as const;

function WordCheck({ verification }: { verification: Verification }) {
  const { tone, label } = statusBadge[verification.status];
  const retakes = verification.takes.length - 1;
  const kept = verification.takes[verification.kept];
  return (
    <div className="space-y-1 text-xs text-muted-foreground">
      <p className="flex flex-wrap items-center gap-2">
        <Badge tone={tone}>{label}</Badge>
        {retakes > 0 && `after ${retakes} ${retakes === 1 ? "retake" : "retakes"}`}
        {verification.reason}
      </p>
      {verification.status === "needs_review" && kept && <p>Heard: {kept.heard}</p>}
    </div>
  );
}

function GenerationItem({ generation }: { generation: Generation }) {
  const { metrics, request } = generation;
  const deviceGrowth =
    metrics.device_used_peak_mib !== null && metrics.device_used_before_mib !== null
      ? Math.max(0, metrics.device_used_peak_mib - metrics.device_used_before_mib)
      : null;
  return (
    <li className="space-y-2 py-4">
      <p className="text-sm">{request.text}</p>
      {request.voice && (
        <p className="text-xs text-muted-foreground">
          Trained voice: {request.voice.name}, step {request.voice.step}
        </p>
      )}
      {request.voice_description && (
        <p className="text-xs text-muted-foreground">Voice: {request.voice_description}</p>
      )}
      {generation.verification && <WordCheck verification={generation.verification} />}
      <Suspense fallback={<Loading />}>
        <Waveform url={api.audioUrl(generation.id)} label={request.text.slice(0, 40)} />
      </Suspense>
      <p className="text-xs text-muted-foreground tabular-nums">
        {formatTime(generation.created_at)} · {formatDuration(generation.duration_secs)} at{" "}
        {generation.sample_rate / 1000} kHz · generated in {formatDuration(metrics.generate_seconds)}{" "}
        (RTF {metrics.real_time_factor.toFixed(2)}) ·{" "}
        {metrics.peak_reserved_mib !== null
          ? `peak VRAM ${formatMib(metrics.peak_reserved_mib)}`
          : `VRAM growth ${formatMib(deviceGrowth)}`}{" "}
        · {generation.provider} · {metrics.dtype} · seed {request.seed}
        {metrics.cold_start && " · cold start"}
      </p>
    </li>
  );
}

export default function SpeechPage() {
  const client = useQueryClient();
  const providers = useQuery({ queryKey: ["providers"], queryFn: api.providers });
  const models = useQuery({ queryKey: ["models"], queryFn: api.models });
  const jobs = useQuery({ queryKey: ["jobs"], queryFn: api.jobs });
  const generations = useQuery({ queryKey: ["generations"], queryFn: api.generations });
  const transcriber = useQuery({ queryKey: ["providers", "transcriber"], queryFn: api.transcriber });
  const available = (providers.data ?? []).filter((p) => p.available);
  const training = useQuery({ queryKey: ["training"], queryFn: api.training });
  const voices = (training.data?.runs ?? []).filter((r) => r.checkpoints.some((c) => c.step > 0));
  // Only warn when nothing at all can generate.
  const provider = available.length ? undefined : providers.data?.[0];
  const installed = models.data?.[0]?.installed;

  const form = useForm<SpeechForm>({
    resolver: zodResolver(speechSchema),
    defaultValues: { provider: "", voice: "", text: "", voice_description: "", seed: "" },
  });
  const submit = useMutation({
    mutationFn: (values: SpeechForm) =>
      api.speech({
        text: values.text,
        voice_description: values.voice_description || undefined,
        seed: values.seed ? Number(values.seed) : undefined,
        provider: values.provider || undefined,
        ...(values.voice
          ? { voice_run: values.voice.split(":")[0], voice_step: Number(values.voice.split(":")[1]) }
          : {}),
      }),
    onSuccess: () => client.invalidateQueries({ queryKey: ["jobs"] }),
  });
  const active = (jobs.data ?? []).filter(
    (j) => j.kind === "speech_synthesis" && j.status !== "succeeded",
  );
  const errors = form.formState.errors;

  return (
    <>
      <PageHeader
        title="Speech lab"
        description="Try VoxCPM2 on a passage. This is a test bench, not the audiobook production studio."
        actions={<Badge tone="warning">Experimental</Badge>}
      />
      <div className="grid gap-4 xl:grid-cols-5">
        <div className="space-y-4 xl:col-span-2">
          <Card title="New generation">
            {provider && (
              <p role="alert" className="mb-3 text-sm text-warning">
                {provider.unavailable_reason}
              </p>
            )}
            {models.data && !installed && (
              <p role="alert" className="mb-3 text-sm text-warning">
                The model is not installed. <Link to="/models" className="underline">Download it</Link>{" "}
                first.
              </p>
            )}
            {transcriber.data && !transcriber.data.available && (
              <p className="mb-3 text-sm text-muted-foreground">
                Generated words will not be checked: {transcriber.data.unavailable_reason}.
              </p>
            )}
            <form
              className="space-y-4"
              noValidate
              onSubmit={form.handleSubmit((values) => submit.mutate(values))}
            >
              {available.length > 1 && (
                <Field label="Engine" hint="The official runtime is the reference for quality.">
                  {(a11y) => (
                    <Select {...a11y} {...form.register("provider")}>
                      {available.map((option, index) => (
                        <option key={option.id} value={index === 0 ? "" : option.id}>
                          {option.display_name}
                        </option>
                      ))}
                    </Select>
                  )}
                </Field>
              )}
              {voices.length > 0 && (
                <Field label="Trained voice" hint="Use the same seed to compare voices and checkpoints.">
                  {(a11y) => (
                    <Select {...a11y} {...form.register("voice")}>
                      <option value="">None (base model)</option>
                      {voices.map(({ run, checkpoints }) => (
                        <optgroup key={run.id} label={`${run.narrator} · ${run.name}`}>
                          {checkpoints
                            .filter((c) => c.step > 0)
                            .map((c) => (
                              <option key={c.step} value={`${run.id}:${c.step}`}>
                                {run.name}, step {c.step}
                              </option>
                            ))}
                        </optgroup>
                      ))}
                    </Select>
                  )}
                </Field>
              )}
              <Field label="Text" error={errors.text?.message}>
                {(a11y) => <Textarea {...a11y} {...form.register("text")} />}
              </Field>
              <Field
                label="Voice description (optional)"
                hint="For example: an older man, warm and unhurried."
                error={errors.voice_description?.message}
              >
                {(a11y) => <Input {...a11y} {...form.register("voice_description")} />}
              </Field>
              <Field
                label="Seed (optional)"
                hint="Reuse a seed to repeat a result with the same settings."
                error={errors.seed?.message}
              >
                {(a11y) => <Input inputMode="numeric" {...a11y} {...form.register("seed")} />}
              </Field>
              <ErrorNote error={submit.error ?? providers.error} />
              <Button type="submit" disabled={submit.isPending}>
                <AudioLines /> Generate speech
              </Button>
            </form>
          </Card>
          <Card title="In progress and unfinished">
            <JobList jobs={active.slice(0, 5)} empty="Nothing is waiting." />
          </Card>
        </div>
        <Card title="Generated audio" className="xl:col-span-3">
          <ErrorNote error={generations.error} />
          {generations.data?.length === 0 && <Empty>Generated clips will appear here.</Empty>}
          <ul className="divide-y divide-border">
            {generations.data?.map((generation) => (
              <GenerationItem key={generation.id} generation={generation} />
            ))}
          </ul>
        </Card>
      </div>
    </>
  );
}
