"""Loads the unquantized VoxCPM2 model and generates speech. torch is imported lazily."""

from __future__ import annotations

import importlib.metadata
import os
import time
from typing import Any

from nf_worker import Context, WorkerFailure
from nf_worker.speech import parse_synthesis, read_adapter

MIB = 1024 * 1024
OOM_ADVICE = (
    "CUDA ran out of memory. NarratorForge does not quantize or lower precision to compensate. "
    "Close other GPU applications and retry, or shorten the text."
)


class Engine:
    def __init__(self) -> None:
        self._model: Any = None
        self._torch: Any = None

    def reserved_mib(self) -> int | None:
        torch = self._torch
        if torch is None or self._model is None:
            return None
        return torch.cuda.memory_reserved() // MIB

    def load(self, params: dict[str, Any], context: Context) -> dict[str, Any]:
        model_dir = params.get("model_dir")
        if not model_dir or not os.path.isdir(model_dir):
            raise WorkerFailure("invalid_request", "model_dir does not exist")

        lora_dir = params.get("lora_dir")
        adapter = read_adapter(lora_dir) if lora_dir else None

        started = time.perf_counter()
        context.progress(0.05, "importing PyTorch")
        import torch

        if not torch.cuda.is_available():
            raise WorkerFailure("no_cuda", "PyTorch cannot see a CUDA GPU")
        major, minor = torch.cuda.get_device_capability(0)
        if f"sm_{major}{minor}" not in torch.cuda.get_arch_list():
            raise WorkerFailure("unsupported_gpu", f"this PyTorch build has no kernels for sm_{major}{minor}")
        from voxcpm import VoxCPM
        from voxcpm.model.voxcpm2 import LoRAConfig

        self._torch = torch
        context.check_cancelled()
        context.progress(0.2, "loading VoxCPM2 weights")
        try:
            # optimize=False: torch.compile needs triton, which is not set up on native Windows.
            # The denoiser is off because it would alter reference recordings.
            self._model = VoxCPM(
                voxcpm_model_path=model_dir,
                zipenhancer_model_path=None,
                enable_denoiser=False,
                optimize=False,
                device="cuda",
                lora_config=LoRAConfig(**adapter) if adapter else None,
                lora_weights_path=lora_dir,
            )
        except torch.cuda.OutOfMemoryError as error:
            raise WorkerFailure("out_of_memory", OOM_ADVICE, retryable=True) from error

        tts = self._model.tts_model
        return {
            "load_seconds": time.perf_counter() - started,
            "sample_rate": int(tts.sample_rate),
            "device": torch.cuda.get_device_name(0),
            "dtype": str(next(tts.base_lm.parameters()).dtype).removeprefix("torch."),
            "audio_vae_dtype": str(next(tts.audio_vae.parameters()).dtype).removeprefix("torch."),
            "torch_version": torch.__version__,
            "cuda_version": torch.version.cuda,
            "voxcpm_version": importlib.metadata.version("voxcpm"),
            "torch_compile": False,
            "allocated_mib": torch.cuda.memory_allocated() // MIB,
            "reserved_mib": torch.cuda.memory_reserved() // MIB,
        }

    def synthesize(self, params: dict[str, Any], context: Context) -> dict[str, Any]:
        if self._model is None:
            raise WorkerFailure("not_loaded", "load must be called first")
        request = parse_synthesis(params)
        torch = self._torch

        import numpy as np
        import soundfile as sf

        # The published voxcpm 2.0.3 has no seed argument, so seed the global generators.
        torch.manual_seed(request.seed)
        torch.cuda.manual_seed_all(request.seed)
        torch.cuda.reset_peak_memory_stats()

        context.progress(0.1, "generating speech")
        started = time.perf_counter()
        try:
            wav = self._model.generate(
                text=request.text,
                reference_wav_path=request.reference_path,
                prompt_wav_path=request.reference_path if request.prompt_text else None,
                prompt_text=request.prompt_text,
                cfg_value=request.cfg_value,
                inference_timesteps=request.inference_timesteps,
            )
        except torch.cuda.OutOfMemoryError as error:
            raise WorkerFailure("out_of_memory", OOM_ADVICE, retryable=True) from error
        torch.cuda.synchronize()
        generate_seconds = time.perf_counter() - started
        context.check_cancelled()

        wav = np.asarray(wav, dtype=np.float32).reshape(-1)
        if wav.size == 0 or not np.isfinite(wav).all():
            raise WorkerFailure("bad_audio", "the model returned empty or non-finite audio", retryable=True)

        context.progress(0.9, "writing audio")
        sample_rate = int(self._model.tts_model.sample_rate)
        # 32-bit float keeps the model output losslessly, including any overshoot.
        sf.write(request.output_path, wav, sample_rate, format="WAV", subtype="FLOAT")
        return {
            "sample_rate": sample_rate,
            "samples": int(wav.size),
            "generate_seconds": generate_seconds,
            "peak_amplitude": float(np.abs(wav).max()),
            "peak_allocated_mib": torch.cuda.max_memory_allocated() // MIB,
            "peak_reserved_mib": torch.cuda.max_memory_reserved() // MIB,
        }
