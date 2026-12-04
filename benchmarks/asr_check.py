"""Transcribes generated audio with Whisper and reports word error rate against the input text.

An objective check for skipped, repeated or invented words. It says nothing about how natural
the narration sounds. Run with the official VoxCPM environment (it has transformers):

    workers\\voxcpm\\.venv\\Scripts\\python.exe benchmarks\\asr_check.py report.json [report.json ...]

Reads reports written by `narratorforge bench`; audio is found in the data directory.
Downloads openai/whisper-large-v3-turbo into the Hugging Face cache on first use.

For a voice_samples.py comparison, use the transcription environment and the app's
downloaded Faster-Whisper model directory:

    workers\\transcription\\.venv\\Scripts\\python.exe benchmarks\\asr_check.py \\
        --voice-samples <samples folder> --whisper-model <model dir>
"""

from __future__ import annotations

import argparse
import difflib
import json
import os
import re
import sys
import unicodedata
from pathlib import Path
from types import SimpleNamespace

MODEL = "openai/whisper-large-v3-turbo"


def words(text: str) -> list[str]:
    text = unicodedata.normalize("NFKC", text).casefold().replace("’", "'").replace("‘", "'")
    return re.findall(r"[^\W_]+(?:'[^\W_]+)*", text)


def word_errors(reference: list[str], heard: list[str]) -> int:
    previous = list(range(len(heard) + 1))
    for i, expected in enumerate(reference, 1):
        current = [i]
        for j, got in enumerate(heard, 1):
            current.append(min(previous[j] + 1, current[j - 1] + 1, previous[j - 1] + (expected != got)))
        previous = current
    return previous[-1]


WordEdit = tuple[int, int, tuple[str, ...]]


def word_edits(reference: list[str], heard: list[str]) -> list[WordEdit]:
    matcher = difflib.SequenceMatcher(a=reference, b=heard, autojunk=False)
    return [(i1, i2, tuple(heard[j1:j2])) for tag, i1, i2, j1, j2 in matcher.get_opcodes() if tag != "equal"]


def describe_edit(reference: list[str], edit: WordEdit) -> str:
    start, end, heard = edit
    return f"{' '.join(reference[start:end]) or '(nothing)'} -> {' '.join(heard) or '(nothing)'}"


def differences(reference: list[str], heard: list[str]) -> list[str]:
    return [describe_edit(reference, edit) for edit in word_edits(reference, heard)]


def shared_differences(reference: list[str], original: str, generated: str) -> list[str]:
    original_edits = set(word_edits(reference, words(original)))
    return [
        describe_edit(reference, edit)
        for edit in word_edits(reference, words(generated))
        if edit in original_edits
    ]


def check_voice_samples(folder: Path, model: Path, output: Path) -> None:
    from nf_transcription.engine import Engine

    index = json.loads((folder / "samples.json").read_text(encoding="utf-8"))
    passages = index["passages"]
    takes = index["samples"]
    references = [words(passage["text"]) for passage in passages]
    if not takes or not passages or any(not reference for reference in references):
        raise ValueError("the comparison needs generated takes and passages with reference words")
    if any(not 1 <= take["passage"] <= len(passages) for take in takes):
        raise ValueError("a generated take points to an unknown original passage")

    context = SimpleNamespace(progress=lambda *_: None, check_cancelled=lambda: None)
    engine = Engine()
    engine.load({"model_dir": str(model)}, context)

    def score(path: str, number: int) -> dict:
        transcript = engine.transcribe({"audio_path": path, "language": "en"}, context)["text"]
        reference = references[number - 1]
        heard = words(transcript)
        return {
            "passage": number,
            "heard": transcript,
            "reference_words": len(reference),
            "word_errors": word_errors(reference, heard),
            "differences": differences(reference, heard),
        }

    original_scores = [score(passage["original"], n) for n, passage in enumerate(passages, 1)]
    take_scores = []
    by_condition: dict[str, list[dict]] = {}
    for take in takes:
        n = take["passage"]
        row = {**take, **score(take["audio"], n)}
        row["same_differences_as_original"] = shared_differences(
            references[n - 1], original_scores[n - 1]["heard"], row["heard"]
        )
        take_scores.append(row)
        by_condition.setdefault(take["condition"], []).append(row)

    def summarize(rows: list[dict]) -> dict:
        expected = sum(row["reference_words"] for row in rows)
        errors = sum(row["word_errors"] for row in rows)
        return {
            "clips": len(rows),
            "reference_words": expected,
            "word_errors": errors,
            "word_error_rate": errors / expected,
        }

    result = {
        "model": model.name,
        "original": summarize(original_scores),
        "conditions": {name: summarize(rows) for name, rows in by_condition.items()},
        "original_passages": original_scores,
        "samples": take_scores,
    }
    output.write_text(json.dumps(result, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(json.dumps({"original": result["original"], **result["conditions"]}, indent=2))


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("reports", nargs="*")
    parser.add_argument(
        "--data-dir", default=os.path.join(os.environ.get("LOCALAPPDATA", ""), "NarratorForge", "data")
    )
    parser.add_argument("--output")
    parser.add_argument("--voice-samples", type=Path)
    parser.add_argument("--whisper-model", type=Path)
    args = parser.parse_args()
    if args.voice_samples:
        if args.reports or args.whisper_model is None:
            parser.error("--voice-samples requires --whisper-model and takes no bench reports")
        output = Path(args.output) if args.output else args.voice_samples / "word-measures.json"
        check_voice_samples(args.voice_samples, args.whisper_model, output)
        return
    if not args.reports or args.whisper_model:
        parser.error("provide bench reports, or use --voice-samples with --whisper-model")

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
