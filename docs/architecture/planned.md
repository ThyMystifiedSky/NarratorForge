# Planned designs

**None of this is implemented.** These are intentions to be validated.

## Ingestion and datasets (phase 3)

- Reference source files in place or copy them; never modify them. Identify by content hash.
- FFprobe for streams and chapters; FFmpeg for decoding. FFmpeg is currently not installed on
  the development machine.
- Pipeline: voice activity and defect detection, transcription (faster-whisper large-v3),
  word timestamps, alignment to the ebook text, review of differences, segmentation at
  sentence boundaries.
- Keep both the book text and what was actually spoken; never force one onto the other.
- Lossless intermediates; no aggressive denoising or normalization.
- Sample record: stable id; series, book, chapter and recording ids; source start and end;
  original, spoken and corrected text; audio artifact; narrator and character ids;
  attribution and alignment confidence; quality metrics; emotion and performance labels;
  dataset version; inclusion state; preprocessing configuration.
- Parquet manifests per dataset version; incremental updates.
- Hold out whole chapters or books for evaluation, never adjacent random clips.
- Skip anything near music or non-speech events unless separation is validated.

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
