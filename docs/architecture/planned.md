# Planned designs

**None of this is implemented.** These are intentions to be validated.

## Datasets: remaining work

Ingestion and dataset building exist ([datasets](datasets.md)). Still intended: music, noise
and clipping detection; near-duplicate detection; narrator, character, emotion and performance
labels; Parquet manifests at large scale; incremental updates; a waveform alignment editor.

## Training (phase 4)

Official VoxCPM2 trainer (`scripts/train_voxcpm_finetune.py` upstream; JSONL manifests of
`audio` and `text`, 16 kHz encoder input, 48 kHz output). Upstream's LoRA example uses rank
32, alpha 32, LM and DiT adapters, no projection adapters, learning rate 1e-4, batch 2 with
8 accumulation steps, which matches the candidate configuration. Checkpoints include
optimizer and scheduler state, so resumption is supported upstream.

Order: 10–50 step smoke test, then about 1,000 steps, each only with the owner's approval.
Compare datasets of about 1, 5, 20, 50 and 100+ hours. Select checkpoints on long passages:
sentence-level scores can hide skipped words (see [research](../research/audiobook-pipelines.md)).

Open: measured training VRAM on this hardware, and whether native Windows training is
practical or Linux is needed.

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
