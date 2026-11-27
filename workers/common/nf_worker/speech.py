"""The `synthesize` parameters shared by every speech worker. Needs no ML packages."""

from __future__ import annotations

import json
import os
from dataclasses import dataclass
from typing import Any

from .runtime import WorkerFailure


@dataclass(frozen=True)
class Synthesis:
    text: str
    output_path: str
    cfg_value: float
    inference_timesteps: int
    seed: int
    reference_path: str | None = None
    prompt_text: str | None = None


def _invalid(message: str) -> WorkerFailure:
    return WorkerFailure("invalid_request", message)


def parse_synthesis(params: dict[str, Any]) -> Synthesis:
    try:
        text = str(params["text"]).strip()
        output_path = str(params["output_path"])
        cfg_value = float(params["cfg_value"])
        timesteps = int(params["inference_timesteps"])
        seed = int(params["seed"])
    except (KeyError, TypeError, ValueError) as error:
        raise _invalid(f"missing or malformed parameter: {error}") from error
    if not text:
        raise _invalid("text must not be empty")
    if not os.path.isabs(output_path):
        raise _invalid("output_path must be absolute")

    voice = (params.get("voice_description") or "").strip()
    if voice:
        # VoxCPM2 voice design: a parenthesised description before the text.
        text = f"({voice}){text}"

    reference = params.get("reference_path")
    if reference is not None and not os.path.isfile(reference):
        raise _invalid("reference audio file does not exist")
    prompt_text = params.get("prompt_text") if reference is not None else None
    return Synthesis(text, output_path, cfg_value, timesteps, seed, reference, prompt_text)


def read_adapter(lora_dir: str) -> dict[str, Any]:
    """The settings an adapter was trained with. Engines assume other ones unless told."""
    weights = os.path.join(lora_dir, "lora_weights.safetensors")
    try:
        with open(os.path.join(lora_dir, "lora_config.json"), encoding="utf-8") as file:
            config = json.load(file)["lora_config"]
        rank = int(config["r"])
    except (OSError, ValueError, KeyError, TypeError) as error:
        raise WorkerFailure("invalid_request", f"the voice's settings cannot be read: {error}") from error
    if rank < 1 or not os.path.isfile(weights):
        raise WorkerFailure("invalid_request", "the voice has no adapter weights")
    return config
