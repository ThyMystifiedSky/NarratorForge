# Jobs and GPU scheduling

## States

```
queued ──▶ running ──▶ succeeded
  │  ▲        ├──▶ failed ──────┐
  │  └────────┤ (bounded retry) │
  │           ├──▶ cancelled ───┤ manual retry ──▶ queued
  │           └──▶ interrupted ─┘
  ├──▶ cancelled
  └──▶ failed (no handler, or a dependency failed)
```

Transitions are checked in Rust and applied with a compare-and-set on the current status.
Every transition is recorded in `job_transitions`.

## Guarantees

- Claiming a job is atomic, and one process owns the database.
- A job found `running` at startup becomes `interrupted`. It is **never** re-run
  automatically.
- Graceful shutdown cancels running work and records it as `interrupted`.
- Retries stop at `max_attempts` (synthesis 2, download 3, verify 1).
- A handler panic fails the job and frees its slot.
- Output files are written under a temporary name and renamed after validation.

## Resources

- One GPU job at a time; up to two CPU jobs alongside.
- Before a GPU job starts, free VRAM on GPU 0 must cover the estimate plus a safety margin
  (default 1024 MiB). The official runtime asks for 9216 MiB cold, Nano-vLLM for 13312 MiB,
  either for 1024 MiB when already loaded.
- Transcribing a recording holds the GPU slot for its whole length, so speech requests wait.
  It asks for 8192 MiB cold (4096 MiB if the transcriber is loaded): it decodes in batches.
- A job for one engine unloads the other inside its GPU slot.
- A checked job also requires 5120 MiB for the transcriber when it is not loaded. The speech
  model and transcriber stay resident together; retakes happen inside one job attempt.
- A job that does not fit stays queued with an explanation and spends no attempt. Later GPU
  jobs do not overtake it.
- NarratorForge never terminates processes it did not start.
- The model worker is stopped after 5 idle minutes (configurable). Killing the process is how
  CUDA memory is released.
- After out-of-memory the worker is discarded and the job retried once. Precision and
  quantization are never changed.

## Limits

The VRAM check is a snapshot: another application can allocate right after it. Utilization is
not considered, so a busy GPU with free memory is used, and generation is slower. Multi-GPU
placement, pausing and job checkpointing are not implemented.
