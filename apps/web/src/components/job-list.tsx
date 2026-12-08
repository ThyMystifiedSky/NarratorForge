import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ChevronDown, ChevronRight, Pause, Play, RotateCcw, X } from "lucide-react";
import { useState } from "react";

import { Button } from "@/components/ui/button";
import { Badge, Empty, ErrorNote, Meter, type Tone } from "@/components/ui/layout";
import { api, isPaused, isPausing, PAUSABLE_KINDS, type Job, type JobStatus } from "@/lib/api";
import { formatDuration, formatTime } from "@/lib/utils";

const tone: Record<JobStatus, Tone> = {
  queued: "neutral",
  running: "primary",
  succeeded: "success",
  failed: "danger",
  cancelled: "neutral",
  interrupted: "warning",
};

const kindLabel: Record<Job["kind"], string> = {
  speech_synthesis: "Speech generation",
  model_download: "Model download",
  model_verify: "Model verification",
  audio_import: "Audiobook import",
  book_import: "Ebook import",
  recording_transcribe: "Transcription",
  dataset_build: "Dataset build",
  dataset_export: "Dataset export",
  lora_training: "Voice training",
  production_render: "Audiobook generation",
  production_export: "Audiobook export",
  character_analysis: "Dialogue analysis",
};

function History({ id }: { id: string }) {
  const { data, error } = useQuery({ queryKey: ["job", id], queryFn: () => api.job(id) });
  if (error) return <ErrorNote error={error} />;
  return (
    <ol className="mt-2 space-y-1 border-l border-border pl-3 text-xs text-muted-foreground">
      {data?.history.map((step, index) => (
        <li key={index}>
          <span className="font-medium text-foreground">{step.to_status}</span> · {formatTime(step.at)}
          {step.note && <span className="block break-words">{step.note}</span>}
        </li>
      ))}
    </ol>
  );
}

function JobRow({ job }: { job: Job }) {
  const client = useQueryClient();
  const [open, setOpen] = useState(false);
  const refresh = () => client.invalidateQueries();
  const cancel = useMutation({ mutationFn: () => api.cancelJob(job.id), onSettled: refresh });
  const retry = useMutation({ mutationFn: () => api.retryJob(job.id), onSettled: refresh });
  const pause = useMutation({ mutationFn: () => api.pauseJob(job.id), onSettled: refresh });

  const active = job.status === "queued" || job.status === "running";
  const retryable = ["failed", "cancelled", "interrupted"].includes(job.status);
  const paused = isPaused(job);
  const pausing = isPausing(job);
  const pausable = job.status === "running" && PAUSABLE_KINDS.includes(job.kind) && !pausing;
  const label = job.cancel_requested && active ? "cancelling" : pausing ? "pausing" : paused ? "paused" : job.status;
  const elapsed =
    job.started_at && job.finished_at ? formatDuration((job.finished_at - job.started_at) / 1000) : null;
  const text = job.params.request?.text ?? job.params.path?.replace(/^\\\\\?\\/, "");

  return (
    <li className="py-3">
      <div className="flex items-start gap-3">
        <Button
          variant="ghost"
          size="icon"
          aria-expanded={open}
          aria-label={`History of ${kindLabel[job.kind]}`}
          onClick={() => setOpen(!open)}
        >
          {open ? <ChevronDown /> : <ChevronRight />}
        </Button>
        <div className="min-w-0 flex-1 space-y-1">
          <div className="flex flex-wrap items-center gap-2">
            <span className="text-sm font-medium">{kindLabel[job.kind]}</span>
            <Badge tone={paused ? "neutral" : tone[job.status]}>{label}</Badge>
            <span className="text-xs text-muted-foreground">
              {formatTime(job.created_at)}
              {elapsed && ` · ${elapsed}`}
              {job.attempts > 1 && ` · attempt ${job.attempts} of ${job.max_attempts}`}
            </span>
          </div>
          {text && <p className="truncate text-sm text-muted-foreground">{text}</p>}
          {job.status === "running" && <Meter label="Job progress" value={job.progress} max={1} />}
          {job.message && active && <p className="text-xs text-muted-foreground">{job.message}</p>}
          {job.error && <p className="whitespace-pre-wrap break-words text-xs text-danger">{job.error}</p>}
          <ErrorNote error={cancel.error ?? retry.error ?? pause.error} />
          {open && <History id={job.id} />}
        </div>
        {pausable && (
          <Button
            variant="outline"
            size="sm"
            disabled={pause.isPending}
            title="Finish the current passage, then stop and free the GPU"
            onClick={() => pause.mutate()}
          >
            <Pause /> Pause
          </Button>
        )}
        {active && (
          <Button variant="outline" size="sm" disabled={cancel.isPending} onClick={() => cancel.mutate()}>
            <X /> Cancel
          </Button>
        )}
        {retryable && (
          <Button variant="outline" size="sm" disabled={retry.isPending} onClick={() => retry.mutate()}>
            {paused ? (
              <>
                <Play /> Resume
              </>
            ) : (
              <>
                <RotateCcw /> Retry
              </>
            )}
          </Button>
        )}
      </div>
    </li>
  );
}

export function JobList({ jobs, empty = "No jobs yet." }: { jobs: Job[]; empty?: string }) {
  if (jobs.length === 0) return <Empty>{empty}</Empty>;
  return (
    <ul className="divide-y divide-border">
      {jobs.map((job) => (
        <JobRow key={job.id} job={job} />
      ))}
    </ul>
  );
}
