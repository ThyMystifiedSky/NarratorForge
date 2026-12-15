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

The **Dashboard** lists the steps from a fresh install to a finished audiobook and ticks off
the ones done. Once you have audiobooks, it shows what each one needs next, with a link.
The menu groups pages by task: books, making an audiobook, training a voice, and tools.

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
4. Click **Generate audiobook** to queue the render and a chaptered M4B export. Choose
   **Prepare only** if you want to preview voices before you render. A whole book can take
   many hours of GPU time. **Pause** finishes the current passage before freeing the GPU,
   and **Resume** picks up from there.
5. Open **Quality review** and select the production. On **Flagged passages**, **Fix
   automatically** uses the GPU to recheck flagged passages and generate new takes where
   needed. Listen to the remaining passages and choose **Keep**, **Redo** or **Edit text**.
6. Fix names the voice says wrong; see [Fixing a mispronounced name](#fixing-a-mispronounced-name).
7. Wait for **Job queue** to show the export has succeeded after your last changes.
   Download the latest M4B from the production, or choose MP3 or FLAC for separate chapter
   files. Listen to a few chapter transitions and pronunciation fixes in the exported file.

Try a single short section before committing to a whole book.

## Fixing a mispronounced name

The word check confirms that the voice said the passage's words. It cannot hear whether a name
sounds right, so names need your ears. Under **Quality review**:

1. **Names and pronunciation** lists the book's names, most frequent first. Press the
   speaker to hear one in a passage.
2. If the voice says one wrong, type how it should sound and **Save respellings**. Spell
   it the way an English reader would say it: *Ez-meera* for "ez-MEER-uh", *Tar-vell* for
   "tar-VELL". Every passage with the name is generated again.
   When it is done, press the ear beside the name.
3. **Check a word** first plays the narrator saying the name, when a dataset built from
   their audiobooks contains it. Use that to judge the takes and to choose a respelling.
   It then listens to every passage that says the name. The recognizer is not told
   the name, so a reading that sounds wrong is usually spelled differently. Readings are
   grouped, such as "Esmira" (93) and "Ezmyra" (12). Press **Hear 5** on each group. Tick
   the groups that sound right. The book's spelling and the respelling start ticked.
4. Press **Play all in a row** to hear just the name, with a moment either side, in every
   passage. Press **W** when one sounds wrong and **G** when it sounds good. Your mark
   overrides the group.
5. Press **New takes** and choose the number of rounds. Each round regenerates every passage
   that still sounds wrong, then checks them again. From the second round, a passage
   that starts with the name begins with a short pause, because voices often clip the first
   sound. The audiobook is exported again afterwards.
6. Listen to the new takes the same way. A new take clears your earlier mark, so its
   reading counts again. Repeat until nothing sounds wrong.

If most passages still sound wrong after a respelling, try another respelling before asking
for more rounds. Changing the spelling usually helps more than repeated takes.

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

## Using another computer's GPU

NarratorForge can keep the library on one computer and do the voice work on another
computer's graphics card. For example, a server on an Unraid box can use the gaming PC.
The computer with the graphics card is called a **GPU node**.

1. On the server, open **Hardware**. Under **GPU nodes**, type a name for the computer,
   such as Gaming PC, and choose **Add**. Copy the token it shows. It is shown only once.
2. On the gaming PC, which needs NarratorForge set up with its models downloaded:
   - **Desktop app:** open the notification-area icon's menu and choose **Choose where it runs
     or lend this GPU**. Under **Lend this GPU to a server**, enter the server's address
     (such as `tower.local:7878`) and paste the token.
   - **Or a terminal:** set `NARRATORFORGE_NODE_TOKEN` to the token and run
     `narratorforge node --hub http://tower.local:7878`.
3. The node shows as connected on the server's Hardware page, with its GPU and free memory.
   Speech, transcription and training now run there. **Settings → Where GPU work runs**
   can keep work on the server instead, or use only one named node.

The gaming PC connects to the server, so it needs no open port. Both must run the same
NarratorForge version. Recordings, datasets and voices are copied to the node the first time
they are needed. Generated audio and training checkpoints come back to the server. A game
using the graphics card's memory makes jobs wait, as it does on one computer. Removing the
node on the Hardware page stops its token from working.

Without TLS the traffic, including the token, can be read on your network. Use this on a
home network you trust, or put the server behind an HTTPS proxy and use `https://`.

To run the server itself in Docker, for example on Unraid, see [Unraid](unraid.md).

## The desktop window

- Closing the window while work is queued or running keeps the work going. Bring the
  window back from the notification-area icon.
- **Quit** on that icon stops NarratorForge, and asks first if anything is running.
  Generation and training can be resumed later from where they stopped.
- **Add folder** in the library opens the system's folder dialog.
- While the desktop app lends its GPU to a server, closing the window keeps it lending from
  the notification area. **Stop lending** is in the same chooser window.
- Notifications tell you when generation, an export, training, a dataset or a
  transcription finishes or fails.
- The desktop app reads the same `NARRATORFORGE_*` variables as `narratorforge serve`. Its
  own log is `desktop.log` in `%LOCALAPPDATA%\dev.narratorforge.desktop\logs`.

## Where files are

`narratorforge doctor` prints the data directory. Generated WAV files are in
`artifacts/audio` inside it.
