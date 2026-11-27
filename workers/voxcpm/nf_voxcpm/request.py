"""Parameter validation, importable without torch so it can be tested on any machine."""

from __future__ import annotations

import os
from dataclasses import dataclass
from typing import Any

from nf_worker import WorkerFailure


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
