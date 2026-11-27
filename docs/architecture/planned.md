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

## Production and quality: remaining work

Chaptered production and export exist ([production](production.md)). Still intended: cover art
and series metadata, a pronunciation dictionary, continuity between passages, pacing and
loudness measurements, audio noise and discontinuity checks, side-by-side comparisons and a
quality review screen.
