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

## Pausing

A handler that declares itself pausable watches for a pause request and stops at a point
where nothing is lost. Only audiobook generation does: it finishes the passage in progress,
stops the speech and transcription workers so their GPU memory is freed at once, and ends.
The job is recorded as `interrupted` with the result `{"paused": true}` and the message
`Paused`. While it finishes the passage, its message reads "Pausing after the current
passage". A retry resumes it.

`interrupted` is used rather than a separate status for two reasons. Its existing rules are
the ones a pause needs: dependents keep waiting instead of failing, a retry requeues the job,
and it is never re-run at startup. A new status would also mean rebuilding the `jobs` table,
whose `CHECK` constraint lists the statuses and which other tables reference with cascading
deletes. Resuming the same job, rather than queueing a new render, keeps an automatic
export attached, because the export depends on that job. A paused job therefore stays paused
across restarts.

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

## GPU nodes

GPU work can run on another computer that connects as a GPU node
([ADR 0008](../decisions/0008-desktop-shell-and-gpu-nodes.md)). The `gpu_target` setting
chooses: `auto` uses the connected node with the most free memory and otherwise this
computer, `local` always uses this computer, and a node's name uses only that node. While
GPU work goes to a node, the VRAM check reads that node's free memory, reported every five
seconds, and models are referenced by id so that the node loads its own verified copy. If
the chosen node is not connected, GPU jobs fail with that reason instead of waiting.

Still one GPU job at a time, wherever it runs. A node that disconnects fails the request in
progress. Training checkpoints reach the server every minute, and when a run stops, so a
resumed run starts from the last one that arrived.

## Limits

The VRAM check is a snapshot: another application can allocate right after it. Utilization is
not considered, so a busy GPU with free memory is used, and generation is slower. Multi-GPU
placement is not implemented. Only audiobook generation can be paused. Training resumes from
its last checkpoint instead, and other jobs can only be cancelled.
