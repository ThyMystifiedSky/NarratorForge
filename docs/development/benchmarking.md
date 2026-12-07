# Benchmarking

```powershell
.\target\release\narratorforge.exe bench --provider voxcpm2-native   --passes 5
.\target\release\narratorforge.exe bench --provider voxcpm2-nanovllm --passes 40 --vary-seed
```

Three original prompts go through the real job pipeline. The first request is a cold start and
is excluded from warm figures. Close other GPU applications first and stop the server.

Other checks:

```powershell
workers\nanovllm\.venv\Scripts\python.exe benchmarks\nanovllm_batch.py --model <dir> --output <json>
workers\voxcpm\.venv\Scripts\python.exe   benchmarks\asr_check.py <bench report>.json ...
workers\voxcpm\.venv\Scripts\python.exe   benchmarks\lora_compat.py make --model <dir> --work <dir>
workers\nanovllm\.venv\Scripts\python.exe benchmarks\lora_compat.py nano --model <dir> --work <dir>
```

All results below: RTX 5090, native Windows, 10 diffusion steps, CFG 2.0, unquantized, desktop
using about 5.6 GB of VRAM and otherwise idle. Raw data is in `benchmarks/results/`.

## Single requests

`2026-11-26-rtx5090-{native,nanovllm}.json`, 15 requests each.

| | Official | Nano-vLLM |
|---|---|---|
| Real-time factor, warm | 0.96 | **0.51** |
| Time to first audio, warm | whole clip | 0.09 s |
| Cold load | 12 s | 14 s (34 s the first ever time) |
| Device VRAM added | about 7.2 GB | about 11.5 GB |
| Peak GPU utilization sampled | 37 to 44% | 26 to 28% |

Upstream quotes about 0.3 and 0.13 for these on an RTX 4090. We have reproduced neither.
`torch.compile` is unavailable to the official runtime here (no Triton) and Nano-vLLM disables
TorchDynamo on Windows. Low utilization suggests per-step Python overhead dominates; that has
not been profiled.

## Concurrent requests (Nano-vLLM only)

`2026-11-26-rtx5090-nanovllm-batch.json`, short sentences, one measurement per level. Two runs
are shown because throughput at higher levels varied.

| Concurrent | Audio seconds per second, run 1 / run 2 |
|---|---|
| 1 | 1.6 / 1.6 |
| 2 | 3.7 / 2.7 |
| 4 | 6.8 / 5.6 |
| 8 | 13.1 / 10.6 |
| 16 | 26.4 / 20.8 |

Run 1 used PyPI 2.0.5 and its raw file was overwritten; run 2, on the pinned commit, is saved. First audio stayed near 0.1 s and device memory
barely changed. **NarratorForge does not batch yet**, so the application gets the single-request
figure.

## Long sessions

`2026-11-27-stability-{nanovllm,native}.json`, a different seed per request.

| | Official | Nano-vLLM |
|---|---|---|
| Requests, failures, retries | 60, 0, 0 | 120, 0, 0 |
| Audio generated | 12 min | 24 min |
| Real-time factor, mean (range) | 0.91 (0.88 to 0.99) | 0.48 (0.46 to 0.59) |
| First quarter vs last quarter | 0.909 / 0.908 | 0.487 / 0.489 |
| Memory | allocated flat at 5.4 to 6.0 GB; torch's reserved cache stepped from 5.5 to 7.5 GB and stopped growing after request 39 | flat |

These are 12 to 13 minute sessions, not hours.

## Accuracy of the words

`2026-11-27-asr-stability.json`: every clip transcribed with Whisper large-v3-turbo.

| | Official | Nano-vLLM |
|---|---|---|
| Clips | 60 | 120 |
| Word error rate, as transcribed | 1.6% | 0.65% |
| Clips with 3 or more wrong words | **2** (sentence spoken twice) | **2** (invented words appended) |

All four defects are in the shortest prompt (11 words): 2 of 20 official and 2 of 40 Nano-vLLM
clips of it. Most remaining differences are transcription conventions ("seventeenth" written
"17th", "wood" heard as "woods", an invented name). With this sample size the two engines
cannot be ranked. Narration quality, voice and pacing were not assessed.

**Consequence:** generated speech needs automatic verification and regeneration before it can
be used for a book, whichever engine produces it. Neither engine's built-in checks caught these.

## The word check in use

Replaying the four defective requests from above with checking on reproduced each defect
exactly, rejected it, and passed on the first retake.

A further 45 checked requests with new seeds (30 Nano-vLLM, 15 official, `bench --verify`):
all ended as passed, 2 needed one retake, and both rejected takes were real defects (a doubled
sentence, appended words). No correct take was rejected in this sample, including a passage
with an unfamiliar name and an ordinal number.

Checking added about 0.07 to 0.09 s per second of audio (retakes included). The transcriber
adds about 4.3 GB of VRAM. Device memory peaked at 19.9 GB with Nano-vLLM and 17.7 GB with
the official runtime, desktop included.

## LoRA checkpoint format

A checkpoint written exactly as the official trainer writes it (rank 32, LM and DiT, 384
tensors, small random values):

- Official runtime: all tensors loaded; reloading reproduced the adapted audio bit for bit.
- Nano-vLLM: all 384 tensors mapped to 192 adapters; applying it changed the output by far more
  than the run-to-run difference.

This shows format compatibility only. It does not show the engines apply an adapter
identically, and no trained adapter has been tested. NarratorForge does not expose LoRA yet.

## Earlier measurement with the GPU shared with a game

Official runtime: real-time factor 2.87 (`2026-11-26-rtx5090-shared-gpu.json`).

## Compare generated narration with its original

`benchmarks/voice_samples.py` reads an exported dataset and generates the same passages
from its validation split for each condition. Use one output folder per comparison. An
existing folder can accept more conditions when the passages, references and seed count match.
Use `+ref` for the reference audio with continuation from its transcript, or `+ref-only`
for just the audio. Both modes use the same clip and require confirmed voice consent.
Use `--dialogue` to select standalone double-quoted passages from the validation set. To
compare delivery, add `--style name=description` for one or more named conditions. Each
style is sent through the same voice description input the official runtime uses for synthesis.

`benchmarks/voice_measure.py` writes a condition summary and a per-passage report. Each take
records the paired original, median pitch, pitch range between the voiced 25th and 75th
percentiles, duration, internal pauses of at least 150 ms and RMS level in dBFS. Summaries
average the absolute pitch, pause and level differences. With the optional speaker checkpoint,
the report also scores similarity to a set of other original narration clips. The acoustics
can be measured in the VoxCPM worker environment using its existing librosa dependency.

`benchmarks/asr_check.py --voice-samples <folder> --whisper-model <model dir>` runs in the
transcription environment. It produces `word-measures.json` with word error rates and
differences for the originals and each generated condition against the same ebook text.
The report also marks matching differences at the same word position in the original and
generated take. These remain part of the raw error rates. A shared difference can point to a
recognizer spelling or a discrepancy between the ebook and recording. Numbers formatted
differently can still count as errors.

`benchmarks/voice_listen.py <folder> <first condition> <second condition> --out <new folder>`
runs in the VoxCPM environment. For each passage it writes a WAV that plays the level-matched
original, take A and take B in order, plus an original-only WAV. The choice of A and B is
consistent across passages and stored separately in `answer-key.json`.

The benchmark compares short clips. It does not listen for delivery or evaluate a complete
chapter. Use a book absent from all compared checkpoints' training data for a final evaluation.

### First checkpoint comparison

VoxCPM2 official runtime, three narration clips from validation chapters of a single book,
one seed per clip. Both adapters came from the same 1,000-step run on that book's training
chapters. Speaker similarity is cosine against up to 40 other validation clips of the narrator.
Duration is the generated-to-original ratio after trimming quiet edges.

| Condition | Speaker cosine | Absolute pitch difference | Duration ratio | Word errors |
|---|---:|---:|---:|---:|
| Original | 0.834 | 0.00 semitones | 1.000 | 3 / 83 |
| Base | 0.081 | 6.00 semitones | 1.015 | 3 / 83 |
| Step 750 | 0.729 | 4.15 semitones | 0.964 | 3 / 83 |
| Step 1000 | 0.749 | 3.25 semitones | 0.937 | 3 / 83 |

The step 1000 clips were closer in speaker cosine and pitch, while step 750 was closer in
duration. Whisper had trouble with the same fictional names even in the original, so these
word scores cannot establish the quality of their pronunciation.

In a level-matched blind comparison, one listener preferred step 750 overall and heard the
original as deeper on passage 1. Median pitch on that passage was 80.3 Hz in the original,
99.1 Hz at step 750 and 112.6 Hz at step 1000. The preference applies to these three passages.
The whole-book test still requires a voice trained on different books.

### Reference clip on step 750

The same three passages and seeds were generated with step 750 conditioned on a short
narration clip from the training split. Speaker cosine increased from 0.729 to 0.783 and
mean pitch error fell from 4.15 to 2.67 semitones. On passage 1, median pitch fell from
99.1 Hz to 92.5 Hz (original 80.3 Hz). The mean generated-to-original duration ratio moved
from 0.964 to 1.024, and word errors went from 3 to 2 out of 83. This tests one reference
clip on short passages from the same book. In the blind comparison for passage 1 the listener
preferred the plain step 750 take, despite the smaller measured pitch gap with continuation.

Using the same audio as a reference without continuation brought passage 1 to 86.6 Hz.
Across the three passages, the reference-only mode had a speaker cosine of 0.741 and a mean
pitch difference of 2.52 semitones. Its duration averaged 94% of the original, compared with
96% for plain step 750. The result depends on the passage and remains subject to listening.

On passage 1 plus two fresh held-out passages, reference-only improved mean pitch error
from 1.67 to 0.48 semitones and the duration ratio from 0.918 to 0.969. Mean speaker cosine
fell from 0.772 to 0.754, and both generated conditions had 5 word errors out of 80 compared
with 4 on the originals. The blind follow-up uses those three passages and the same reference
clip in both evaluation batches.

### Training with quoted passages held back

The comparison uses two exports of the same ebook-aligned dataset. The full export supplies
10,777 training clips (18.95 h). The second export excludes clips overlapping ebook quotes
and supplies 8,581 training clips (15.23 h). Both use the same 1,211 validation clips across
14 audio chapters. The validation manifests and FLACs were verified byte-for-byte against
each other. The trial used the same learning rate, LoRA rank, batch configuration and
1,000-step schedule as the full-dataset run. The filtered run finished in 69 min while the
GPU was shared with another application.

In a seeded audit of 30 clips per group, restricted to durations of seven to ten seconds,
the median of the per-clip pitch measurements was 87.4 Hz for retained clips and 96.0 Hz for
quote-overlapping clips.

Both 750-step checkpoints generated five passages from the validation set using the same
seed and the official runtime. Both used the checkpoint alone. The original audio scored
0.845 speaker cosine and 5 word errors out of 138.

| Training set | Speaker cosine | Median pitch error | Pitch range error | Pause error | Word errors |
|---|---:|---:|---:|---:|---:|
| Full | 0.740 | 2.76 semitones | 1.94 semitones | 0.260 s | 6 / 138 |
| Quoted training passages held back | 0.767 | 2.12 semitones | 3.16 semitones | 0.132 s | 5 / 138 |

The filtered adapter matched median pitch better on average. On passage 1 it was higher than
the full adapter at 109.1 Hz versus 99.1 Hz, with an original of 80.3 Hz. The blind panel
contains those five comparisons. Filtering also reduced the amount of training audio, so
this run tests the combined effect of the two changes.

### Delivery instructions on quoted dialogue

Two standalone quotes (37 words total) from validation chapters were generated using the
same full-dataset checkpoint, seed and official VoxCPM2 runtime. A low-pitched, restrained
delivery instruction reduced mean median-pitch error from 4.33 to 2.95 semitones, and its
mean duration ratio was 0.84 compared with 0.71 for an unprompted take. An emphatic direction
produced a 0.76 duration ratio. Faster-Whisper reported zero word errors for both directed
conditions and one for the unprompted takes.

Using the same neutral narration reference for the two quotes increased pitch error with
both the plain and restrained settings. The plain reference condition had 12 word errors
on one quote, and the restrained reference condition had zero across both. These samples
show that direction changes delivery and can interact with a reference. They do not establish
how well directions preserve an individual character's voice across scenes.

## Listening in Training Studio

Select a run and a held-out passage under **Blind listening check**. Pick two checkpoints,
or pick the same checkpoint twice and change the delivery or reference mode. A reference
uses an included training clip from a different chapter. Preview it and confirm speaker
consent. The official engine generates each take once with seed 1 and no word-check retakes.

Play the original, A and B. **Match levels and measure audio** adjusts playback volume to
the quietest active-speech RMS and shows estimated median voiced pitch, time in internal
pauses and total duration. These browser estimates use 8 kHz audio and a short-frame
pitch estimator. The offline report uses pYIN and trimmed durations, so values may differ.
The word comparison uses the original alignment transcript and the generated audio's word check when enabled in Settings. Voting reveals the settings. A tie is valid. Checks and votes survive a server restart.

## Guidance and diffusion steps on Book 14

Using the full-data step-750 adapter, the official runtime generated two narration passages
and two complete dialogue passages with seed 1. Each condition used the same text, no reference,
and no word-check retakes. The original recordings had two ASR word errors across 92 words.

| Guidance | Diffusion steps | Speaker cosine | Median pitch error (semitones) | Pitch range error (semitones) | Pause error (s) | ASR word errors |
|---:|---:|---:|---:|---:|---:|---:|
| 2.0 | 10 | 0.682 | 3.19 | 4.17 | 0.172 | 3 |
| 1.5 | 10 | 0.722 | 2.98 | 4.23 | 0.142 | 1 |
| 2.0 | 20 | 0.690 | 3.07 | 2.84 | 0.212 | 4 |
| 1.5 | 20 | 0.667 | 2.78 | 4.92 | 0.237 | 2 |

The deeper passage illustrates the tradeoff. With an 80.3 Hz original, guidance 1.5
and 20 steps reached 90.4 Hz, compared with 99.1 Hz at the default settings.
Guidance 1.5 at 10 steps reached 108.7 Hz on that passage despite better average scores.
On five different validation passages (three narration and two dialogue) with seed 2,
guidance 1.5 at 10 steps increased speaker cosine on all five, with a mean of 0.762
versus 0.705. Both settings had six ASR differences across the five passages, as did
the originals. Mean pitch error was 4.27 versus 4.18 semitones, and mean pause error
was 0.170 versus 0.162 seconds (rounded). The largest pitch miss at 1.5 was a dialogue
line 16.65 semitones away. Across panels, the similarity result supports a preset for
plain speech on this checkpoint. Matching character pitch remains an open problem.

The benchmark CLI accepts `--guidance` and `--generation-steps` and records both per take.

### Choosing an audio-only reference for narration

On Book 14, the step-750 checkpoint read five held-out narration passages with guidance
1.5 and ten steps. Each condition used the same seed for a given passage. The usual
training reference and a lower-pitched training reference supplied audio alone. To select
the latter, we sampled 24 narration-only training clips lasting 6–9 seconds with random
seed 14, retained clips with a pitch interquartile range of 1–6 semitones and chose the
lower quartile by median pitch (78.5 Hz). The selection did not use the validation audio.

| Reference | Speaker cosine | Pitch error (semitones) | Measurable pitch pairs | Pitch range error (semitones) | Pause error (s) | Whisper differences / 119 words |
|---|---:|---:|---:|---:|---:|---:|
| None | 0.782 | 1.74 | 5/5 | 1.77 | 0.182 | 5 |
| Usual training clip | 0.764 | 1.46 | 5/5 | 2.23 | 0.160 | 6 |
| Lower-pitched training clip | 0.752 | 2.74 | 4/5 | 4.91 | 0.180 | 7 |

The originals had six Whisper differences. For the first passage, the original was
80.3 Hz, the plain checkpoint 108.7 Hz, the usual reference 87.8 Hz and the lower
reference 113.2 Hz. Reference pitch alone did not predict output pitch. These five
narration passages support keeping references optional. Dialogue and other books were
outside this comparison.

## Books 1-13 against Book 14

The narration-only export of books 1-13 has 94,622 training clips and 13,492 validation clips,
188.2 h in total. Each recording matched 96.5-97.7% of its ebook's sentences. A rank 32 LoRA
used learning rate 1e-4 and batch 4 with 4 accumulation steps. It ran 6,000 steps (1.01
epochs) in 107 minutes on the RTX 5090, with a median of 0.97 s per step. Held-out loss, which
scores 40 random validation clips at each check, went from 1.064 to a low of 0.977 at step
5,000 and ended at 0.992. A 50-step trial on the same export completed before the full run.

Eight passages from Book 14's validation chapters were generated with two seeds each, guidance
1.5, 10 diffusion steps and no reference. The Book 14 adapter (narration-only, step 750) was
trained on other chapters of the same book. The books 1-13 adapter had never seen Book 14.

| Voice | Speaker cosine | Worst cosine | Pitch error (semitones) | Mean signed pitch (semitones) | Pitch range error | Duration ratio | Pause error (s) | Whisper differences / 422 words |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Original | 0.863 | 0.811 | 0.00 | 0.00 | 0.00 | 1.000 | 0.000 | 14 (7 per seed) |
| Base | 0.011 | -0.107 | 12.16 | +11.59 | 4.48 | 1.044 | 0.534 | 18 |
| Book 14, step 750 | 0.773 | 0.696 | 1.87 | +0.16 | 2.96 | 0.961 | 0.457 | 10 |
| Books 1-13, step 2000 | 0.718 | 0.637 | 2.36 | +0.13 | 3.02 | 0.981 | 0.335 | 13 |
| Books 1-13, step 4000 | 0.743 | 0.637 | 2.30 | +0.46 | 2.49 | 0.999 | 0.407 | 12 |
| Books 1-13, step 6000 | 0.718 | 0.603 | 2.39 | +0.87 | 2.11 | 0.995 | 0.378 | 11 |

On this panel the books 1-13 voice was not clearly better than the single-book voice. Its
speaker similarity was lower. Its duration was closer to the narrator's, its pause error was
smaller and its word differences were comparable. The single-book voice had already heard Book
14's names and recording conditions. On average, every trained voice stayed within 0.9
semitones of the narrator's median pitch. Passage 6 was an exception: its original measured
116.5 Hz, but every trained voice generated it at about 85 Hz. Blind listening files for Book 14
step 750 against books 1-13 step 4000, and step 4000 against step 6000, are in
`<data>/benchmarks/listen/books1-13-*`.

One listener, judging blind against the original, preferred Book 14 step 750 on all eight
passages. They called passage 2 almost identical to the original, but heard passages 3 and 4
as rushed compared with the narrator, which matches its 0.961 duration ratio. Between books
1-13 steps 4000 and 6000, the listener preferred step 6000 on passages 1, 2, 3 and 5. They
heard step 4000 with near static on passage 1 and step 6000 rasping for air on passage 4,
which they judged better from step 4000. They rated passages 6 and 7 as ties and gave no
verdict on passage 8.

These passages come from Book 14 itself, so the single-book voice had a home advantage. This
panel cannot show whether a voice trained on one book generalizes better to the next book than
the 13-book voice did.

## Words a new book introduces

`python benchmarks/new_words.py "<ebook title>"` reads the database without changing it and
lists the target ebook's words that appear fewer than three times in the text of every other
narrated book. Capitalized words, which are mostly names, are listed separately from other
words. Each entry gives its uses, first chapter and an example. `--json <file>` saves
the full list. A word in the training text may still be missing from the training audio if
its clip was held back, so a "seen" count is an upper bound. The script needs only the
standard library.

Against books 2-13, Book 14 had 332 capitalized words seen fewer than three times, including
a character named 569 times and never in training text. Book 1, checked against the other
13 narrated books, had 166, and none appeared more than 41 times. These lists show where to
listen first. They do not measure pronunciation.

## Still to measure

Hour-scale sessions, long passages, batched accuracy, profiling, training and transcription
throughput.
