"""Speech to text with faster-whisper. Heavy libraries are imported lazily."""

from __future__ import annotations

import os
import sys
import time
from typing import Any

from nf_worker import Context, WorkerFailure

# Whisper's own precision. Lower precision is never substituted.
COMPUTE_TYPE = "float16"
# Pieces of a long recording decoded at once. Measured 5 times as fast as one at a time with
# nearly the same words; 16 was faster still but was not needed.
BATCH_SIZE = 8


def add_cuda_libraries() -> None:
    """Make the CUDA DLLs shipped in the nvidia-* wheels loadable on Windows."""
    if sys.platform != "win32":
        return
    import nvidia

    for root in nvidia.__path__:
        for library in ("cublas", "cudnn", "nvrtc"):
            directory = os.path.join(root, library, "bin")
            if os.path.isdir(directory):
                os.add_dll_directory(directory)
                # CTranslate2 loads some libraries by name, which searches PATH.
                os.environ["PATH"] = directory + os.pathsep + os.environ["PATH"]


class Engine:
    def __init__(self) -> None:
        self._model: Any = None

    def load(self, params: dict[str, Any], context: Context) -> dict[str, Any]:
        model_dir = params.get("model_dir")
        if not model_dir or not os.path.isdir(model_dir):
            raise WorkerFailure("invalid_request", "model_dir does not exist")

        started = time.perf_counter()
        context.progress(0.1, "loading the transcription model")
        add_cuda_libraries()
        import ctranslate2
        from faster_whisper import WhisperModel

        if ctranslate2.get_cuda_device_count() == 0:
            raise WorkerFailure("no_cuda", "CTranslate2 cannot see a CUDA GPU")
        try:
            self._model = WhisperModel(model_dir, device="cuda", compute_type=COMPUTE_TYPE)
        except RuntimeError as error:
            if "out of memory" in str(error).lower():
                raise WorkerFailure("out_of_memory", str(error), retryable=True) from error
            raise
        return {
            "load_seconds": time.perf_counter() - started,
            "compute_type": self._model.model.compute_type,
            "ctranslate2_version": ctranslate2.__version__,
        }

    def transcribe(self, params: dict[str, Any], context: Context) -> dict[str, Any]:
        if self._model is None:
            raise WorkerFailure("not_loaded", "load must be called first")
        audio_path = params.get("audio_path")
        if not audio_path or not os.path.isfile(audio_path):
            raise WorkerFailure("invalid_request", "audio_path does not exist")

        started = time.perf_counter()
        # Long recordings have their silence skipped, where the recognizer would invent words,
        # and are decoded in batches. A check on generated speech must hear everything, repeats
        # and all, so it keeps the one-at-a-time method.
        long_recording = bool(params.get("skip_silence", False))
        options: dict[str, Any] = {
            "language": params.get("language"),
            "beam_size": 5,
            "word_timestamps": True,
            "vad_filter": long_recording,
        }
        # Names the text uses, so that an invented name is spelled the book's way rather
        # than heard as ordinary words ("Stormwarden", not "storm warden").
        hotwords = params.get("hotwords")
        if isinstance(hotwords, str) and hotwords.strip():
            options["hotwords"] = hotwords.strip()
        if long_recording:
            from faster_whisper import BatchedInferencePipeline

            recognizer = BatchedInferencePipeline(self._model)
            options["batch_size"] = BATCH_SIZE
        else:
            recognizer = self._model
            options["condition_on_previous_text"] = False
        segments, info = recognizer.transcribe(audio_path, **options)
        words = []
        text = []
        for segment in segments:
            context.check_cancelled()
            text.append(segment.text)
            words += [
                {
                    "text": word.word.strip(),
                    "start_secs": word.start,
                    "end_secs": word.end,
                    "confidence": word.probability,
                }
                for word in segment.words or []
            ]
        return {
            "text": "".join(text).strip(),
            "language": info.language,
            "duration_secs": info.duration,
            "words": words,
            "transcribe_seconds": time.perf_counter() - started,
        }
