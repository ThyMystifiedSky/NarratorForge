"""Throughput of concurrent requests on Nano-vLLM (the official runtime has no batching).

Run with the Nano-vLLM environment, with the NarratorForge server stopped:
    workers\\nanovllm\\.venv\\Scripts\\python.exe benchmarks\\nanovllm_batch.py --model <dir> --output <json>
"""

from __future__ import annotations

import argparse
import asyncio
import json
import os
import subprocess
import time

# Original sentences written for this benchmark, of similar length.
TEXTS = [
    "The orchard had not been pruned in years, and the lowest branches rested in the grass.",
    "She kept the letter in her coat pocket until the paper grew soft at the corners.",
    "Somewhere below the floorboards a pipe knocked twice and then thought better of it.",
    "He counted the coins again, slower this time, and found that one of them was foreign.",
    "By evening the road to the mill had vanished under a skin of brown water.",
    "Nobody remembered who had painted the door green, only that it had once been red.",
    "The clockmaker listened to each movement as though it were telling him its troubles.",
    "From the ridge you could see three villages and the smoke from a fourth.",
]


async def one(server, index: int, timesteps_cfg: float) -> tuple[float, float]:
    started = time.perf_counter()
    first = None
    samples = 0
    async for chunk in server.generate(
        target_text=TEXTS[index % len(TEXTS)], cfg_value=timesteps_cfg, seed=1000 + index
    ):
        first = first if first is not None else time.perf_counter() - started
        samples += len(chunk)
    return samples / 48_000, first or 0.0


async def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--model", required=True)
    parser.add_argument("--output", required=True)
    parser.add_argument("--concurrency", type=int, nargs="+", default=[1, 2, 4, 8, 16])
    parser.add_argument("--vram-mib", type=int, default=12288)
    args = parser.parse_args()

    import torch
    from nanovllm_voxcpm import VoxCPM

    def used() -> int:
        query = ["nvidia-smi", "-i", "0", "--query-gpu=memory.used", "--format=csv,noheader,nounits"]
        return int(subprocess.check_output(query, text=True).strip())

    before = used()
    total = torch.cuda.get_device_properties(0).total_memory / 2**20

    started = time.perf_counter()
    server = VoxCPM.from_pretrained(
        model=args.model,
        inference_timesteps=10,
        max_num_seqs=max(args.concurrency),
        max_model_len=4096,
        gpu_memory_utilization=min(0.9, args.vram_mib / total),
        devices=[0],
    )
    await server.wait_for_ready()
    report = {"load_seconds": time.perf_counter() - started, "device_used_before_mib": before, "levels": []}
    try:
        await one(server, 0, 2.0)  # warm-up
        for level in args.concurrency:
            started = time.perf_counter()
            results = await asyncio.gather(*(one(server, i, 2.0) for i in range(level)))
            wall = time.perf_counter() - started
            audio = sum(r[0] for r in results)
            report["levels"].append(
                {
                    "concurrency": level,
                    "audio_seconds": round(audio, 2),
                    "wall_seconds": round(wall, 2),
                    "real_time_factor": round(wall / audio, 3),
                    "audio_seconds_per_second": round(audio / wall, 2),
                    "mean_first_audio_seconds": round(sum(r[1] for r in results) / level, 3),
                    "device_used_mib": used(),
                }
            )
            print(report["levels"][-1])
    finally:
        await server.stop()
    os.makedirs(os.path.dirname(os.path.abspath(args.output)), exist_ok=True)
    with open(args.output, "w", encoding="utf-8") as file:
        json.dump(report, file, indent=2)


if __name__ == "__main__":
    asyncio.run(main())
