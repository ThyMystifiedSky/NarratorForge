"""Stands in for the speech and transcription workers: same protocol and methods.

What the fake "said" is written beside the WAV, and the fake transcriber "hears" it from there.
"""

import os
import re
import struct
import sys
import time
import wave

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "..", "..", "workers", "common"))

from nf_worker import Context, Worker, WorkerFailure  # noqa: E402


def load(params: dict, _context: Context) -> dict:
    lora = params.get("lora_dir")
    if lora and not os.path.isfile(os.path.join(lora, "lora_weights.safetensors")):
        raise WorkerFailure("invalid_request", "the voice has no adapter weights")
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
    # "stutter once" repeats the text only for the first seed, "stutter always" every time.
    # A voice description can ask for it too: designing a voice always says the same sample.
    stutter = "stutter always" in f"{text} {params.get('voice_description') or ''}" or (
        "stutter once" in text and params["seed"] == 100
    )
    said_text = f"{text} {text}" if stutter else text
    # The invented name "Tarvel" comes out as "Tarville" until a person asks for a new take
    # of the passage, except that a passage opening with it loses its first sound unless
    # something comes before it.
    asked = re.search(r"-(\d+)\.take\d+\.wav\.partial$", params["output_path"])
    if said_text.startswith("Tarvel"):
        said_text = "Arvel" + said_text[len("Tarvel") :]
    elif asked is None or asked.group(1) == "0":
        said_text = said_text.replace("Tarvel", "Tarville")
    with open(params["output_path"] + ".said", "w", encoding="utf-8") as said:
        said.write(said_text)
    record = kept_record(params["output_path"])
    os.makedirs(os.path.dirname(record), exist_ok=True)
    with open(record, "w", encoding="utf-8") as said:
        said.write(said_text)
    if params.get("prompt_text"):
        with open(record + ".reference", "w", encoding="utf-8") as reference:
            reference.write(params["prompt_text"])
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


def train(params: dict, context: Context) -> dict:
    """Writes checkpoints like the trainer. At 999 steps the first attempt hangs."""
    checkpoints = os.path.join(params["output_dir"], "checkpoints")
    first = not os.path.isdir(checkpoints)

    def save(step):
        folder = os.path.join(checkpoints, f"step_{step:07d}")
        os.makedirs(folder, exist_ok=True)
        with open(os.path.join(folder, "lora_weights.safetensors"), "wb") as file:
            file.write(b"weights")

    context.metric("train/loss/diff", 1.1, 0)
    context.metric("train/lr", 0.0001, 0)
    context.metric("val/loss/total", 1.2, 0)
    context.progress(0.1, "step 1")
    save(0)
    if first and params["steps"] == 999:
        while True:
            context.check_cancelled()
            time.sleep(0.02)
    save(params["steps"])
    return {
        "steps_done": params["steps"],
        "checkpoint": checkpoints,
        "seconds": 0.1,
        "peak_allocated_mib": 1,
        "peak_reserved_mib": 1,
    }


# What the fake hears in recordings: one story for clips over 10 s, another for shorter ones.
LONG = "The ferry left the quay at dawn. Nobody on board had slept at all."
SHORT = "By noon the fog had lifted. The captain lit his pipe."


def narrate(path: str) -> dict:
    with wave.open(path, "rb") as audio:
        seconds = audio.getnframes() / audio.getframerate()
    story = (LONG if seconds > 10 else SHORT).split()
    words = [
        {"text": w, "start_secs": 0.2 + i * 0.5, "end_secs": 0.6 + i * 0.5, "confidence": 0.9}
        for i, w in enumerate(story)
    ]
    text = " ".join(story)
    reply = {"text": text, "language": "en", "duration_secs": seconds}
    return reply | {"words": words, "transcribe_seconds": 0.0}


def kept_record(path: str) -> str:
    """Where what a take said is remembered once the take is renamed to its final name,
    outside the folder of audio files so that it is not counted as one."""
    name = re.sub(r"\.take\d+\.wav\.partial$", ".wav", os.path.basename(path))
    return os.path.join(os.path.dirname(os.path.dirname(path)), ".fake-said", name + ".said")


def transcribe(params: dict, _context: Context) -> dict:
    path = params["audio_path"]
    fresh = os.path.exists(path + ".said")
    sidecar = path + ".said" if fresh else kept_record(path)
    if not os.path.exists(sidecar):
        return narrate(path)
    with open(sidecar, encoding="utf-8") as said:
        text = said.read()
    if fresh:
        os.remove(sidecar)
    if "deaf transcriber" in text:
        raise WorkerFailure("internal", "simulated transcription failure")
    # "mumbles once" is misheard in every new take and heard right when listened to again.
    if "mumbles once" in text and fresh:
        text = text.replace("mumbles once", "fumbles on some")
    # The invented name is heard as ordinary words unless the recognizer was told it.
    if "Esmira" not in (params.get("hotwords") or "").split():
        text = text.replace("Esmira", "his Mira")
    words = [
        {"text": w, "start_secs": i * 0.3, "end_secs": i * 0.3 + 0.25, "confidence": 0.9}
        for i, w in enumerate(text.split())
    ]
    return {"text": text, "language": "en", "duration_secs": 0.1, "words": words, "transcribe_seconds": 0.0}


Worker(
    "fake-voxcpm",
    "0",
    {"load": load, "synthesize": synthesize, "train": train, "transcribe": transcribe},
    heartbeat_seconds=0.2,
).run()
