"""Generates the same held-out passages under several conditions, to be scored by voice_measure.py.

Run with the VoxCPM environment, with the application stopped:

    workers\\voxcpm\\.venv\\Scripts\\python.exe benchmarks\\voice_samples.py \\
        --model <VoxCPM2 folder> --dataset <exported dataset> --out <folder> \\
        --condition base --condition base+ref --condition run1000=<checkpoint folder>

A condition is `name`, optionally `=<checkpoint folder>` for a trained voice. Append `+ref`
to use the narrator's clip and transcript, or `+ref-only` to use the same audio without
continuation. Both require `--i-have-consent`.

Passages come from the validation chapters. Use `--dialogue` to select standalone quotes and
`--style <condition name>=<description>` to test spoken delivery. The optional reference clip
comes from the training chapters. Pass --guidance and --generation-steps to compare
decoding settings under separately named conditions in the same panel.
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


def parse_condition(condition: str) -> tuple[str, str | None, str]:
    body, _, mode = condition.rpartition("+")
    if mode not in {"ref", "ref-only"}:
        body, mode = condition, ""
    name, _, checkpoint = body.partition("=")
    return name, checkpoint or None, mode


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--model", required=True)
    parser.add_argument("--dataset", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--condition", action="append", required=True)
    parser.add_argument("--guidance", type=float, default=2.0, help="conditioning strength (1 to 5)")
    parser.add_argument("--generation-steps", type=int, default=10, help="diffusion steps per take (4 to 50)")
    parser.add_argument("--dialogue", action="store_true")
    parser.add_argument("--style", action="append", default=[], metavar="NAME=DESCRIPTION")
    parser.add_argument("--passages", type=int, default=8)
    parser.add_argument("--seeds", type=int, default=2)
    parser.add_argument("--i-have-consent", action="store_true")
    args = parser.parse_args()
    conditions = [parse_condition(value) for value in args.condition]
    if not 1 <= args.guidance <= 5 or not 4 <= args.generation_steps <= 50:
        parser.error("guidance must be 1 to 5 and generation steps must be 4 to 50")
    needs_reference = any(mode for _, _, mode in conditions)
    if args.passages < 1 or args.seeds < 1:
        parser.error("passages and seeds must be positive")
    if any(not re.fullmatch(r"[a-zA-Z0-9_-]+", name) for name, _, _ in conditions):
        parser.error("condition names must use letters, numbers, underscores or hyphens")
    names = {name for name, _, _ in conditions}
    styles = {}
    for entry in args.style:
        name, _, description = entry.partition("=")
        description = description.strip()
        if (
            name not in names
            or name in styles
            or not 0 < len(description) <= 200
            or re.search(r"[()\r\n]", description)
        ):
            parser.error("each style needs a distinct condition name and a description without parentheses")
        styles[name] = description
    if needs_reference and not args.i_have_consent:
        parser.error("reference conditions clone the narrator: pass --i-have-consent")

    from nf_voxcpm.engine import Engine

    rng = random.Random(0)
    validation = read(args.dataset, "validation.jsonl")
    narrator = narration(validation, 7.0, 12.0)
    held_out = narrator
    if args.dialogue:
        held_out = [
            row
            for row in validation
            if 5.0 <= row["duration"] <= 12.0 and re.fullmatch(r'"[^"]+"|“[^“”]+”', row["text"].strip())
        ]
    if len(held_out) < args.passages:
        parser.error(f"need at least {args.passages} eligible validation passages")
    step = len(held_out) // args.passages
    passages = [held_out[i * step + step // 2] for i in range(args.passages)]
    others = [row for row in narrator if row not in passages]
    if not others:
        parser.error("need a separate validation clip for the narrator baseline")
    # Real narration of other passages: what "sounds like the narrator" is measured against.
    voice_of_narrator = [row["audio"] for row in rng.sample(others, min(40, len(others)))]
    candidates = narration(read(args.dataset, "train.jsonl"), 6.0, 9.0)
    reference = rng.choice(candidates) if candidates else None
    if reference is None and needs_reference:
        parser.error("reference conditions need an eligible clip in the training split")

    basis = {
        "passages": [{"text": p["text"], "original": p["audio"]} for p in passages],
        "narrator": voice_of_narrator,
        "reference": reference["audio"] if reference is not None else None,
        "seeds": args.seeds,
    }

    os.makedirs(args.out, exist_ok=True)
    index_path = os.path.join(args.out, "samples.json")
    samples: list[dict] = []
    if os.path.isfile(index_path):
        with open(index_path, encoding="utf-8") as file:
            previous = json.load(file)
        samples = previous["samples"]
        previous.setdefault("seeds", max((s["seed"] for s in samples), default=args.seeds))
        if any(previous.get(key) != value for key, value in basis.items()):
            parser.error(
                "existing samples use different passages, references or seeds; choose another output folder"
            )

    engine, loaded = None, object()
    for name, checkpoint, mode in conditions:
        label = f"{name}+{mode}" if mode else name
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
                    "cfg_value": args.guidance,
                    "inference_timesteps": args.generation_steps,
                    "seed": seed,
                }
                if name in styles:
                    params["voice_description"] = styles[name]
                if mode and reference is not None:
                    params["reference_path"] = reference["audio"]
                    if mode == "ref":
                        params["prompt_text"] = reference["text"]
                engine.synthesize(params, Context())
                take = {
                    "condition": label,
                    "passage": number + 1,
                    "seed": seed,
                    "audio": path,
                    "cfg_value": args.guidance,
                    "inference_timesteps": args.generation_steps,
                }
                if name in styles:
                    take["voice_description"] = styles[name]
                samples.append(take)
        print(f"{label}: {args.passages * args.seeds} clips", flush=True)
        with open(index_path, "w", encoding="utf-8") as file:
            json.dump({**basis, "samples": samples}, file, indent=1)


if __name__ == "__main__":
    main()
