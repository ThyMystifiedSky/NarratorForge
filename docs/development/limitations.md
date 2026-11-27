# Known limitations

## Not built
Audiobook and ebook ingestion, transcription, alignment, datasets, training, series,
narrators, characters, LLM integration, production, quality assurance, export, desktop app,
Docker, Unraid, remote and multi-GPU workers, Nano-vLLM.

## Speech
- Output quality has **not been judged by a listener** or measured (no ASR check yet). It was
  checked only for format, level and a speech-like spectrogram.
- Generation is only about as fast as real time on an idle RTX 5090 (RTF 0.95), and about three
  times slower than real time while a game shares the GPU.
- Loudness varies between clips (one voice-design clip was about 9 dB quieter than another).
- No streaming, no long-text chunking: 2000 characters per request, and long requests are
  untested beyond about 420 characters.
- Reference cloning is CLI only; similarity is unmeasured.
- Cancelling during generation kills the worker, so the next request reloads the model.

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
