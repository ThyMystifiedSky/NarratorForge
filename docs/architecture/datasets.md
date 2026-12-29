# Datasets

From an imported audiobook and its ebook to training clips. English only for now.

## One dataset, one narrator

A dataset trains one voice. Every recording in it must name the same narrator (case aside),
and exports are kept under that name: `<data>/datasets/<narrator>/<name>-<id>/`. The narrator
comes from the `narrator` or `composer` tag, or is set by you (library page, `library set`,
`import --narrator`).

## Text without an ebook

When the ebook is not available you can choose to take the text from the transcript
(`text_source: "transcript"`, `--from-transcript`). It is never the default. Nothing checks
such text, so a sample holding any word the recognizer rated under 50% probable is held back,
and `confidence` is that lowest probability. Expect misspelled invented names, and numbers
written as digits. Use the ebook when you have it.

On a real 12.6-minute chapter, one invented character name was spelled about a dozen ways.
Passing the correct name to Whisper as `hotwords` was tried and rejected: the output lost 236
of 2,606 words, including a whole passage, and the name still varied.

## Steps

1. **Transcribe** (`recording_transcribe`, GPU). Each audio chapter is decoded to 16 kHz and
   transcribed with Faster-Whisper large-v3 with word timestamps, 8 pieces at a time. Chapters
   over 10 minutes are split into windows overlapping by 10 s. Finished chapters are stored, so a retry resumes.
2. **Build** (`dataset_build`, CPU).
   - Fold recognizer echoes into their word: Whisper sometimes reports a word twice, the copy
     starting exactly where the first ends and too short or improbable to have been spoken.
   - Align the whole book to the whole narration: anchors (runs of words unique on both
     sides, in order), then exact matching between them. Unread front matter and spoken
     credits stay unmatched.
   - Split the book into sentences without changing a character, and time each one.
   - Match equivalent whole numbers and ordinals while keeping the timestamps of every
     spoken word in the number. For example, "Chapter Two" matches "Chapter 2".
   - Match familiar abbreviated stat labels before a number, such as "Agi: 8" and
     "Agility, eight". Unfamiliar abbreviations and differences in numbers can be reviewed
     against the clip and corrected to the text actually spoken.
   - A first or last word that did not match is still taken into its sentence when what was
     heard in its place is within 2 s and similar in letters (invented names are often
     misspelled). It stays recorded as a difference and still counts against the match share.
   - Record every difference. Words the recognizer only divided differently ("sandbar" as
     "sand bar") are not differences, except at the very end of a sentence.
   - Join short sentences into samples of 3 to 15 s, never across audio chapters.
   - Move each cut into a measured pause (FFmpeg `silencedetect`, below -40 dB for 80 ms).
3. **Review** in the Datasets page: listen, include or exclude, correct the text. The
   **Alignment editor** shows a sample's waveform with two seconds either side and the
   transcript's words under it, least confident samples first. It shows the transcript
   inside the current cut alongside differences recorded when the dataset was built.
   The cut can be dragged,
   resized, nudged by 50 ms or snapped to the words it overlaps. Saving a cut recomputes
   the heard text from the words wholly inside it and marks the dataset for export again.
4. **Export** (`dataset_export`): the dataset's folder, with `audio/*.flac` (mono, source
   sample rate, no filtering or level changes), `train.jsonl`, `validation.jsonl`
   (`audio`, `text`, `duration`; paths relative to the folder) and `dataset.json` with the
   settings and source hashes.

## Held back, never forced

| Reason | Meaning |
|---|---|
| `low_confidence` | Under 92% of words match |
| `uncertain_boundary` | The first or last word was not found in the audio, or there is no pause to cut in |
| `too_short`, `too_long` | Outside 3 to 15 s |

The text used is the book's (or the transcript's, if chosen), or your correction.

## Why cuts use measured pauses

Whisper's word times are approximate. On this project's test audio they ran early by up to
0.6 s at sentence boundaries, and a word sometimes covered the whole pause beside it. Padding
those times left the previous word inside a clip.

Whisper may also stretch a sentence's first word back across the pause before it, so a pause
that began inside that word may end up to 0.3 s after the word is said to have ended.

## Splits and versions

One audio chapter in ten (or the last, in a short book) is held out whole, chosen the same way
every time. A dataset is a snapshot: later changes to a recording do not alter it. Building
again makes a new dataset.

To compare narration training with and without quoted passages, use **Exclude quoted passages
from training**, `dataset build --narration-only`, or `narration_only: true` on the dataset API.
The filter uses the ebook's quote boundaries and holds back any training clip that overlaps a
quote. It preserves the clip boundaries, original quality exclusions and validation set. Unquoted
dialogue and inner monologue can still be present. Quotations for emphasis may be held back too.

## Verified

A synthetic three-chapter, 73 s audiobook generated with VoxCPM2: the unread copyright page
was skipped, one deliberately altered sentence was flagged, and all 12 included clips
transcribed back to their text with clean first and last words. One synthetic voice in clean
conditions says little about real recordings.

**A real audiobook with its ebook**: chapters 1 to 4 of a public-domain LibriVox reading of
*The Wonderful Wizard of Oz* (40.6 min, 64 kb/s MP3) with the Standard Ebooks EPUB. 292 of 326
samples were included (34.2 min); held back were 13 without a clean cut, 10 low confidence,
6 too short and 5 too long. Every exported clip was transcribed again on its own: 257 matched
word for word, 288 had the right first word and 291 the right last word. The five edge
mismatches read as the recognizer spelling a word differently ("any one", "munchins"). One
narrator and four chapters; a different book or a noisier recording may behave differently.
The re-transcription check often adds "thank you" to a clip ending in silence; the audio there
measures about -80 dB, so it was discounted.

**One real audiobook, transcript-only** (31.8 h, RTX 5090): transcription 92 min, build 45 s,
export of 10,918 clips 13 min, 3.2 GB. 18.7 h was included; held back were 5.3 h with a
doubtful word, 3.8 h too long, 1.5 h without a clean cut, 0.2 h too short. Of 120 clips
spread across the book and transcribed again on their own, 92 matched word for word and none
showed a clearly clipped first or last word; the five edge mismatches involved invented
names. The same recognizer made both texts, so this does **not** show the text is correct.
One invented character name appears under many spellings. This run
predates the echo and pause fixes above.

**A whole commercial audiobook with its ebook** (31.8 h, one narrator, transcription as above):
build 36 s, export of 11,988 clips 15 min, 3.6 GB. 21,622 of 22,564 sentences were found.
21.1 h was included (10,777 training and 1,211 validation clips; 14 chapters held out). Held
back were 4.9 h with low match, 1.8 h without a certain edge, 0.7 h too short, 0.2 h too long.

This run exposed a fault: a misspelled first or last word was left out of its sentence,
reported as never spoken, and left outside the cut. Before the fix 19.6 h was included and
3.2 h had an uncertain edge.

After the fix, samples of exported clips were transcribed again on their own:

| Clips checked | First word there | Last word there |
|---|---|---|
| 250 of the 589 with a misheard first or last word | 244 | 248 |
| 250 of the others | 249 | 249 |
| 200 of the 478 starting in a pause under 0.15 s | 199 | 197 |

"There" is judged by loose letter similarity, so this is a screen, not a proof. The failures
were not checked by ear; most read as the recognizer mishearing a name. One was confirmed
clipped: the recognizer placed a one-word quote 0.4 s late, beyond the 0.3 s the pause search
allows, and the cut landed in the stop closure inside the word.

**Batched transcription** (8 at a time) against one at a time, the same 31.8 h book: 19 min
against about 92, peak 7.1 GiB above idle. The dataset built from it was slightly larger (21.48 h
against 21.13 h included, the same share with no differences), and sampled clips had their first
and last words as often (249 and 246 of 250 with a misheard edge word; 250 and 250 of the
others). On three chapters it matched 94.96% of the ebook's words against 95.09%. Export now cuts
several clips at once: 166 s against 875 s, byte-identical output.

## Limits

- No music or noise detection, so clips can contain either.
- A cut can land inside a word when the recognizer's time for it is far off (see above).
- Most held-back low-match sentences are short ones holding an invented name; there is no
  pronunciation or name list to match them with.
- No duplicate detection between samples, no speaker or character labels, no emotion labels.
- Sample lengths are measured before cuts move, so a clip can be somewhat under 3 s.
- A recognizer homophone ("rowed" heard as "rode") counts as a difference.
- No incremental update of a dataset, no Parquet.
- Moving a cut by hand does not recompute the sample's confidence or recorded differences,
  and cannot move a sample across a chapter boundary or split one sample in two.
- The official trainer has used an export from one book and an export from 13 books (188 h).
- Ebook alignment has been tried on 15 books by two narrators.
