# Training

LoRA fine-tuning of VoxCPM2 on an exported dataset, using the official trainer.

## Pieces

- **Trainer**: `scripts/train_voxcpm_finetune.py` from upstream tag 2.0.3, which matches the
  installed `voxcpm` package. The package does not ship it, so `scripts/fetch_trainer.ps1`
  fetches it into `workers/voxcpm/upstream/` (not committed) and checks its SHA-256. The
  worker checks the hash again before running it.
- **Job** `lora_training`: unloads NarratorForge's other models, holds the GPU for the whole
  run, stores metrics as they arrive. It is never retried automatically.
- **Output**: `<data>/voices/<narrator>/<run name>-<id>/` with `checkpoints/`, `logs/`
  (TensorBoard), `config.yaml` and `trainer-output.log`. A checkpoint holds the adapter
  (about 70 MB) and the optimizer state (about 140 MB).
- **Consent**: a run starts or resumes only while the dataset's narrator has consent to
  voice adaptation recorded on the Narrators page (see [security](security.md#consent)).
- **Stop and resume**: cancelling kills the trainer and frees its GPU memory. Resuming reloads
  weights, optimizer and schedule from the last checkpoint, so up to `save_interval` steps are
  repeated.

Defaults: LoRA rank and alpha 32, on the language model and the diffusion transformer, no
projection layers, learning rate 1e-4, batch 4 with 4 accumulation steps, bf16.

The trainer runs offline. Its dataset caches, which contain dataset text, stay in
`<data>/training-cache/`.

## Using a trained voice

The Speech lab (or `synth --trained <run id> [--trained-step N]`) speaks with any saved
checkpoint, in either engine. Use one seed to compare checkpoints with each other and with the
base model. A voice can only be used with the model revision it was trained on.

## Measured

RTX 5090, Windows, book 14 ebook-aligned dataset (10,777 training clips).

**A 1,000-step run** (batch 2 with 8 accumulation steps, measuring every 100 steps): 35 minutes,
about 1.6 s per step and the rest measuring. Peak reserved 22.7 GiB. Held-out loss went from
1.169 to a best of 1.038 at step 700 and 1.056 at the end; it changed little after step 300.
The export contributed 18.95 h of training clips, with 2.19 h reserved for validation.
In a [three-passage blind comparison](../development/benchmarking.md#first-checkpoint-comparison),
the listener preferred step 750 to step 1000 overall. The training loss alone did not identify
that preference.

**A 6,000-step run on books 1-13** (narration-only, 94,622 training clips, batch 4 with 4
accumulation steps): 107 minutes, median 0.97 s per step, one pass over the data. Held-out
loss reached its lowest point of 0.977 at step 5,000. See
[the Book 14 comparison](../development/benchmarking.md#books-1-13-against-book-14).

**Batch size**, all with an effective batch of 16:

| Micro-batch | Seconds per step | Peak allocated / reserved |
|---|---|---|
| 2 (8 accumulation) | 1.67 | 17.3 / 20.5 GiB |
| 4, no memory limit | 1.60 mean, 1.18 median | 21.1 / 31.6 GiB: spilled into system memory |
| 4, limited to 85% of the card | **0.92** | 27.0 GiB reserved |
| 8 | did not fit | |

The batch 2 and limited batch 4 figures are over 200 steps, and their losses stayed within about
0.01 of each other. PyTorch is now limited to 85% of the card, or what is free less 1 GiB if that
is smaller. 8 loading workers instead of 2 made no difference.

The trainer drops clips longer than `max_batch_tokens` divided by the batch size; NarratorForge
grows that budget with the batch, so nothing is dropped.

Both speech engines loaded a trained adapter and their output changed. The adapter's rank and
alpha must be read from its `lora_config.json`: the official runtime assumes rank 8 otherwise.

## Limits

- Windows only; there is no fetch script for Linux yet.
- One GPU. Full (non-LoRA) fine-tuning is not offered.
- The trainer also writes sample audio into the TensorBoard logs; NarratorForge does not show
  it.


### Checkpoint guidance

Training Studio can save inference guidance for an individual checkpoint and diffusion step
count. Speech Lab and new productions use it for plain trained-voice speech on the official
runtime. Explicit speech request guidance takes precedence. A production snapshots the setting
when prepared. Styled speech, reference-conditioned speech, and designed character previews
use their existing settings. Blind checkpoint checks use the same application settings for both
takes so that a saved preset cannot confound a comparison.
