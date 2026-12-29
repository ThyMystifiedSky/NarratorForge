"""Scores the clips of voice_samples.py against the real narration.

    uv run --no-project --python 3.11 --index https://download.pytorch.org/whl/cpu \\
        --with speechbrain==1.0.3 --with torch==2.8.0+cpu --with torchaudio==2.8.0+cpu \\
        --with librosa==0.11.0 \\
        python benchmarks/voice_measure.py <samples folder> <embedding_model.ckpt>

The checkpoint is `embedding_model.ckpt` of speechbrain/spkrec-ecapa-voxceleb (Apache-2.0),
revision 0f99f2d0ebe89ac095bcc5903c4dd8f72b367286. It is loaded as weights only and the
repository's configuration code is not run.

- similarity: cosine between a clip's speaker embedding and the average of up to 40 other
  clips of the real narrator. The real narration of the same passages gives the baseline.
- pitch: how far the median pitch is from the real narration of the passage, in semitones.
- pitch range: how wide the middle half of voiced pitches is, in semitones.
- length: generated duration over real duration. Below 1 is faster than the narrator.
- pauses: internal gaps of at least 150 ms, measured relative to each clip's peak RMS.
- level: RMS in dBFS between the first and last active frames.

Omit the checkpoint to measure acoustics without speaker embeddings. The condition summaries
go into `measures.json`. `passage-measures.json` pairs each take with its original.

For a character reference audition, run `asr_check.py --voice-samples` first, then pass
`--reference-baseline <current condition>` here. Each passage needs a `name` and every
reference needs takes with matching passage and seed numbers. The audition writes
`reference-choices.json` with a conservative recommendation for each character.

None of these says whether the narration sounds good. Listen too.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import statistics
from dataclasses import asdict, dataclass
from operator import itemgetter
from pathlib import Path

import librosa
import numpy as np

SAMPLE_RATE = 16_000
MIN_PAUSE_SAMPLES = int(0.15 * SAMPLE_RATE)
SPEAKER_CHECKPOINT_SHA256 = "0575cb64845e6b9a10db9bcb74d5ac32b326b8dc90352671d345e2ee3d0126a2"


class Speaker:
    def __init__(self, checkpoint: Path) -> None:
        import torch
        from speechbrain.lobes.features import Fbank
        from speechbrain.lobes.models.ECAPA_TDNN import ECAPA_TDNN

        self.features = Fbank(n_mels=80)
        self.model = ECAPA_TDNN(
            input_size=80,
            channels=[1024, 1024, 1024, 1024, 3072],
            kernel_sizes=[5, 3, 3, 3, 1],
            dilations=[1, 2, 3, 4, 1],
            attention_channels=128,
            lin_neurons=192,
        )
        with checkpoint.open("rb") as weights:
            if hashlib.file_digest(weights, "sha256").hexdigest() != SPEAKER_CHECKPOINT_SHA256:
                raise ValueError("speaker checkpoint does not match the pinned ECAPA-TDNN weight file")
            weights.seek(0)
            self.model.load_state_dict(torch.load(weights, map_location="cpu", weights_only=True))
        self.model.eval()

    def embed(self, audio: np.ndarray) -> np.ndarray:
        import torch

        with torch.no_grad():
            features = self.features(torch.from_numpy(audio).unsqueeze(0))
            features = features - features.mean(dim=1, keepdim=True)
            vector = self.model(features).squeeze().numpy()
        return vector / np.linalg.norm(vector)


def pitch(audio: np.ndarray) -> tuple[float | None, float | None]:
    f0, _, _ = librosa.pyin(audio, fmin=50, fmax=400, sr=SAMPLE_RATE, frame_length=1024)
    voiced = f0[np.isfinite(f0) & (f0 > 0)]
    if not voiced.size:
        return None, None
    low, median, high = np.quantile(voiced, [0.25, 0.5, 0.75])
    return float(median), 12 * math.log2(high / low)


def load(path: str) -> np.ndarray:
    return librosa.load(path, sr=SAMPLE_RATE, mono=True)[0].astype(np.float32)


@dataclass
class ClipMetrics:
    similarity: float | None = None
    pitch_hz: float | None = None
    pitch_range_semitones: float | None = None
    length_seconds: float = 0.0
    level_dbfs: float | None = None
    pauses_seconds: tuple[float, ...] = ()


def measure_clip(audio: np.ndarray, speaker: Speaker | None, centre: np.ndarray | None) -> ClipMetrics:
    if not np.any(audio):
        return ClipMetrics()
    intervals = librosa.effects.split(audio, top_db=40, frame_length=1024, hop_length=160)
    if not intervals.size:
        return ClipMetrics()
    trimmed = audio[intervals[0, 0] : intervals[-1, 1]]
    gaps = intervals[1:, 0] - intervals[:-1, 1]
    rms = math.sqrt(float(np.mean(np.square(trimmed, dtype=np.float64))))
    pitch_hz, pitch_range = pitch(trimmed)
    return ClipMetrics(
        similarity=float(speaker.embed(audio) @ centre)
        if speaker is not None and centre is not None
        else None,
        pitch_hz=pitch_hz,
        pitch_range_semitones=pitch_range,
        length_seconds=len(trimmed) / SAMPLE_RATE,
        level_dbfs=20 * math.log10(rms) if rms > 0 else None,
        pauses_seconds=tuple(float(gap) / SAMPLE_RATE for gap in gaps if gap >= MIN_PAUSE_SAMPLES),
    )


def compare(take: ClipMetrics, original: ClipMetrics) -> dict[str, float | None]:
    return {
        "similarity": take.similarity,
        "semitones": 12 * math.log2(take.pitch_hz / original.pitch_hz)
        if take.pitch_hz is not None and original.pitch_hz is not None
        else None,
        "pitch_range_delta_semitones": take.pitch_range_semitones - original.pitch_range_semitones
        if take.pitch_range_semitones is not None and original.pitch_range_semitones is not None
        else None,
        "length": take.length_seconds / original.length_seconds if original.length_seconds else None,
        "level_delta_db": take.level_dbfs - original.level_dbfs
        if take.level_dbfs is not None and original.level_dbfs is not None
        else None,
        "pause_delta_seconds": sum(take.pauses_seconds) - sum(original.pauses_seconds)
        if take.length_seconds and original.length_seconds
        else None,
    }


def summarize(rows: list[dict[str, float | None]]) -> dict[str, float | int | None]:
    def values(key: str) -> list[float]:
        return [value for row in rows if (value := row[key]) is not None]

    def average(key: str, absolute: bool = False) -> float | None:
        found = values(key)
        return statistics.mean(map(abs, found) if absolute else found) if found else None

    return {
        "similarity": average("similarity"),
        "worst": min(values("similarity"), default=None),
        "pitch_off_semitones": average("semitones", absolute=True),
        "pitch_pairs": len(values("semitones")),
        "pitch_range_off_semitones": average("pitch_range_delta_semitones", absolute=True),
        "length": average("length"),
        "level_off_db": average("level_delta_db", absolute=True),
        "pause_off_seconds": average("pause_delta_seconds", absolute=True),
        "clips": len(rows),
    }


def rank_references(passages: list[dict], takes: list[dict], baseline: str, word_report: dict) -> dict:
    """Prefer a repeatable gain over trading a worse line for a better one."""
    key = itemgetter("passage", "seed")
    word_errors = {(row["condition"], *key(row)): row for row in word_report["samples"]}
    groups: dict[str, dict[str, dict[tuple[int, int], dict]]] = {}
    for take in takes:
        if not (name := passages[take["passage"] - 1].get("name")):
            raise ValueError("each reference audition passage needs its character's name")
        condition = take["condition"]
        group = groups.setdefault(name, {}).setdefault(condition, {})
        take_key = key(take)
        checked = word_errors.get((condition, *take_key))
        if take_key in group or checked is None or checked["audio"] != take["audio"]:
            raise ValueError("each audition take needs one matching word check")
        group[take_key] = take["comparison"]

    choices = {}
    for name, conditions in groups.items():
        if baseline not in conditions:
            raise ValueError(f"{name} has no {baseline!r} reference takes")
        current = conditions[baseline]
        evaluations = {}
        eligible = []
        for condition, candidate in conditions.items():
            if condition == baseline:
                continue
            if candidate.keys() != current.keys() or len({passage for passage, _ in current}) < 2:
                evaluations[condition] = {
                    "kept_current_because": ["need matching takes on at least two lines"]
                }
                continue

            pitch_gains = []
            duration_gains = []
            reasons = set()
            for take_key, old in current.items():
                new = candidate[take_key]
                if (
                    word_errors[(condition, *take_key)]["word_errors"]
                    > word_errors[(baseline, *take_key)]["word_errors"]
                ):
                    reasons.add("more word errors on a line")
                old_pitch, new_pitch = old["semitones"], new["semitones"]
                if old_pitch is not None:
                    if new_pitch is None:
                        reasons.add("pitch comparison missing on a line")
                    else:
                        pitch_gains.append(abs(old_pitch) - abs(new_pitch))
                if old["length"] is None or new["length"] is None:
                    reasons.add("duration comparison missing on a line")
                else:
                    duration_gains.append(abs(old["length"] - 1) - abs(new["length"] - 1))

            # Tolerate measurement noise, but require a noticeable median improvement in
            # at least one dimension and guard against a worse line in either dimension.
            pitch = statistics.median(pitch_gains) if pitch_gains else None
            duration = statistics.median(duration_gains) if duration_gains else None
            if pitch is None or duration is None:
                reasons.add("insufficient pitch or duration evidence")
            else:
                if min(pitch_gains) < -0.75 or pitch < -0.25:
                    reasons.add("pitch farther from the recording")
                if min(duration_gains) < -0.10 or duration < -0.025:
                    reasons.add("duration farther from the recording")
                if pitch < 0.5 and duration < 0.10:
                    reasons.add("no clear improvement across lines")
            evaluations[condition] = {
                "median_pitch_gain_semitones": pitch,
                "median_duration_gain_fraction": duration,
                "kept_current_because": sorted(reasons),
            }
            if not reasons:
                eligible.append((pitch / 0.5 + duration / 0.10, condition))
        choices[name] = {
            "recommended": max(eligible)[1] if eligible else baseline,
            "alternatives": evaluations,
        }
    return choices


def main() -> None:
    parser = argparse.ArgumentParser(description="Compare generated passages with their original recordings.")
    parser.add_argument("folder", type=Path)
    parser.add_argument("checkpoint", nargs="?", type=Path)
    parser.add_argument("--reference-baseline", help="rank character references against this condition")
    args = parser.parse_args()
    index = json.loads((args.folder / "samples.json").read_text(encoding="utf-8"))
    speaker = None
    centre = None
    if args.checkpoint:
        if not index["narrator"]:
            parser.error("speaker similarity needs separate narrator reference clips")
        speaker = Speaker(args.checkpoint)
        centre = np.mean([speaker.embed(load(path)) for path in index["narrator"]], axis=0)
        centre /= np.linalg.norm(centre)

    originals = [measure_clip(load(passage["original"]), speaker, centre) for passage in index["passages"]]
    passages = [
        dict(passage, metrics=asdict(metrics))
        for passage, metrics in zip(index["passages"], originals, strict=True)
    ]
    results: dict[str, list[dict[str, float | None]]] = {}
    takes = []
    for sample in index["samples"]:
        passage = sample["passage"]
        if not 1 <= passage <= len(originals):
            parser.error(f"sample has no original passage {passage}")
        metrics = measure_clip(load(sample["audio"]), speaker, centre)
        delta = compare(metrics, originals[passage - 1])
        results.setdefault(sample["condition"], []).append(delta)
        takes.append(dict(sample, metrics=asdict(metrics), comparison=delta))

    summary = {name: summarize(rows) for name, rows in results.items()}
    baseline = summarize([compare(clip, clip) for clip in originals])
    columns = [
        ("similarity", "similarity"),
        ("worst", "worst"),
        ("pitch_off_semitones", "pitch off (st)"),
        ("pitch_pairs", "pitch pairs"),
        ("pitch_range_off_semitones", "range off (st)"),
        ("length", "length"),
        ("level_off_db", "level off (dB)"),
        ("pause_off_seconds", "pauses off (s)"),
    ]
    print(f"{'condition':<22}" + "".join(f"{title:>16}" for _, title in columns))
    for name, row in [("real narration", baseline), *summary.items()]:
        cells = ["-" if (value := row[key]) is None else f"{value:.3f}" for key, _ in columns]
        print(f"{name:<22}" + "".join(f"{cell:>16}" for cell in cells))

    reports = {"measures.json": summary, "passage-measures.json": {"passages": passages, "samples": takes}}
    if args.reference_baseline:
        word_report = json.loads((args.folder / "word-measures.json").read_text(encoding="utf-8"))
        reports["reference-choices.json"] = rank_references(
            passages, takes, args.reference_baseline, word_report
        )
    for name, report in reports.items():
        (args.folder / name).write_text(
            json.dumps(report, indent=2, allow_nan=False) + "\n", encoding="utf-8"
        )


if __name__ == "__main__":
    main()
