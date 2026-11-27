# Datasets

From an imported audiobook and its ebook to training clips. English only for now.

## Steps

1. **Transcribe** (`recording_transcribe`, GPU). Each audio chapter is decoded to 16 kHz and
   transcribed with Faster-Whisper large-v3 with word timestamps. Chapters over 10 minutes are
   split into windows overlapping by 10 s. Finished chapters are stored, so a retry resumes.
2. **Build** (`dataset_build`, CPU).
   - Align the whole book to the whole narration: anchors (runs of words unique on both
     sides, in order), then exact matching between them. Unread front matter and spoken
     credits stay unmatched.
   - Split the book into sentences without changing a character, and time each one.
   - Record every difference. Words the recognizer only divided differently ("sandbar" as
     "sand bar") are not differences, except at the very end of a sentence.
   - Join short sentences into samples of 3 to 15 s, never across audio chapters.
   - Move each cut into a measured pause (FFmpeg `silencedetect`, below -40 dB for 80 ms).
3. **Review** in the Datasets page: listen, include or exclude, correct the text.
4. **Export** (`dataset_export`): `<data>/datasets/<id>/` with `audio/*.flac` (mono, source
   sample rate, no filtering or level changes), `train.jsonl`, `validation.jsonl`
   (`audio`, `text`, `duration`; paths relative to the folder) and `dataset.json` with the
   settings and source hashes.

## Held back, never forced

| Reason | Meaning |
|---|---|
| `low_confidence` | Under 92% of words match |
| `uncertain_boundary` | The first or last word did not match, or there is no pause to cut in |
| `too_short`, `too_long` | Outside 3 to 15 s |

The text used is the book's, or your correction.

## Why cuts use measured pauses

Whisper's word times are approximate. On this project's test audio they ran early by up to
0.6 s at sentence boundaries, and a word sometimes covered the whole pause beside it. Padding
those times left the previous word inside a clip.

## Splits and versions

One audio chapter in ten (or the last, in a short book) is held out whole, chosen the same way
every time. A dataset is a snapshot: later changes to a recording do not alter it. Building
again makes a new dataset.

## Verified

A synthetic three-chapter, 73 s audiobook generated with VoxCPM2: the unread copyright page
was skipped, one deliberately altered sentence was flagged, and all 12 included clips
transcribed back to their text with clean first and last words. One synthetic voice in clean
conditions says little about real recordings.

## Limits

- Not tried on a real audiobook; no music or noise detection, so clips can contain either.
- No duplicate detection between samples, no speaker or character labels, no emotion labels.
- Sample lengths are measured before cuts move, so a clip can be somewhat under 3 s.
- A recognizer homophone ("rowed" heard as "rode") counts as a difference.
- No incremental update of a dataset, no Parquet, no waveform editor for moving cuts.
- Whether the official trainer loads these manifests as written is **not yet verified**.
