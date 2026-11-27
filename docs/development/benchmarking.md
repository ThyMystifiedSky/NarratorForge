# Benchmarking

```powershell
.\target\release\narratorforge.exe bench --passes 3 --output benchmarks/results/latest.json
```

Runs three original prompts through the real job pipeline. The first request is a cold start
and is excluded from the warm figures. Close other GPU applications first. The server must be
stopped (one process per data directory).

## Results: RTX 5090, low background load

Raw data: `benchmarks/results/2026-11-26-rtx5090-low-load.json`. 10 diffusion steps, CFG 2.0,
BF16, unquantized, no `torch.compile`, native Windows, release build. The desktop held about
5 GB of VRAM and the GPU was 2% busy before the run.

| Measure | Value |
|---|---|
| Requests completed | 9 of 9, no retries |
| Cold model load | 11.9 s |
| Warm real-time factor, aggregate | **0.95** (8 requests, 103.8 s of audio in 99.1 s) |
| Warm real-time factor, range | 0.93 to 0.98 |
| Peak torch allocated / reserved | 5.9 GB / 6.6 GB |
| Whole-device VRAM, before to peak | 5.0 GB to 12.1 GB |
| Peak GPU utilization sampled | 37 to 43% |

| Prompt | Audio | Generation, pass 1 / 2 / 3 |
|---|---|---|
| short | 3.2 s | 4.9 (cold) / 3.1 / 3.0 s |
| medium | 9.9 s | 9.4 / 9.4 / 9.5 s |
| long | 22.6 s | 21.8 / 21.5 / 21.3 s |

Upstream reports about 0.3 on an RTX 4090; we are about three times slower. The low GPU
utilization **suggests** the per-step Python loop is the limit rather than the GPU, which
`torch.compile` or Nano-vLLM would address. That has not been profiled or tested.

## For comparison: GPU shared with a game

`benchmarks/results/2026-11-26-rtx5090-shared-gpu.json` (debug build). A game held about 15 GB
and 60 to 95% of the GPU: warm real-time factor 2.87 (1.47 to 4.05), 6 of 6 completed, cold
load 20.6 s. Expect roughly this if you generate while gaming.

## Still to measure

`torch.compile`; Nano-vLLM; stability over hundreds of requests; batching; training and
transcription throughput.
