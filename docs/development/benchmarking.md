# Benchmarking

```powershell
.\target\release\narratorforge.exe bench --provider voxcpm2-native   --passes 5
.\target\release\narratorforge.exe bench --provider voxcpm2-nanovllm --passes 40 --vary-seed
```

Three original prompts go through the real job pipeline. The first request is a cold start and
is excluded from warm figures. Close other GPU applications first and stop the server.

Other checks:

```powershell
workers\nanovllm\.venv\Scripts\python.exe benchmarks\nanovllm_batch.py --model <dir> --output <json>
workers\voxcpm\.venv\Scripts\python.exe   benchmarks\asr_check.py <bench report>.json ...
workers\voxcpm\.venv\Scripts\python.exe   benchmarks\lora_compat.py make --model <dir> --work <dir>
workers\nanovllm\.venv\Scripts\python.exe benchmarks\lora_compat.py nano --model <dir> --work <dir>
```

All results below: RTX 5090, native Windows, 10 diffusion steps, CFG 2.0, unquantized, desktop
using about 5.6 GB of VRAM and otherwise idle. Raw data is in `benchmarks/results/`.

## Single requests

`2026-11-26-rtx5090-{native,nanovllm}.json`, 15 requests each.

| | Official | Nano-vLLM |
|---|---|---|
| Real-time factor, warm | 0.96 | **0.51** |
| Time to first audio, warm | whole clip | 0.09 s |
| Cold load | 12 s | 14 s (34 s the first ever time) |
| Device VRAM added | about 7.2 GB | about 11.5 GB |
| Peak GPU utilization sampled | 37 to 44% | 26 to 28% |

Upstream quotes about 0.3 and 0.13 for these on an RTX 4090. We have reproduced neither.
`torch.compile` is unavailable to the official runtime here (no Triton) and Nano-vLLM disables
TorchDynamo on Windows. Low utilization suggests per-step Python overhead dominates; that has
not been profiled.

## Concurrent requests (Nano-vLLM only)

`2026-11-26-rtx5090-nanovllm-batch.json`, short sentences, one measurement per level. Two runs
are shown because throughput at higher levels varied.

| Concurrent | Audio seconds per second, run 1 / run 2 |
|---|---|
| 1 | 1.6 / 1.6 |
| 2 | 3.7 / 2.7 |
| 4 | 6.8 / 5.6 |
| 8 | 13.1 / 10.6 |
| 16 | 26.4 / 20.8 |

Run 1 used PyPI 2.0.5 and its raw file was overwritten; run 2, on the pinned commit, is saved. First audio stayed near 0.1 s and device memory
barely changed. **NarratorForge does not batch yet**, so the application gets the single-request
figure.

## Long sessions

`2026-11-27-stability-{nanovllm,native}.json`, a different seed per request.

| | Official | Nano-vLLM |
|---|---|---|
| Requests, failures, retries | 60, 0, 0 | 120, 0, 0 |
| Audio generated | 12 min | 24 min |
| Real-time factor, mean (range) | 0.91 (0.88 to 0.99) | 0.48 (0.46 to 0.59) |
| First quarter vs last quarter | 0.909 / 0.908 | 0.487 / 0.489 |
| Memory | allocated flat at 5.4 to 6.0 GB; torch's reserved cache stepped from 5.5 to 7.5 GB and stopped growing after request 39 | flat |

These are 12 to 13 minute sessions, not hours.

## Accuracy of the words

`2026-11-27-asr-stability.json`: every clip transcribed with Whisper large-v3-turbo.

| | Official | Nano-vLLM |
|---|---|---|
| Clips | 60 | 120 |
| Word error rate, as transcribed | 1.6% | 0.65% |
| Clips with 3 or more wrong words | **2** (sentence spoken twice) | **2** (invented words appended) |

All four defects are in the shortest prompt (11 words): 2 of 20 official and 2 of 40 Nano-vLLM
clips of it. Most remaining differences are transcription conventions ("seventeenth" written
"17th", "wood" heard as "woods", an invented name). With this sample size the two engines
cannot be ranked. Narration quality, voice and pacing were not assessed.

**Consequence:** generated speech needs automatic verification and regeneration before it can
be used for a book, whichever engine produces it. Neither engine's built-in checks caught these.

## The word check in use

Replaying the four defective requests from above with checking on reproduced each defect
exactly, rejected it, and passed on the first retake.

A further 45 checked requests with new seeds (30 Nano-vLLM, 15 official, `bench --verify`):
all ended as passed, 2 needed one retake, and both rejected takes were real defects (a doubled
sentence, appended words). No correct take was rejected in this sample, including a passage
with an unfamiliar name and an ordinal number.

Checking added about 0.07 to 0.09 s per second of audio (retakes included). The transcriber
adds about 4.3 GB of VRAM. Device memory peaked at 19.9 GB with Nano-vLLM and 17.7 GB with
the official runtime, desktop included.

## LoRA checkpoint format

A checkpoint written exactly as the official trainer writes it (rank 32, LM and DiT, 384
tensors, small random values):

- Official runtime: all tensors loaded; reloading reproduced the adapted audio bit for bit.
- Nano-vLLM: all 384 tensors mapped to 192 adapters; applying it changed the output by far more
  than the run-to-run difference.

This shows format compatibility only. It does not show the engines apply an adapter
identically, and no trained adapter has been tested. NarratorForge does not expose LoRA yet.

## Earlier measurement with the GPU shared with a game

Official runtime: real-time factor 2.87 (`2026-11-26-rtx5090-shared-gpu.json`).

## Still to measure

Hour-scale sessions, long passages, batched accuracy, profiling, training and transcription
throughput.
