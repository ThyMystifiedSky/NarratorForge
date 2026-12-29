# Known limitations

## Not built
Multi-GPU work: one GPU job runs at a time, on one GPU. No installer for the desktop app.

## GPU nodes and Docker
GPU nodes were tested with the server and the node on one Windows computer, linked over
TCP: speech, its word check, transcription, and training with a cancel and a resume (with
stand-in workers), plus one sentence of real VoxCPM2 speech and Whisper checking on the
RTX 5090 through a desktop app lending its GPU. Two separate computers, a Linux node, `wss://`
through a TLS proxy and a node dropping mid-training have not been tried. The published image
at `ghcr.io/thymystifiedsky/narratorforge` started on Unraid using the XML template.
The Compose workflow and an Unraid-to-PC GPU job still need testing. The desktop app's
chooser window was not clicked through after lending was added to it.

## Characters
See [characters: limits](../architecture/characters.md#limits).

## Datasets
See [datasets: limits](../architecture/datasets.md#limits). The pipeline has only seen
synthetic audio, one real audiobook with and without its ebook, and four chapters of a
public-domain audiobook with its ebook. A few exported clips can be cut inside their first or
last word. Recognizer echoes are removed from datasets but not from the check on
generated speech, where they could cause a needless retake.
Transcript-only text is unchecked by anything but the recognizer's own probabilities.

## Narrators
A profile gathers recordings, datasets and voices by the narrator's name, ignoring case, so
a misspelled credit is a different narrator until the recording's credit is corrected.
Profiles cannot be renamed, because training folders are named after the narrator. Consent
gates training only; generating with a trained voice is not checked against it.

## Production
See [production: not done](../architecture/production.md#not-done).

## Training
See [training: limits](../architecture/training.md#limits). Two 1,000-step experiments used one book, and one 6,000-step run used books 1-13. On short Book 14 passages, the books 1-13 voice measured close to the single-book voice but was not clearly better. Neither has been judged at chapter length. Consistent character identity across scenes still needs testing.

## Library
- Real audiobook imports include a multi-book training collection. Large libraries have not
  been benchmarked.
- No full decode check, no cover art, no VTT/SRT, no front-matter detection, only narrator and author
  can be edited after import.

## Speech
- **Both engines sometimes repeat or invent words.** The word check catches phrases that were
  added or lost, but can miss a wrong word in a longer passage, mispronunciation, tone
  or noise. Clips made with
  `--no-verify`, or without the transcription model, are not checked.
- **Quality review relies on the same recognizer.** Settling a flag by names means Whisper,
  told the names, heard the right words; it does not prove the name sounds right, so the
  names list lets you hear each one. Respellings are a guess at how the voice will read them;
  listen after saving. The speakable-text rules were written for one LitRPG series (stat
  lists, stretched sound effects) and checked on its flagged passages only.
- **Checking a word by ear groups by spelling, not by sound.** A recognizer that is not told
  the name usually spells a bad reading differently. It can still write a wrong vowel
  with the right spelling, or a clipped but acceptable reading as a shorter word. The
  groups make listening faster, but a person still decides. On one real book the groups
  matched a phoneme-based judgement closely; the automatic name check compares aligned transcripts. It can miss a
  sound change that produces the same spelling or flag a recognition error. It skips
  known studio export paths but cannot certify the origin of external imports. Use
  human recordings for the linked reference library. Volume and confidence checks
  can miss a clear-sounding misreading or flag an intentional whisper.
  The occurrence times come from the recognizer's word timings and can be off by a fraction
  of a second; clips are padded by 0.3 s. A paused or resumed run counts its rounds from the
  start again.
- **Pacing is not checked.** One passage showed internal pauses of up to 1.8 s (median of the
  checked clips 0.5 s).
- Whole English numbers match however they are written. Years read in two halves, decimals,
  money and units can still differ and cause needless retakes. Only English has been tried.
- One listener's first judgement, on three passages of one book: the voice trained for 1,000
  steps was "not bad" on one passage and struggled to reach the narrator's deeper voice; the
  same voice on **Nano-vLLM was clearly worse on every passage** (it also measured higher in
  pitch). The cause is unknown; use the official engine, which is the default, for trained voices.
- The two engines give different audio for the same text and seed. Nano-vLLM decodes audio at
  float16, the official runtime at float32.
- Batching, which gives Nano-vLLM its large speed advantage, is not used by the application.
- Loudness varies between clips (one voice-design clip was about 9 dB quieter than another).
- No streaming and no long-text chunking: 2000 characters per request; passages beyond about
  420 characters are untested.
- Reference cloning is CLI only; similarity is unmeasured.
- Cancelling reloads the model for the next request.
- Nano-vLLM setup is Windows-only and needs a compiler and a CUDA 13 toolkit; it was built and
  run only for an RTX 5090.

## Observed once, cause unknown
The very first model load ended with the worker process dying while reading the safetensors
file, with no Python traceback and no Windows crash record. The automatic retry succeeded and
it did not recur in later loads. The supervisor now records the exit status and the worker
enables `faulthandler`, so a recurrence should be diagnosable.

## Platform
- GPU workers have been exercised on Windows 11. Linux CI passed and the Linux container
  started on Unraid. Linux GPU workers still need a real-model run.
- Setup scripts have not been run on a clean machine.
- One NVIDIA GPU is assumed for scheduling.

## Application
- Only audiobook generation can be paused and resumed. Training resumes from its last
  checkpoint instead; other jobs can only be cancelled and run again.
- Job and generation lists are not paginated beyond a limit; nothing deletes old audio.
- Sessions do not expire; no TLS.
- Model download resume is implemented but only the uninterrupted path ran for real.
- Graceful Ctrl+C shutdown is covered by in-process tests, not tried by hand.
- Frontend accessibility is checked with axe in jsdom, which cannot check contrast. No
  Playwright suite yet.
