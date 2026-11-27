// Types mirror `docs/architecture/api.md`.

export type JobStatus =
  | "queued"
  | "running"
  | "succeeded"
  | "failed"
  | "cancelled"
  | "interrupted";

export interface Job {
  id: string;
  kind: "speech_synthesis" | "model_download" | "model_verify";
  status: JobStatus;
  params: { request?: { text: string } } & Record<string, unknown>;
  error: string | null;
  progress: number;
  message: string | null;
  attempts: number;
  max_attempts: number;
  cancel_requested: boolean;
  created_at: number;
  started_at: number | null;
  finished_at: number | null;
}

export interface JobTransition {
  from_status: string | null;
  to_status: string;
  note: string | null;
  at: number;
}

export interface GenerationMetrics {
  cold_start: boolean;
  load_seconds: number | null;
  generate_seconds: number;
  real_time_factor: number;
  /** Null for engines whose PyTorch memory counters cannot be read. */
  peak_allocated_mib: number | null;
  peak_reserved_mib: number | null;
  device_used_before_mib: number | null;
  device_used_peak_mib: number | null;
  dtype: string;
}

export interface Take {
  seed: number;
  heard: string;
  comparison: { added: number; missing: number; substituted: number; passed: boolean };
}

export interface Verification {
  status: "passed" | "needs_review" | "not_checked";
  reason: string | null;
  takes: Take[];
  kept: number;
}

export interface Generation {
  id: string;
  job_id: string;
  provider: string;
  model_revision: string;
  request: {
    text: string;
    voice_description: string | null;
    cfg_value: number;
    inference_timesteps: number;
    seed: number;
  };
  sample_rate: number;
  channels: number;
  duration_secs: number;
  metrics: GenerationMetrics;
  /** Null for clips made before checking existed. */
  verification: Verification | null;
  created_at: number;
}

export interface ModelStatus {
  spec: {
    id: string;
    display_name: string;
    repo: string;
    revision: string;
    weights_license: string;
    sample_rate: number;
    files: { name: string; size: number }[];
  };
  installed: boolean;
  verified: boolean;
  source: "managed" | "hugging_face_cache" | null;
  path: string | null;
}

export interface ProviderStatus {
  id: string;
  display_name: string;
  model_id: string;
  capabilities: Record<string, boolean>;
  estimated_vram_mib: number;
  available: boolean;
  unavailable_reason: string | null;
  loaded: boolean;
}

export interface TranscriberStatus {
  model_id: string;
  available: boolean;
  unavailable_reason: string | null;
  loaded: boolean;
}

export interface Dashboard {
  generations: { count: number; total_duration_secs: number };
  job_counts: Record<JobStatus, number>;
  recent_jobs: Job[];
  models: ModelStatus[];
  providers: ProviderStatus[];
}

export interface Gpu {
  index: number;
  name: string;
  compute_capability: string | null;
  memory_total_mib: number;
  memory_used_mib: number;
  memory_free_mib: number;
  gpu_utilization_percent: number | null;
  temperature_c: number | null;
  power_watts: number | null;
  power_limit_watts: number | null;
}

export interface GpuSnapshot {
  available: boolean;
  error: string | null;
  driver_version: string | null;
  cuda_driver_version: string | null;
  gpus: Gpu[];
}

export interface SystemReport {
  host: {
    os: string;
    cpu: string;
    logical_cpus: number;
    memory_total_mib: number;
    memory_used_mib: number;
    disk_total_mib: number | null;
    disk_free_mib: number | null;
  };
  tools: { name: string; path: string | null; version: string | null }[];
  data_dir: string;
  models_dir: string;
}

export interface RuntimeSettings {
  idle_unload_seconds: number;
  vram_safety_margin_mib: number;
  default_cfg_value: number;
  default_inference_timesteps: number;
  verify_speech: boolean;
  max_regenerations: number;
}

export interface SpeechInput {
  text: string;
  voice_description?: string;
  cfg_value?: number;
  inference_timesteps?: number;
  seed?: number;
  provider?: string;
}

export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    message: string,
  ) {
    super(message);
  }
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  let response: Response;
  try {
    response = await fetch(`/api${path}`, {
      ...init,
      headers: init?.body ? { "Content-Type": "application/json" } : undefined,
    });
  } catch {
    throw new ApiError(0, "offline", "Cannot reach the NarratorForge server.");
  }
  const body: unknown = await response.json().catch(() => null);
  if (!response.ok) {
    const error = (body as { error?: { code?: string; message?: string } } | null)?.error;
    throw new ApiError(
      response.status,
      error?.code ?? "http_error",
      error?.message ?? `Request failed (HTTP ${response.status}).`,
    );
  }
  return body as T;
}

const post = <T>(path: string, body?: unknown) =>
  request<T>(path, { method: "POST", body: body === undefined ? undefined : JSON.stringify(body) });

export const api = {
  dashboard: () => request<Dashboard>("/dashboard"),
  system: () => request<SystemReport>("/system"),
  gpus: () => request<GpuSnapshot>("/gpus"),
  jobs: () => request<{ jobs: Job[] }>("/jobs?limit=100").then((r) => r.jobs),
  job: (id: string) => request<{ job: Job; history: JobTransition[] }>(`/jobs/${id}`),
  cancelJob: (id: string) => post<Job>(`/jobs/${id}/cancel`),
  retryJob: (id: string) => post<Job>(`/jobs/${id}/retry`),
  models: () => request<{ models: ModelStatus[] }>("/models").then((r) => r.models),
  downloadModel: (id: string) => post<Job>(`/models/${id}/download`),
  verifyModel: (id: string) => post<Job>(`/models/${id}/verify`),
  providers: () => request<{ providers: ProviderStatus[] }>("/providers").then((r) => r.providers),
  transcriber: () =>
    request<{ transcriber: TranscriberStatus }>("/providers").then((r) => r.transcriber),
  unload: () => post<{ ok: boolean }>("/providers/unload"),
  speech: (input: SpeechInput) => post<Job>("/speech", input),
  generations: () =>
    request<{ generations: Generation[] }>("/generations?limit=25").then((r) => r.generations),
  audioUrl: (id: string) => `/api/generations/${id}/audio`,
  settings: () => request<RuntimeSettings>("/settings"),
  saveSettings: (settings: RuntimeSettings) =>
    request<RuntimeSettings>("/settings", { method: "PUT", body: JSON.stringify(settings) }),
  login: (token: string) => post<{ ok: boolean }>("/session", { token }),
};
