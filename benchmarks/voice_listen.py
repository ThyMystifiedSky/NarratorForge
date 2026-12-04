"""Build blind, level-matched Original / A / B comparisons from voice_samples.py output.

Run in the VoxCPM environment. The output folder keeps the answer key separately.
"""

from __future__ import annotations

import argparse
import json
import math
import secrets
from pathlib import Path

import numpy as np
import soundfile as sf
from scipy.signal import resample_poly

SAMPLE_RATE = 48_000
GAP_SECONDS = 1.7


def unit_level(path: str) -> np.ndarray:
    audio, source_rate = sf.read(path, always_2d=True)
    audio = audio.mean(axis=1)
    if source_rate != SAMPLE_RATE:
        common = math.gcd(source_rate, SAMPLE_RATE)
        audio = resample_poly(audio, SAMPLE_RATE // common, source_rate // common)

    frame_size = SAMPLE_RATE // 100
    if len(audio) < frame_size or not np.isfinite(audio).all():
        raise ValueError(f"invalid listening clip: {path}")
    fade = np.linspace(0, 1, round(0.008 * SAMPLE_RATE))
    audio[: len(fade)] *= fade
    audio[-len(fade) :] *= fade[::-1]
    frames = audio[: len(audio) // frame_size * frame_size].reshape(-1, frame_size)
    energy = np.mean(frames**2, axis=1)
    peak = energy.max()
    if peak == 0:
        raise ValueError(f"silent listening clip: {path}")
    active = np.flatnonzero(energy >= peak * 1e-4)
    rms = np.sqrt(np.mean(energy[active[0] : active[-1] + 1]))
    return audio / rms


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("samples", type=Path, help="folder containing samples.json")
    parser.add_argument("first", help="one condition name")
    parser.add_argument("second", help="other condition name")
    parser.add_argument("--out", type=Path, required=True, help="new output folder")
    parser.add_argument("--seed", type=int, default=1)
    args = parser.parse_args()
    if args.first == args.second:
        parser.error("choose two different conditions")

    index = json.loads((args.samples / "samples.json").read_text(encoding="utf-8"))
    order = sorted((args.first, args.second))
    if secrets.randbelow(2):
        order.reverse()
    selected = {
        (take["condition"], take["passage"]): take["audio"]
        for take in index["samples"]
        if take["seed"] == args.seed and take["condition"] in order
    }
    passages = index["passages"]
    if not passages or any((name, n) not in selected for n in range(1, len(passages) + 1) for name in order):
        parser.error("both conditions need a take at the chosen seed for every passage")

    args.out.mkdir(parents=True)
    silence = np.zeros(round(GAP_SECONDS * SAMPLE_RATE))
    for n, passage in enumerate(passages, 1):
        original, a, b = [
            unit_level(path) for path in (passage["original"], *(selected[k, n] for k in order))
        ]
        # A common gain target keeps A and B comparable without clipping any of the three.
        peak = max(np.max(np.abs(clip)) for clip in (original, a, b))
        target = min(10 ** (-22 / 20), 0.88 / peak)
        comparison = np.concatenate([original * target, silence, a * target, silence, b * target])
        sf.write(args.out / f"passage-{n:02d}.wav", comparison, SAMPLE_RATE, subtype="PCM_16")
        sf.write(args.out / f"original-{n:02d}.wav", original * target, SAMPLE_RATE, subtype="PCM_16")
        a_start = len(original) / SAMPLE_RATE + GAP_SECONDS
        b_start = a_start + len(a) / SAMPLE_RATE + GAP_SECONDS
        print(f"Passage {n}: A starts at {a_start:.1f}s, B starts at {b_start:.1f}s")

    key = dict(zip(("A", "B"), order, strict=True))
    (args.out / "answer-key.json").write_text(json.dumps(key, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
