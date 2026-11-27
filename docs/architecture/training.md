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
- **Stop and resume**: cancelling kills the trainer and frees its GPU memory. Resuming reloads
  weights, optimizer and schedule from the last checkpoint, so up to `save_interval` steps are
  repeated.

Defaults: LoRA rank and alpha 32, on the language model and the diffusion transformer, no
projection layers, learning rate 1e-4, batch 2 with 8 accumulation steps, bf16.

The trainer runs offline. Its dataset caches, which contain dataset text, stay in
`<data>/training-cache/`.

## Using a trained voice

The Speech lab (or `synth --trained <run id> [--trained-step N]`) speaks with any saved
checkpoint, in either engine. Use one seed to compare checkpoints with each other and with the
base model. A voice can only be used with the model revision it was trained on.

## Measured

RTX 5090, Windows, book 14 dataset (9,853 training clips), desktop otherwise idle:

| | |
|---|---|
| Peak memory reserved by PyTorch | 19.0 to 19.3 GiB |
| Whole card, including about 5.6 GiB of other programs | about 25.4 GiB |
| Time per step (16 clips) | about 1.6 s |
| Start-up before the first step | about 30 to 60 s |

So 1,000 steps should take around half an hour. **No run longer than 40 steps has been made**,
so nothing is known about voice quality. Over 40 steps the held-out loss went from 1.145 to
1.106, which is too little to mean anything.

Both speech engines loaded a trained adapter and their output changed. The adapter's rank and
alpha must be read from its `lora_config.json`: the official runtime assumes rank 8 otherwise.

## Limits

- Windows only; there is no fetch script for Linux yet.
- One GPU. Full (non-LoRA) fine-tuning is not offered.
- The trainer also writes sample audio into the TensorBoard logs; NarratorForge does not show
  it.
