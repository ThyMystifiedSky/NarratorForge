"""Generates the same held-out passages under several conditions, to be scored by voice_measure.py.

Run with the VoxCPM environment, with the application stopped:

    workers\\voxcpm\\.venv\\Scripts\\python.exe benchmarks\\voice_samples.py \\
        --model <VoxCPM2 folder> --dataset <exported dataset> --out <folder> \\
        --condition base --condition base+ref --condition run1000=<checkpoint folder>

A condition is `name`, optionally `=<checkpoint folder>` for a trained voice, and ends in `+ref`
to condition on a clip of the narrator. Only use `+ref` with a narrator you have the right and
consent to clone; `--i-have-consent` records that.

Passages are narration from the validation chapters. The reference clip comes from the training
chapters. Both are chosen the same way every time.
"""

from __future__ import annotations

import argparse
import json
import os
import random
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path[:0] = [os.path.join(ROOT, "workers", "voxcpm"), os.path.join(ROOT, "workers", "common")]


class Context:
    def progress(self, fraction: float, message: str) -> None:
        pass

    def check_cancelled(self) -> None:
        pass


def read(folder: str, name: str) -> list[dict]:
    with open(os.path.join(folder, name), encoding="utf-8") as lines:
        rows = [json.loads(line) for line in lines]
    for row in rows:
        row["audio"] = os.path.join(folder, row["audio"])
    return rows


def narration(rows: list[dict], shortest: float, longest: float) -> list[dict]:
    return [
        row for row in rows if shortest <= row["duration"] <= longest and not re.search('["“”]', row["text"])
    ]


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--model", required=True)
    parser.add_argument("--dataset", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--condition", action="append", required=True)
    parser.add_argument("--passages", type=int, default=8)
    parser.add_argument("--seeds", type=int, default=2)
    parser.add_argument("--i-have-consent", action="store_true")
    args = parser.parse_args()
    if any(c.endswith("+ref") for c in args.condition) and not args.i_have_consent:
        parser.error("a +ref condition clones the narrator: pass --i-have-consent")

    from nf_voxcpm.engine import Engine

    rng = random.Random(0)
    held_out = narration(read(args.dataset, "validation.jsonl"), 7.0, 12.0)
    step = len(held_out) // args.passages
    passages = [held_out[i * step + step // 2] for i in range(args.passages)]
    others = [row for row in held_out if row not in passages]
    # Real narration of other passages: what "sounds like the narrator" is measured against.
    voice_of_narrator = [row["audio"] for row in rng.sample(others, min(40, len(others)))]
    reference = rng.choice(narration(read(args.dataset, "train.jsonl"), 6.0, 9.0))

    os.makedirs(args.out, exist_ok=True)
    index_path = os.path.join(args.out, "samples.json")
    samples: list[dict] = []
    if os.path.isfile(index_path):
        with open(index_path, encoding="utf-8") as file:
            samples = json.load(file)["samples"]

    engine, loaded = None, object()
    for condition in args.condition:
        name, _, checkpoint = condition.removesuffix("+ref").partition("=")
        use_reference = condition.endswith("+ref")
        label = name + ("+ref" if use_reference else "")
        checkpoint = checkpoint or None
        if engine is None or loaded != checkpoint:
            del engine
            engine = Engine()
            engine.load({"model_dir": args.model, "lora_dir": checkpoint}, Context())
            loaded = checkpoint
        samples = [s for s in samples if s["condition"] != label]
        for number, passage in enumerate(passages):
            for seed in range(1, args.seeds + 1):
                path = os.path.join(os.path.abspath(args.out), f"{label}-p{number + 1}-s{seed}.wav")
                params = {
                    "text": passage["text"],
                    "output_path": path,
                    "cfg_value": 2.0,
                    "inference_timesteps": 10,
                    "seed": seed,
                }
                if use_reference:
                    params["reference_path"] = reference["audio"]
                    params["prompt_text"] = reference["text"]
                engine.synthesize(params, Context())
                samples.append({"condition": label, "passage": number + 1, "seed": seed, "audio": path})
        print(f"{label}: {args.passages * args.seeds} clips", flush=True)
        with open(index_path, "w", encoding="utf-8") as file:
            json.dump(
                {
                    "passages": [{"text": p["text"], "original": p["audio"]} for p in passages],
                    "narrator": voice_of_narrator,
                    "reference": reference["audio"],
                    "samples": samples,
                },
                file,
                indent=1,
            )


if __name__ == "__main__":
    main()
