"""Scores the clips of voice_samples.py against the real narration.

    uv run --no-project --python 3.11 --with speechbrain==1.0.3 --with torch==2.5.1 \\
        --with torchaudio==2.5.1 --with librosa --with soundfile --with "numpy<2.2" \\
        python benchmarks/voice_measure.py <samples folder> <embedding_model.ckpt>

The checkpoint is `embedding_model.ckpt` of speechbrain/spkrec-ecapa-voxceleb (Apache-2.0),
revision 0f99f2d0ebe89ac095bcc5903c4dd8f72b367286. It is loaded as weights only and the
repository's configuration code is not run.

- similarity: cosine between a clip's speaker embedding and the average of 40 clips of the real
  narrator. The real narration of the same passages gives the ceiling.
- pitch: how far the median pitch is from the real narration of the passage, in semitones.
- length: generated duration over real duration. Below 1 is faster than the narrator.

None of these says whether the narration sounds good. Listen too.
"""

from __future__ import annotations

import json
import math
import os
import statistics
import sys

import librosa
import numpy as np
import torch
from speechbrain.lobes.features import Fbank
from speechbrain.lobes.models.ECAPA_TDNN import ECAPA_TDNN


class Speaker:
    def __init__(self, checkpoint: str) -> None:
        self.features = Fbank(n_mels=80)
        self.model = ECAPA_TDNN(
            input_size=80,
            channels=[1024, 1024, 1024, 1024, 3072],
            kernel_sizes=[5, 3, 3, 3, 1],
            dilations=[1, 2, 3, 4, 1],
            attention_channels=128,
            lin_neurons=192,
        )
        self.model.load_state_dict(torch.load(checkpoint, map_location="cpu", weights_only=True))
        self.model.eval()

    def embed(self, audio: np.ndarray) -> np.ndarray:
        with torch.no_grad():
            features = self.features(torch.from_numpy(audio).unsqueeze(0))
            features = features - features.mean(dim=1, keepdim=True)
            vector = self.model(features).squeeze().numpy()
        return vector / np.linalg.norm(vector)


def pitch(audio: np.ndarray) -> float:
    f0, voiced, _ = librosa.pyin(audio, fmin=50, fmax=400, sr=16_000, frame_length=1024)
    return float(np.median(f0[voiced]))


def load(path: str) -> np.ndarray:
    return librosa.load(path, sr=16_000, mono=True)[0].astype(np.float32)


def spoken_length(audio: np.ndarray) -> float:
    """Duration without the silence at either end, which differs between a cut and a clip."""
    return len(librosa.effects.trim(audio, top_db=40)[0]) / 16_000


def main() -> None:
    folder, checkpoint = sys.argv[1], sys.argv[2]
    with open(os.path.join(folder, "samples.json"), encoding="utf-8") as file:
        index = json.load(file)
    speaker = Speaker(checkpoint)
    centre = np.mean([speaker.embed(load(path)) for path in index["narrator"]], axis=0)
    centre /= np.linalg.norm(centre)

    originals = []
    for passage in index["passages"]:
        audio = load(passage["original"])
        originals.append(
            {
                "similarity": float(speaker.embed(audio) @ centre),
                "pitch": pitch(audio),
                "length": spoken_length(audio),
            }
        )

    results: dict[str, list[dict[str, float]]] = {}
    for sample in index["samples"]:
        audio = load(sample["audio"])
        real = originals[sample["passage"] - 1]
        results.setdefault(sample["condition"], []).append(
            {
                "similarity": float(speaker.embed(audio) @ centre),
                "semitones": 12 * math.log2(pitch(audio) / real["pitch"]),
                "length": spoken_length(audio) / real["length"],
            }
        )

    mean = statistics.mean
    print(f"{'condition':<22}{'similarity':>11}{'worst':>8}{'pitch off (st)':>16}{'length':>8}")
    print(
        f"{'real narration':<22}{mean(o['similarity'] for o in originals):>11.3f}"
        f"{min(o['similarity'] for o in originals):>8.3f}{0.0:>16.1f}{1.0:>8.2f}"
    )
    summary = {}
    for name, rows in results.items():
        summary[name] = {
            "similarity": mean(r["similarity"] for r in rows),
            "worst": min(r["similarity"] for r in rows),
            # Signed errors would cancel out, so the size of the miss is averaged.
            "pitch_off_semitones": mean(abs(r["semitones"]) for r in rows),
            "length": mean(r["length"] for r in rows),
            "clips": len(rows),
        }
        s = summary[name]
        print(
            f"{name:<22}{s['similarity']:>11.3f}{s['worst']:>8.3f}{s['pitch_off_semitones']:>16.1f}{s['length']:>8.2f}"
        )
    with open(os.path.join(folder, "measures.json"), "w", encoding="utf-8") as file:
        json.dump(summary, file, indent=1)


if __name__ == "__main__":
    main()
