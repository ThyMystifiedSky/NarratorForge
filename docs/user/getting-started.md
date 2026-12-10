# Getting started

NarratorForge can turn a short passage into speech, turn your audiobooks and ebooks into a
training dataset, train a voice on it, and turn an ebook into a chaptered audiobook.

1. Install the tools ([setup](../development/setup.md)), then on Windows double-click
   **Start NarratorForge.cmd**. It builds what changed, installs the model environments the
   first time, and opens <http://127.0.0.1:7878>. Closing its window stops NarratorForge.
   (By hand: `narratorforge serve`.) Or double-click **Start NarratorForge Desktop.cmd** for
   the same thing in its own window: it shows the NarratorForge already running, or runs
   one inside the window. To use a server elsewhere, right-click its icon in the
   notification area and choose **Choose where it runs**.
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

In **Audiobook library**:

1. **Add folder** and pick where your audiobooks and ebooks are.
2. Open the folder, select the files and import them. A folder of tracks that make up one book
   has its own **As one book** button.
3. If books have no narrator in their tags, set it for all of them at once.
4. Link ebooks. Ones whose titles plainly match are offered together; check the list first.

Each audiobook shows what it needs next.

## Building a training dataset

1. Press **Transcribe**, or **Transcribe all**. It uses the GPU: roughly one hour for every
   twenty hours of narration on an RTX 5090. Books are done one after another, and finished
   chapters are kept if you cancel.
2. Follow **Build dataset** on a book, name the dataset and choose books read by one narrator.
   Without an ebook, choose **The transcript** as the text source; it is less accurate.
3. Look through what was held back. Listen, correct text, include or exclude.
4. **Export** writes the clips and manifests to the data directory.

## Training a voice

1. In **Narrators**, open the narrator and record their consent to voice adaptation: who gave
   it, when, what it covers and where you keep it in writing. Training is refused without it.
2. In **Training studio**, choose an exported dataset, name the run and set the steps. Try 50
   first. 1,000 steps take about half an hour on an RTX 5090 and use the whole GPU, so close
   games first; speech and transcription wait until training ends.
3. Watch the loss, **Stop** whenever you like, and **Resume** later from the last checkpoint.
4. In **Speech lab**, pick a checkpoint under **Trained voice**. Generate the same sentence
   with the same seed with and without it, and compare by ear.

## Producing an audiobook

1. Import the ebook, then open **Production studio**.
2. Choose the ebook and untick sections you do not want read, such as the copyright page.
3. Choose a voice. A trained voice or a reference clip keeps it steadier from passage to
   passage.
4. **Prepare audiobook**, then **Generate**. A whole book takes many hours of GPU time; Stop
   and Continue whenever you like.
5. Filter by **needs review** or **failed**, listen, rewrite or redo.
6. Export M4B, MP3 or FLAC and download it.

Try a single short section before committing to a whole book.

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

## The desktop window

- Closing the window while work is queued or running keeps the work going. Bring the
  window back from the notification-area icon.
- **Quit** on that icon stops NarratorForge, and asks first if anything is running.
  Generation and training can be resumed later from where they stopped.
- **Add folder** in the library opens the system's folder dialog.
- Notifications tell you when generation, an export, training, a dataset or a
  transcription finishes or fails.
- The desktop app reads the same `NARRATORFORGE_*` variables as `narratorforge serve`. Its
  own log is `desktop.log` in `%LOCALAPPDATA%\dev.narratorforge.desktop\logs`.

## Where files are

`narratorforge doctor` prints the data directory. Generated WAV files are in
`artifacts/audio` inside it.
