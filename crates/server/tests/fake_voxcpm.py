"""Stands in for the VoxCPM2 worker: same protocol and methods, writes a tiny 48 kHz WAV."""

import os
import struct
import sys
import time
import wave

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "..", "..", "workers", "common"))

from nf_worker import Context, Worker, WorkerFailure  # noqa: E402


def load(_params: dict, _context: Context) -> dict:
    return {
        "load_seconds": 0.01,
        "sample_rate": 48000,
        "device": "fake",
        "dtype": "bfloat16",
        "audio_vae_dtype": "float32",
        "torch_version": "0",
        "cuda_version": "0",
        "voxcpm_version": "0",
        "torch_compile": False,
        "allocated_mib": 0,
        "reserved_mib": 0,
    }


def synthesize(params: dict, context: Context) -> dict:
    text = params["text"]
    if "please fail" in text:
        raise WorkerFailure("out_of_memory", "simulated out of memory", retryable=True)
    if "please hang" in text:
        while True:
            context.check_cancelled()
            time.sleep(0.02)
    context.progress(0.5, "generating speech")
    with wave.open(params["output_path"], "wb") as out:
        out.setnchannels(1)
        out.setsampwidth(2)
        out.setframerate(48000)
        out.writeframes(struct.pack("<4800h", *([0] * 4800)))
    return {
        "sample_rate": 48000,
        "samples": 4800,
        "generate_seconds": 0.01,
        "peak_amplitude": 0.0,
        "peak_allocated_mib": 1,
        "peak_reserved_mib": 1,
    }


Worker("fake-voxcpm", "0", {"load": load, "synthesize": synthesize}, heartbeat_seconds=0.2).run()
