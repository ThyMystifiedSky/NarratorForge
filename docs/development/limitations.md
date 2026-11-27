# Known limitations

## Not built
Audiobook and ebook ingestion, transcription, alignment, datasets, training, series,
narrators, characters, LLM integration, production, quality assurance, export, desktop app,
Docker, Unraid, remote and multi-GPU workers.

## Speech
- **Both engines sometimes repeat or invent words**: 4 of 180 clips, all on an 11-word
  sentence. Nothing in the application detects this yet.
- Narration quality has **not been judged by a listener**. Only word accuracy was checked.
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
- Verified on Windows 11 only. Linux code paths (process groups, venv layout) are **not
  compiled or run**; CI is written but has never executed.
- Setup scripts have not been run on a clean machine.
- One NVIDIA GPU is assumed for scheduling.

## Application
- No pause/resume of jobs.
- Job and generation lists are not paginated beyond a limit; nothing deletes old audio.
- Sessions do not expire; no TLS.
- Model download resume is implemented but only the uninterrupted path ran for real.
- Graceful Ctrl+C shutdown is covered by in-process tests, not tried by hand.
- Frontend accessibility is checked with axe in jsdom, which cannot check contrast. No
  Playwright suite yet.
