"""Serves the same `load` and `synthesize` methods as the official worker, using Nano-vLLM.

Differences from the official runtime that matter when comparing output:
- the AudioVAE decoder runs in float16 (upstream's choice; the official runtime uses float32);
- there is no retry of implausibly long results ("bad case" retry);
- the number of diffusion steps is fixed when the engine starts.

The engine runs in a child process that Nano-vLLM spawns, so PyTorch memory counters are not
visible here; the host measures device memory instead.
"""

from __future__ import annotations

import importlib.metadata
import os
import time
from typing import Any

from nf_worker import Cancelled, Context, WorkerFailure
from nf_worker.speech import parse_synthesis, read_adapter

# VRAM the engine may plan for, including model weights. Nano-vLLM's own default is 90% of the
# card, which would leave nothing for other stages or applications.
VRAM_BUDGET_MIB = int(os.environ.get("NF_NANOVLLM_VRAM_MIB", "12288"))
MAX_MODEL_LEN = 4096
MAX_SEQUENCES = 16
MAX_GENERATE_STEPS = 2000


class Engine:
    def __init__(self) -> None:
        self._server: Any = None
        self._model_dir: str | None = None
        self._lora_dir: str | None = None
        self._timesteps = 0
        self._info: dict[str, Any] = {}

    def _start(self, model_dir: str, timesteps: int) -> None:
        import torch
        from nanovllm_voxcpm import VoxCPM

        self._stop()
        lora = {}
        if self._lora_dir:
            from nanovllm_voxcpm.models.voxcpm2.config import LoRAConfig

            adapter = read_adapter(self._lora_dir)
            lora["lora_config"] = LoRAConfig(
                enable_lm=adapter["enable_lm"],
                enable_dit=adapter["enable_dit"],
                enable_proj=adapter["enable_proj"],
                max_loras=1,
                max_lora_rank=adapter["r"],
                target_modules_lm=adapter["target_modules_lm"],
                target_modules_dit=adapter["target_modules_dit"],
            )
        total_mib = torch.cuda.get_device_properties(0).total_memory / (1024 * 1024)
        try:
            self._server = VoxCPM.from_pretrained(
                model=model_dir,
                inference_timesteps=timesteps,
                max_num_seqs=MAX_SEQUENCES,
                max_model_len=MAX_MODEL_LEN,
                gpu_memory_utilization=min(0.9, VRAM_BUDGET_MIB / total_mib),
                devices=[0],
                **lora,
            )
            if self._lora_dir:
                self._server.register_lora("voice", self._lora_dir)
        except RuntimeError as error:
            message = str(error)
            if "out of memory" in message.lower() or "KV cache" in message:
                raise WorkerFailure("out_of_memory", message[-1500:], retryable=True) from error
            raise
        self._model_dir = model_dir
        self._timesteps = timesteps
        self._info = self._server.get_model_info()

    def _stop(self) -> None:
        if self._server is not None:
            self._server.stop()
            self._server = None

    def load(self, params: dict[str, Any], context: Context) -> dict[str, Any]:
        model_dir = params.get("model_dir")
        if not model_dir or not os.path.isdir(model_dir):
            raise WorkerFailure("invalid_request", "model_dir does not exist")

        self._lora_dir = params.get("lora_dir")
        if self._lora_dir:
            read_adapter(self._lora_dir)  # fail before the slow start

        started = time.perf_counter()
        context.progress(0.05, "importing PyTorch")
        import torch

        if not torch.cuda.is_available():
            raise WorkerFailure("no_cuda", "PyTorch cannot see a CUDA GPU")
        context.check_cancelled()
        context.progress(0.2, "starting Nano-vLLM")
        self._start(model_dir, int(params.get("inference_timesteps") or 10))
        return {
            "load_seconds": time.perf_counter() - started,
            "sample_rate": int(self._info["output_sample_rate"]),
            "device": torch.cuda.get_device_name(0),
            "dtype": "bfloat16",
            "audio_vae_dtype": "float16",
            "torch_version": torch.__version__,
            "cuda_version": torch.version.cuda,
            "voxcpm_version": "nano-vllm-voxcpm " + importlib.metadata.version("nano-vllm-voxcpm"),
            # TorchDynamo is disabled by Nano-vLLM on Windows.
            "torch_compile": os.name != "nt",
        }

    def synthesize(self, params: dict[str, Any], context: Context) -> dict[str, Any]:
        if self._server is None or self._model_dir is None:
            raise WorkerFailure("not_loaded", "load must be called first")
        request = parse_synthesis(params)

        import numpy as np
        import soundfile as sf

        if request.inference_timesteps != self._timesteps:
            context.progress(0.05, "restarting for a different number of diffusion steps")
            self._start(self._model_dir, request.inference_timesteps)

        reference = None
        if request.reference_path is not None:
            with open(request.reference_path, "rb") as file:
                data = file.read()
            kind = os.path.splitext(request.reference_path)[1].lstrip(".").lower() or "wav"
            reference = self._server.encode_latents(data, kind)

        context.progress(0.1, "generating speech")
        started = time.perf_counter()
        first_audio = None
        chunks = []
        stream = self._server.generate(
            target_text=request.text,
            prompt_latents=reference if request.prompt_text else None,
            prompt_text=request.prompt_text or "",
            ref_audio_latents=reference,
            cfg_value=request.cfg_value,
            seed=request.seed,
            max_generate_length=MAX_GENERATE_STEPS,
            lora_name="voice" if self._lora_dir else None,
        )
        try:
            for chunk in stream:
                if first_audio is None:
                    first_audio = time.perf_counter() - started
                chunks.append(chunk)
                context.check_cancelled()
        except Cancelled:
            # The engine may still hold the abandoned sequence; a fresh process is certain not to.
            self._stop()
            raise
        generate_seconds = time.perf_counter() - started

        if not chunks:
            raise WorkerFailure("bad_audio", "the model returned no audio", retryable=True)
        wav = np.concatenate(chunks).astype(np.float32).reshape(-1)
        if wav.size == 0 or not np.isfinite(wav).all():
            raise WorkerFailure("bad_audio", "the model returned empty or non-finite audio", retryable=True)

        context.progress(0.9, "writing audio")
        sample_rate = int(self._info["output_sample_rate"])
        sf.write(request.output_path, wav, sample_rate, format="WAV", subtype="FLOAT")
        return {
            "sample_rate": sample_rate,
            "samples": int(wav.size),
            "generate_seconds": generate_seconds,
            "first_audio_seconds": first_audio,
            "peak_amplitude": float(np.abs(wav).max()),
        }
