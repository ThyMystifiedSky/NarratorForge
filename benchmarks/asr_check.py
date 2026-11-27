"""Transcribes generated audio with Whisper and reports word error rate against the input text.

An objective check for skipped, repeated or invented words. It says nothing about how natural
the narration sounds. Run with the official VoxCPM environment (it has transformers):

    workers\\voxcpm\\.venv\\Scripts\\python.exe benchmarks\\asr_check.py report.json [report.json ...]

Reads reports written by `narratorforge bench`; audio is found in the data directory.
Downloads openai/whisper-large-v3-turbo into the Hugging Face cache on first use.
"""

from __future__ import annotations

import argparse
import difflib
import json
import os
import re
import sys

MODEL = "openai/whisper-large-v3-turbo"


def words(text: str) -> list[str]:
    return re.sub(r"[^a-z0-9' ]+", " ", text.lower()).split()


def word_errors(reference: list[str], heard: list[str]) -> int:
    previous = list(range(len(heard) + 1))
    for i, expected in enumerate(reference, 1):
        current = [i]
        for j, got in enumerate(heard, 1):
            current.append(min(previous[j] + 1, current[j - 1] + 1, previous[j - 1] + (expected != got)))
        previous = current
    return previous[-1]


def differences(reference: list[str], heard: list[str]) -> list[str]:
    matcher = difflib.SequenceMatcher(a=reference, b=heard, autojunk=False)
    return [
        f"{' '.join(reference[i1:i2]) or '(nothing)'} -> {' '.join(heard[j1:j2]) or '(nothing)'}"
        for tag, i1, i2, j1, j2 in matcher.get_opcodes()
        if tag != "equal"
    ]


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("reports", nargs="+")
    parser.add_argument(
        "--data-dir", default=os.path.join(os.environ.get("LOCALAPPDATA", ""), "NarratorForge", "data")
    )
    parser.add_argument("--output")
    args = parser.parse_args()

    import sqlite3

    import librosa
    import torch
    from transformers import WhisperForConditionalGeneration, WhisperProcessor

    database = sqlite3.connect(f"file:{os.path.join(args.data_dir, 'narratorforge.db')}?mode=ro", uri=True)
    # The transformers pipeline is avoided: it imports torchcodec, which needs FFmpeg.
    processor = WhisperProcessor.from_pretrained(MODEL)
    model = WhisperForConditionalGeneration.from_pretrained(MODEL, dtype=torch.float16).to("cuda").eval()

    def transcribe(audio) -> str:
        if len(audio) > 30 * 16_000:
            raise ValueError("clips longer than 30 s need chunking, which this check does not do")
        features = processor(audio, sampling_rate=16_000, return_tensors="pt").input_features
        tokens = model.generate(features.to("cuda", torch.float16), language="english", task="transcribe")
        return processor.batch_decode(tokens, skip_special_tokens=True)[0]

    summary = {}
    for path in args.reports:
        with open(path, encoding="utf-8") as file:
            report = json.load(file)
        errors = total = 0
        flagged = []
        clips = 0
        for run in report["runs"]:
            row = database.execute(
                "SELECT audio_path, request FROM generations WHERE id = ?", (run["generation_id"],)
            ).fetchone()
            if row is None:
                print(f"missing generation {run['generation_id']}", file=sys.stderr)
                continue
            audio, _ = librosa.load(os.path.join(args.data_dir, "artifacts", row[0]), sr=16_000, mono=True)
            reference = words(json.loads(row[1])["text"])
            heard = words(transcribe(audio))
            wrong = word_errors(reference, heard)
            errors += wrong
            total += len(reference)
            clips += 1
            if wrong:
                flagged.append(
                    {
                        "generation_id": run["generation_id"],
                        "prompt": run.get("prompt"),
                        "word_errors": wrong,
                        "extra_words": len(heard) - len(reference),
                        "differences": differences(reference, heard),
                    }
                )
        summary[os.path.basename(path)] = {
            "provider": report.get("provider"),
            "clips": clips,
            "reference_words": total,
            "word_errors": errors,
            "word_error_rate": round(errors / max(total, 1), 4),
            "clips_with_any_difference": len(flagged),
            # Several wrong, added or dropped words: very unlikely to be a transcription spelling.
            "clips_with_3_or_more_word_errors": sum(c["word_errors"] >= 3 for c in flagged),
            "flagged": flagged,
        }
    result = {"model": MODEL, "reports": summary}
    print(json.dumps(result, indent=2))
    if args.output:
        with open(args.output, "w", encoding="utf-8") as file:
            json.dump(result, file, indent=2)


if __name__ == "__main__":
    main()
