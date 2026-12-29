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
  kind: "speech_synthesis" | "model_download" | "model_verify" | "audio_import"
    | "book_import"
    | "recording_transcribe"
    | "dataset_build"
    | "dataset_export"
    | "lora_training"
    | "production_render"
    | "production_export"
    | "character_analysis";
  status: JobStatus;
  params: { request?: { text: string }; path?: string } & Record<string, unknown>;
  result?: Record<string, unknown> | null;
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

/** Kinds that can stop at a safe point and resume later without losing work. */
export const PAUSABLE_KINDS: ReadonlyArray<Job["kind"]> = ["production_render"];
/** Shown by the server on a running job between a pause request and the pause. */
export const PAUSING_MESSAGE = "Pausing after the current passage";

/** A paused job is recorded as interrupted with `{"paused": true}`; a retry resumes it. */
export function isPaused(job: Pick<Job, "status" | "result">): boolean {
  return job.status === "interrupted" && job.result?.paused === true;
}

export function isPausing(job: Pick<Job, "status" | "message">): boolean {
  return job.status === "running" && job.message === PAUSING_MESSAGE;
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
    voice?: { name: string; step: number } | null;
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

export interface Recording {
  id: string;
  title: string;
  author: string | null;
  narrator: string | null;
  duration_secs: number;
  size_bytes: number;
  managed: boolean;
  book_id: string | null;
  imported_at: number;
  /** Set by the client when every chapter has a transcript. */
  transcribed?: boolean;
  transcribed_chapters?: number;
  chapter_count: number;
}

export interface LibraryRoots {
  roots: string[];
  /** The ones added in the app, which can be removed here. */
  removable: string[];
  can_edit: boolean;
  config_file: string;
}

export interface Folder {
  name: string;
  path: string;
}

export interface RecordingChapter {
  position: number;
  file_position: number;
  title: string | null;
  start_secs: number;
  end_secs: number;
}

export interface LibraryBook {
  id: string;
  title: string;
  authors: string[];
  language: string | null;
  words: number;
  chapter_count: number;
  series_id: string | null;
  series_number: number | null;
}

export interface Series {
  id: string;
  name: string;
  books: number;
  characters: number;
  acronyms?: Pronunciation[];
}

export interface Character {
  id: string;
  series_id: string;
  name: string;
  aliases: string[];
  description: string;
  voice_description: string;
  reference_sample_id?: string | null;
  reference_variants?: Record<string, string>;
  quotes: number;
}

export type CharacterChange = Partial<
  Pick<Character, "name" | "aliases" | "description" | "voice_description">
>;

export interface Quote {
  id: string;
  chapter: number;
  text: string;
  before: string;
  after: string;
  character_id: string | null;
  source: "model" | "user";
}

export interface QuotePage {
  quotes: Quote[];
  counts: { total: number; unknown: number; corrected: number; analyzed_chapters: number };
}

export interface LlmStatus {
  url: string;
  model: string;
  this_machine: boolean;
  reachable: boolean;
  models: string[];
  error: string | null;
}

export interface BrowseEntry {
  name: string;
  path: string;
  kind: "directory" | "audio" | "book";
  size_bytes: number | null;
  imported: boolean;
}

export type TextSource = "ebook" | "transcript";

export interface Dataset {
  id: string;
  name: string;
  narrator: string | null;
  text_source: TextSource;
  sources: { recording_id: string }[];
  created_at: number;
  exported_at: number | null;
  samples: number;
  included: number;
  included_secs: number;
  validation_secs: number;
}

export interface Sample {
  id: string;
  position: number;
  chapter: number;
  start_secs: number;
  end_secs: number;
  text: string;
  heard: string;
  corrected: string | null;
  differences: { written: string; heard: string }[];
  confidence: number;
  rejection: string | null;
  included: boolean;
  split: "train" | "validation";
}

export type SampleFilter = "all" | "included" | "excluded" | "validation" | "train";

export interface AlignedWord {
  text: string;
  start_secs: number;
  end_secs: number;
  confidence: number | null;
  /** Wholly inside the cut. */
  inside: boolean;
}

export interface Alignment {
  sample: Sample;
  /** The recording the padded audio covers, in seconds within the file. */
  window_start: number;
  window_end: number;
  words: AlignedWord[];
  dataset_exported: boolean;
}

export interface TrainingConfig {
  steps: number;
  batch_size: number;
  grad_accum_steps: number;
  learning_rate: number;
  lora_rank: number;
  lora_alpha: number;
  save_interval: number;
  valid_interval: number;
}

export interface TrainingRun {
  id: string;
  name: string;
  narrator: string;
  dataset_id: string;
  dataset_name: string;
  config: TrainingConfig;
  created_at: number;
}

export interface Narrator {
  id: string;
  name: string;
  /** Voice, pace and style, in the owner's words. */
  notes: string;
  created_at: number;
}

/** One grant of consent to adapt a model to a narrator's voice. */
export interface Consent {
  id: string;
  narrator_id: string;
  granted_by: string;
  /** YYYY-MM-DD, as the consent states it. */
  granted_on: string;
  scope: string;
  evidence: string;
  recorded_at: number;
  withdrawn_at: number | null;
}

export type ConsentGrant = Pick<Consent, "granted_by" | "granted_on" | "scope" | "evidence">;

export interface NarratorSummary {
  name: string;
  /** Null for a narrator the library names who has no profile yet. */
  profile: Narrator | null;
  consent: Consent | null;
  recordings: number;
  recorded_secs: number;
  datasets: number;
  voices: number;
  productions: number;
}

export interface NarratorVoice extends TrainingRun {
  latest_step: number | null;
  series: { series_id: string; series: string; step: number }[];
}

export interface NarratorDetail {
  profile: Narrator;
  consent: Consent | null;
  history: Consent[];
  recordings: Recording[];
  datasets: Dataset[];
  voices: NarratorVoice[];
  productions: { id: string; title: string; created_at: number }[];
}

export interface TrainingMetric {
  split: string;
  name: string;
  step: number;
  value: number;
}

export interface TrainingSummary {
  run: TrainingRun;
  job: Job | null;
  checkpoints: { step: number; path: string }[];
  folder: string;
}

export interface TrainingListing {
  runs: TrainingSummary[];
  available: boolean;
  unavailable_reason: string | null;
  defaults: TrainingConfig;
}

export type SegmentStatus = "pending" | "passed" | "needs_review" | "not_checked" | "failed";

export interface Segment {
  id: string;
  production_id: string;
  position: number;
  chapter_title: string;
  text: string;
  /** The character whose voice reads it; null is the narrator. */
  speaker: string | null;
  status: SegmentStatus;
  audio: string | null;
  duration_secs: number | null;
  heard: string | null;
  error: string | null;
  takes_asked: number;
  /** How a flagged passage was settled: kept by a person, or heard right once the names were known. */
  review_note?: "kept" | "names" | null;
  /** The book's wording, when the text was changed. */
  original_text?: string | null;
}

export type ReviewMark = "same" | "missing" | "changed" | "added";

export interface ReviewPart {
  text: string;
  mark: ReviewMark;
  /** For a changed word, what was heard instead. */
  heard?: string;
}

export interface FlaggedSegment extends Segment {
  quality_issue?: { message: string; sample_id: string | null } | null;
  /** What the voice was given, when it differs from the text. */
  spoken: string | null;
  parts: ReviewPart[];
  errors: number;
}

export interface Pronunciation {
  written: string;
  spoken: string;
}

export interface BookName {
  name: string;
  count: number;
  spoken: string | null;
  example: { segment_id: string; takes_asked: number } | null;
}

export interface Review {
  counts: ProductionSummary["counts"] & { passed: number; not_checked: number };
  flagged: FlaggedSegment[];
  outdated_readings: number;
  kept: number;
  settled_by_names: number;
  edited: number;
  names: BookName[];
  pronunciations: Pronunciation[];
  render_job: Job | null;
  export_job: Job | null;
}

/** Where a checked word is said in a passage, and what a recognizer not told the name heard. */
export interface WordOccurrence {
  heard: string;
  start_secs: number;
  end_secs: number;
}

/** A dataset sample in which the narrator says a word, and where in the sample. */
export interface NarratorReading {
  sample_id: string;
  dataset: string;
  text: string;
  occurrence: WordOccurrence | null;
}

export interface WordCheckSummary {
  word: string;
  spoken: string | null;
  passages: number;
  unheard: number;
  wrong: number;
}

export interface WordReading {
  key: string;
  heard: string;
  count: number;
  accepted: boolean;
}

export interface CheckedPassage {
  segment_id: string;
  production_id: string;
  position: number;
  chapter_title: string;
  text: string;
  original_text: string | null;
  status: string;
  takes_asked: number;
  occurrences: WordOccurrence[];
  verdict: "right" | "wrong" | null;
  right: boolean | null;
}

export interface WordCheck {
  word: string;
  spoken: string | null;
  accepted: string[];
  readings: WordReading[];
  passages: CheckedPassage[];
  unheard: number;
  wrong: number;
  job: Job | null;
}

export interface Production {
  id: string;
  title: string;
  narrator: string;
  settings: { provider: string; voice: { name: string; step: number } | null; book_id?: string; revision_of?: string };
  created_at: number;
}

export interface ProductionSummary {
  production: Production;
  voices: { key: string; name: string; description: string; take: number; ready: boolean; recorded?: boolean; transcript?: string }[];
  voice_preview_text: string;
  counts: {
    total: number;
    pending: number;
    needs_review: number;
    failed: number;
    duration_secs: number;
    pending_chars: number;
  };
  render_job: Job | null;
  export_job: Job | null;
  files: { format: string; name: string; size_bytes: number }[];
  folder: string;
}

export interface ProductionInput {
  automatic?: boolean;
  remember_series_voice?: boolean;
  book_id: string;
  chapters?: number[];
  provider?: string;
  voice_run?: string;
  voice_step?: number;
  voice_description?: string;
  reference_sample_id?: string;
  audio_only_reference?: boolean;
  consent?: boolean;
  character_voices?: boolean;
}

export interface BookSection {
  position: number;
  title: string | null;
  words: number;
}

export interface Dashboard {
  library: { recordings: number; total_duration_secs: number; books: number };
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
  llm_url: string;
  llm_model: string;
  llm_allow_remote: boolean;
  /** "auto", "local" or a GPU node's name. */
  gpu_target: string;
}

export interface GpuState {
  name: string;
  total_mib: number;
  free_mib: number;
}

/** Whether a GPU node can run one kind of worker. */
export interface Readiness {
  kind: string;
  problem: string | null;
}

export interface GpuNodeRecord {
  id: string;
  name: string;
  created_at: number;
  last_seen_at: number | null;
}

export interface GpuNode extends GpuNodeRecord {
  connected: boolean;
  version: string | null;
  gpu: GpuState | null;
  workers: Readiness[];
  connected_at: number | null;
  /** Workers it is running for this server now. */
  sessions: number;
}

export interface GpuNodes {
  nodes: GpuNode[];
  /** The node GPU work goes to; null when it runs on this server. */
  using: string | null;
  version: string;
}

export interface ListeningCandidate { run: string; step: number; style: string; reference: string }
export interface ListeningCheck {
  id: string;
  sample: string;
  text: string;
  seconds: number;
  choice: string | null;
  original_words: Take["comparison"];
  takes: {
    status: JobStatus;
    error: string | null;
    generation: string | null;
    verification: Verification | null;
    seconds: number | null;
    answer: { voice: string; step: number; style: string | null; reference: string } | null;
  }[];
}

export interface SpeechInput {
  text: string;
  voice_description?: string;
  cfg_value?: number;
  inference_timesteps?: number;
  seed?: number;
  provider?: string;
  voice_run?: string;
  voice_step?: number;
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

const send = <T>(method: "PUT" | "PATCH" | "DELETE", path: string, body?: unknown) =>
  request<T>(path, { method, body: body === undefined ? undefined : JSON.stringify(body) });

export const api = {
  listeningChecks: (run: string) => request<{ checks: ListeningCheck[] }>(`/training/${run}/checks`).then(r => r.checks),
  startListeningCheck: (run: string, sample: string, candidates: ListeningCandidate[], reference_sample?: string, consent = false) =>
    post<{ id: string }>(`/training/${run}/checks`, { sample, candidates, reference_sample, consent }),
  voteListeningCheck: (id: string, choice: string) => post<null>(`/listening-checks/${id}/vote`, { choice }),
  llm: () => request<LlmStatus>("/llm"),
  narrators: () => request<{ narrators: NarratorSummary[] }>("/narrators").then((r) => r.narrators),
  narrator: (id: string) => request<NarratorDetail>(`/narrators/${id}`),
  createNarrator: (name: string, notes = "") => post<Narrator>("/narrators", { name, notes }),
  setNarratorNotes: (id: string, notes: string) => send<NarratorDetail>("PATCH", `/narrators/${id}`, { notes }),
  deleteNarrator: (id: string) => send<{ ok: boolean }>("DELETE", `/narrators/${id}`),
  recordConsent: (id: string, grant: ConsentGrant) => post<Consent>(`/narrators/${id}/consent`, grant),
  withdrawConsent: (id: string) => post<{ withdrawn: number }>(`/narrators/${id}/consent/withdraw`, {}),
  series: () => request<{ series: Series[] }>("/series").then((r) => r.series),
  createSeries: (name: string) => post<Series>("/series", { name }),
  setSeriesAcronyms: (id: string, acronyms: Pronunciation[]) =>
    send<{ acronyms: Pronunciation[] }>("PUT", `/series/${id}/acronyms`, { acronyms }),
  deleteSeries: (id: string) => send<{ ok: boolean }>("DELETE", `/series/${id}`),
  setBookSeries: (book: string, series_id: string | null, number: number | null) =>
    send<{ ok: boolean }>("PUT", `/library/books/${book}/series`, { series_id, number }),
  characters: (series: string) =>
    request<{ characters: Character[] }>(`/series/${series}/characters`).then((r) => r.characters),
  findCharacterReferences: (series: string, book_id: string, dataset_ids: string[], consent: boolean) =>
    post<{ dataset_id: string | null; total_quotes: number; named_quotes: number; speakers: number; with_reference: number; references_added: number; added: string[] }>(
      `/series/${series}/character-references`, { book_id, dataset_ids, consent },
    ),
  addCharacter: (series: string, name: string) =>
    post<Character>(`/series/${series}/characters`, { name }),
  changeCharacter: (id: string, change: CharacterChange) =>
    send<Character>("PATCH", `/characters/${id}`, change),
  setCharacterReference: (id: string, sample_id: string, consent: boolean) =>
    send<Character>("PUT", `/characters/${id}/reference`, { sample_id, consent }),
  clearCharacterReference: (id: string) => send<Character>("DELETE", `/characters/${id}/reference`),
  mergeCharacter: (id: string, into: string) => post<Character>(`/characters/${id}/merge`, { into }),
  deleteCharacter: (id: string) => send<{ ok: boolean }>("DELETE", `/characters/${id}`),
  analyzeBook: (book: string, restart: boolean, chapters?: number[]) =>
    post<Job>(`/library/books/${book}/analyze`, { restart, chapters }),
  quotes: (book: string, unknown: boolean, offset: number, limit: number, chapter?: number) =>
    request<QuotePage>(
      `/library/books/${book}/quotes?unknown=${unknown}&offset=${offset}&limit=${limit}${chapter === undefined ? "" : `&chapter=${chapter}`}`,
    ),
  setSpeaker: (quote: string, character_id: string | null) =>
    send<unknown>("PATCH", `/quotes/${quote}`, { character_id }),
  dashboard: () => request<Dashboard>("/dashboard"),
  system: () => request<SystemReport>("/system"),
  gpus: () => request<GpuSnapshot>("/gpus"),
  jobs: () => request<{ jobs: Job[] }>("/jobs?limit=100").then((r) => r.jobs),
  job: (id: string) => request<{ job: Job; history: JobTransition[] }>(`/jobs/${id}`),
  cancelJob: (id: string) => post<Job>(`/jobs/${id}/cancel`),
  retryJob: (id: string) => post<Job>(`/jobs/${id}/retry`),
  pauseJob: (id: string) => post<Job>(`/jobs/${id}/pause`),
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
  nodes: () => request<GpuNodes>("/nodes"),
  addNode: (name: string) => post<{ node: GpuNodeRecord; token: string }>("/nodes", { name }),
  removeNode: (id: string) => request<{ ok: boolean }>(`/nodes/${id}`, { method: "DELETE" }),
  settings: () => request<RuntimeSettings>("/settings"),
  saveSettings: (settings: RuntimeSettings) =>
    request<RuntimeSettings>("/settings", { method: "PUT", body: JSON.stringify(settings) }),
  libraryRoots: () => request<LibraryRoots>("/library/roots"),
  addRoot: (path: string) => post<LibraryRoots>("/library/roots", { path }),
  removeRoot: (path: string) =>
    request<LibraryRoots>(`/library/roots?path=${encodeURIComponent(path)}`, { method: "DELETE" }),
  folders: (path: string) =>
    request<{ folders: Folder[] }>(`/library/folders?path=${encodeURIComponent(path)}`).then(
      (r) => r.folders,
    ),
  browse: (path: string) =>
    request<{ entries: BrowseEntry[] }>(`/library/browse?path=${encodeURIComponent(path)}`).then(
      (r) => r.entries,
    ),
  importItem: (item: { kind: "audio" | "book"; path: string; copy: boolean }) =>
    post<Job>("/library/import", item),
  recordings: () =>
    request<{
      recordings: Recording[];
      transcribed_chapters?: Record<string, number>;
      chapter_counts?: Record<string, number>;
    }>("/library/recordings").then((r) =>
      r.recordings.map((recording) => {
        const done = r.transcribed_chapters?.[recording.id] ?? 0;
        const total = r.chapter_counts?.[recording.id] ?? 0;
        return {
          ...recording,
          chapter_count: total,
          transcribed_chapters: done,
          transcribed: total > 0 && done >= total,
        };
      }),
    ),
  transcribe: (id: string) => post<Job>(`/library/recordings/${id}/transcribe`),
  datasets: () => request<{ datasets: Dataset[] }>("/datasets").then((r) => r.datasets),
  createDataset: (input: { name: string; recording_ids: string[]; text_source: TextSource; narration_only?: boolean }) =>
    post<Job>("/datasets", input),
  bookChapters: (id: string) =>
    request<{ chapters: BookSection[] }>(`/library/books/${id}`).then((r) => r.chapters),
  productions: () =>
    request<{ productions: ProductionSummary[] }>("/productions").then((r) => r.productions),
  createProduction: (input: ProductionInput) => post<Production>("/productions", input),
  renderProduction: (id: string) => post<Job>(`/productions/${id}/render`),
  reviseProductionCast: (id: string, book_id: string) =>
    post<Production>(`/productions/${id}/cast-revision`, { book_id }),
  pauseProduction: (id: string) => post<Job>(`/productions/${id}/pause`),
  designProductionVoices: (id: string) => post<Job>(`/productions/${id}/voices`),
  redoProductionVoice: (id: string, key: string) =>
    post<ProductionSummary>(`/productions/${id}/voices/${encodeURIComponent(key)}/redo`),
  productionVoiceAudioUrl: (id: string, key: string, take: number) =>
    `/api/productions/${id}/voices/${encodeURIComponent(key)}/audio?take=${take}`,
  exportProduction: (id: string, format: string) =>
    post<Job>(`/productions/${id}/export`, { format }),
  deleteProduction: (id: string) =>
    request<{ ok: boolean }>(`/productions/${id}`, { method: "DELETE" }),
  segments: (id: string, status: string, offset: number, limit: number) =>
    request<{ segments: Segment[] }>(
      `/productions/${id}/segments?offset=${offset}&limit=${limit}${status ? `&status=${status}` : ""}`,
    ).then((r) => r.segments),
  redoSegment: (production: string, segment: string, change: { text?: string }) =>
    request<Segment>(`/productions/${production}/segments/${segment}`, {
      method: "PATCH",
      body: JSON.stringify(change),
    }),
  segmentAudioUrl: (segment: Pick<Segment, "production_id" | "id" | "takes_asked">) =>
    `/api/productions/${segment.production_id}/segments/${segment.id}/audio?take=${segment.takes_asked}`,
  review: (id: string) => request<Review>(`/productions/${id}/review`),
  fixFlagged: (id: string, includeOutdated: boolean) =>
    post<Job>(`/productions/${id}/fix${includeOutdated ? "?include_outdated=true" : ""}`),
  keepSegment: (production: string, segment: string) =>
    post<Segment>(`/productions/${production}/segments/${segment}/keep`),
  setPronunciations: (id: string, pronunciations: Pronunciation[]) =>
    send<{ redone: number }>("PUT", `/productions/${id}/pronunciations`, { pronunciations }),
  wordChecks: (id: string) => request<WordCheckSummary[]>(`/productions/${id}/word-checks`),
  wordCheck: (id: string, word: string) =>
    request<WordCheck>(`/productions/${id}/word-checks/${encodeURIComponent(word)}`),
  startWordCheck: (id: string, word: string, retakeRounds = 0) =>
    post<Job>(`/productions/${id}/word-checks`, { word, retake_rounds: retakeRounds }),
  setWordAccepted: (id: string, word: string, accepted: string[]) =>
    send<WordCheck>("PUT", `/productions/${id}/word-checks/${encodeURIComponent(word)}`, { accepted }),
  setWordVerdict: (id: string, word: string, segment: string, takesAsked: number, verdict: "right" | "wrong" | null) =>
    send<null>("PUT", `/productions/${id}/word-checks/${encodeURIComponent(word)}/passages/${segment}`, {
      takes_asked: takesAsked,
      verdict,
    }),
  narratorSays: (id: string, word: string) =>
    request<NarratorReading[]>(`/productions/${id}/narrator-says?word=${encodeURIComponent(word)}`),
  deleteWordCheck: (id: string, word: string) =>
    send<null>("DELETE", `/productions/${id}/word-checks/${encodeURIComponent(word)}`),
  productionFileUrl: (id: string, format: string, name: string) =>
    `/api/productions/${id}/files/${format}/${encodeURIComponent(name)}`,
  training: () => request<TrainingListing>("/training"),
  checkpointGuidance: (run: string, checkpoint: number, steps: number) =>
    request<{ guidance: number | null }>(`/training/${run}/guidance/${checkpoint}/${steps}`),
  setCheckpointGuidance: (run: string, checkpoint: number, steps: number, guidance: number | null) =>
    send<{ guidance: number | null }>("PUT", `/training/${run}/guidance/${checkpoint}/${steps}`, { guidance }),
  trainingRun: (id: string) =>
    request<TrainingSummary & { losses: TrainingMetric[] }>(`/training/${id}`),
  startTraining: (input: { dataset_id: string; name: string; config: TrainingConfig }) =>
    post<{ run: TrainingRun; job: Job }>("/training", input),
  resumeTraining: (id: string) => post<Job>(`/training/${id}/resume`),
  deleteTraining: (id: string) => request<{ ok: boolean }>(`/training/${id}`, { method: "DELETE" }),
  samples: (id: string, filter: SampleFilter, offset: number, limit: number, weakestFirst = false) =>
    request<{ samples: Sample[] }>(
      `/datasets/${id}/samples?filter=${filter}&offset=${offset}&limit=${limit}${weakestFirst ? "&order=confidence" : ""}`,
    ).then((r) => r.samples),
  reviewSample: (
    id: string,
    change: { included?: boolean; corrected?: string; start_secs?: number; end_secs?: number },
  ) => request<Sample>(`/samples/${id}`, { method: "PATCH", body: JSON.stringify(change) }),
  sampleAudioUrl: (id: string, pad?: number) => `/api/samples/${id}/audio${pad ? `?pad=${pad}` : ""}`,
  sampleAlignment: (id: string, pad: number) => request<Alignment>(`/samples/${id}/alignment?pad=${pad}`),
  exportDataset: (id: string) => post<Job>(`/datasets/${id}/export`),
  deleteDataset: (id: string) => request<{ ok: boolean }>(`/datasets/${id}`, { method: "DELETE" }),
  recording: (id: string) =>
    request<{ recording: Recording; chapters: RecordingChapter[] }>(`/library/recordings/${id}`),
  setNarrator: (id: string, narrator: string) =>
    request<Recording>(`/library/recordings/${id}`, {
      method: "PATCH",
      body: JSON.stringify({ narrator }),
    }),
  linkBook: (id: string, bookId: string | null) =>
    request<{ ok: boolean }>(`/library/recordings/${id}/book`, {
      method: "PUT",
      body: JSON.stringify({ book_id: bookId }),
    }),
  deleteRecording: (id: string) =>
    request<{ ok: boolean }>(`/library/recordings/${id}`, { method: "DELETE" }),
  books: () => request<{ books: LibraryBook[] }>("/library/books").then((r) => r.books),
  deleteBook: (id: string) =>
    request<{ ok: boolean }>(`/library/books/${id}`, { method: "DELETE" }),
  login: (token: string) => post<{ ok: boolean }>("/session", { token }),
};
