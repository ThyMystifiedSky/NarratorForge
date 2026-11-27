# Planned designs

**None of this is implemented.** These are intentions to be validated.

## Datasets: remaining work

Ingestion and dataset building exist ([datasets](datasets.md)). Still intended: music, noise
and clipping detection; near-duplicate detection; narrator, character, emotion and performance
labels; Parquet manifests at large scale; incremental updates; a waveform alignment editor.

## Training: remaining work

LoRA training exists ([training](training.md)). Still intended: the first 1,000-step run;
comparing datasets of about 1, 5, 20, 50 and 100+ hours; choosing checkpoints on long passages,
since sentence-level scores can hide skipped words (see
[research](../research/audiobook-pipelines.md)); full fine-tuning.

## Character intelligence (phase 5)

Profiles persist across a series, with aliases, relationships, voice traits, pronunciations,
samples and user corrections. Combine text-based quote attribution (BookNLP or an LLM) with
alignment and acoustic evidence. Speaker diarization cannot separate characters performed by
one narrator. "Unknown" is a valid answer. Compare conditioning strategies before training
per-character adapters.

## Production and quality (phases 6)

A persistent manifest of segments, each resumable. Verify output with ASR for missing,
repeated or invented words; check pacing, loudness and continuity; retry a bounded number of
times, then flag for review. Export WAV, FLAC, MP3 and chaptered M4B with metadata and a
synthetic-audio label.
