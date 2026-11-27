# Getting started

NarratorForge can turn a short passage into speech, and turn your audiobooks and ebooks into a
training dataset. It cannot yet train on that dataset or produce a book.

1. Install ([setup](../development/setup.md)) and start the server:
   `narratorforge serve`, then open <http://127.0.0.1:7878>.
2. **Model manager**: download VoxCPM2 (about 5 GB), and Whisper large-v3 (about 3 GB) so that
   NarratorForge can check what was actually said.
3. **Speech lab**: enter text and generate. Optionally describe a voice, or set a seed. If you
   built [Nano-vLLM](../development/setup.md) you can pick it as the engine: it is about twice as
   fast and uses more VRAM.
4. **Job queue**: watch, cancel or retry work.

## What the labels on a clip mean

- **words checked**: a transcription matched the text. "After 1 retake" means an earlier
  attempt added or lost words and was thrown away.
- **needs review**: no attempt matched; listen to it. The label shows what was heard.
- **not checked**: the reason is shown.

A checked clip can still sound wrong: tone, pacing and pronunciation are not judged.

## Adding your audiobooks

Only add recordings and books you have the rights to use.

1. Either list your folders under `library_roots` in `config.toml` and use **Audiobook
   library** in the web UI, or run `narratorforge import audio <file or folder>` and
   `narratorforge import book <file.epub>` with the server stopped.
2. Link each audiobook to its ebook in the library.

## Building a training dataset

1. In the library, press **Transcribe** on an audiobook. It uses the GPU and takes a while for
   a long book; you can stop and resume.
2. Check the narrator (open the audiobook's row) and link it to its ebook.
3. In **Datasets**, name it, choose audiobooks read by one narrator and build. Without an ebook,
   choose **The transcript** as the text source; it is less accurate.
4. Look through what was held back. Listen, correct text, include or exclude.
5. **Export** writes the clips and manifests to the data directory.

Training on a dataset is not built yet.

## Cloning a voice from a clip (command line)

Only with recordings you have the rights to and the speaker's consent.

```powershell
narratorforge synth --reference clip.wav --transcript "Exact words in the clip." `
  --i-have-consent --text "New words in that voice." --out result.wav
```

The server must be stopped first. This is short-reference conditioning, not the training on
your audiobooks that the project is aiming for.

## If a job waits for GPU memory

Another application is using the GPU. Close it, or wait. NarratorForge does not close other
programs.

## Access from another computer

Set `NARRATORFORGE_API_TOKEN` (24+ characters) and `--bind 0.0.0.0:7878`. There is no TLS, so
use this only on a network you trust or behind a TLS reverse proxy.

## Where files are

`narratorforge doctor` prints the data directory. Generated WAV files are in
`artifacts/audio` inside it.
