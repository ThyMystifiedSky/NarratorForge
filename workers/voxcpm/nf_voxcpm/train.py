"""Training worker: runs the official VoxCPM trainer and reports what it prints.

Run as `python -m nf_voxcpm.train`. This process imports no ML library; the trainer runs as
a child, so cancelling is stopping that child and CUDA memory goes with it.
"""

from __future__ import annotations

import collections
import hashlib
import json
import os
import queue
import re
import subprocess
import sys
import threading
import time
from typing import Any

from nf_worker import Context, Worker, WorkerFailure

from . import __version__

LINE = re.compile(r"\[(train|val)\] step (\d+): (.*)")
PEAK = re.compile(r"NF peak_(allocated|reserved)_mib=(\d+)")
OOM_ADVICE = (
    "CUDA ran out of memory during training. NarratorForge does not quantize or lower precision to "
    "compensate. Close other GPU applications, or lower the batch size."
)


def parse_line(line: str) -> tuple[str, int, dict[str, float]] | None:
    """`[train] step 3: loss/diff: 1.07, lr: 0.0001, ...` as split, step and numbers."""
    found = LINE.search(line)
    if not found:
        return None
    values = {}
    for part in found[3].split(", "):
        name, _, number = part.partition(": ")
        try:
            values[name] = float(number)
        except ValueError:
            continue  # "log interval: 1.59s" and the like
    return found[1], int(found[2]), values


def command(trainer: str, config: str) -> list[str]:
    entry = os.path.join(os.path.dirname(os.path.abspath(__file__)), "train_entry.py")
    return [sys.executable, "-I", "-u", "-X", "utf8", entry, trainer, config]


# Longest clip kept, in the trainer's tokens. It drops clips over max_batch_tokens divided by the
# batch size, so the budget has to grow with the batch.
MAX_CLIP_TOKENS = 4096


def write_config(params: dict[str, Any]) -> str:
    import yaml

    dataset = params["dataset_dir"]
    output = params["output_dir"]
    config = {
        "pretrained_path": params["model_dir"],
        "train_manifest": os.path.join(dataset, "train.jsonl"),
        "val_manifest": os.path.join(dataset, "validation.jsonl"),
        "sample_rate": 16000,
        "out_sample_rate": 48000,
        "batch_size": params["batch_size"],
        "grad_accum_steps": params["grad_accum_steps"],
        "num_workers": 2,
        "num_iters": params["steps"],
        "max_steps": params["steps"],
        "log_interval": 1,
        "valid_interval": params["valid_interval"],
        "save_interval": params["save_interval"],
        "learning_rate": float(params["learning_rate"]),
        "weight_decay": 0.01,
        "warmup_steps": min(100, max(1, params["steps"] // 10)),
        "max_batch_tokens": MAX_CLIP_TOKENS * params["batch_size"],
        "max_grad_norm": 1.0,
        "save_path": os.path.join(output, "checkpoints"),
        "tensorboard": os.path.join(output, "logs"),
        "lambdas": {"loss/diff": 1.0, "loss/stop": 1.0},
        "lora": {
            "enable_lm": True,
            "enable_dit": True,
            "enable_proj": False,
            "r": params["lora_rank"],
            "alpha": params["lora_alpha"],
            "dropout": 0.0,
        },
    }
    # An empty validation set would make the trainer fail.
    if os.path.getsize(config["val_manifest"]) == 0:
        config["val_manifest"] = ""
    path = os.path.join(output, "config.yaml")
    with open(path, "w", encoding="utf-8") as file:
        yaml.safe_dump(config, file, sort_keys=False, allow_unicode=True)
    return path


def steps_done(output: str) -> tuple[int, str | None]:
    latest = os.path.join(output, "checkpoints", "latest")
    try:
        with open(os.path.join(latest, "training_state.json"), encoding="utf-8") as file:
            return int(json.load(file)["step"]), latest
    except (OSError, ValueError, KeyError):
        return 0, None


def train(params: dict[str, Any], context: Context) -> dict[str, Any]:
    trainer = params.get("trainer", "")
    if not os.path.isfile(trainer):
        raise WorkerFailure("invalid_request", "the VoxCPM trainer is not installed")
    with open(trainer, "rb") as file:
        if hashlib.sha256(file.read()).hexdigest() != params.get("trainer_sha256"):
            raise WorkerFailure("invalid_request", "the VoxCPM trainer does not match its pinned hash")
    dataset = params["dataset_dir"]
    for name in ("train.jsonl", "validation.jsonl"):
        if not os.path.isfile(os.path.join(dataset, name)):
            raise WorkerFailure("invalid_request", f"the exported dataset has no {name}")
    os.makedirs(params["output_dir"], exist_ok=True)
    os.makedirs(params["cache_dir"], exist_ok=True)
    config = write_config(params)

    # Nothing may be downloaded or uploaded, and caches of the book text stay in our folder.
    environment = dict(
        os.environ,
        HF_HUB_OFFLINE="1",
        HF_DATASETS_OFFLINE="1",
        TRANSFORMERS_OFFLINE="1",
        HF_HOME=os.path.join(params["cache_dir"], "hf"),
        HF_DATASETS_CACHE=os.path.join(params["cache_dir"], "datasets"),
        WANDB_MODE="disabled",
    )
    started = time.perf_counter()
    context.progress(0.0, "loading the model and dataset")
    process = subprocess.Popen(
        command(trainer, config),
        cwd=dataset,  # manifests name clips relative to the dataset folder
        env=environment,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        encoding="utf-8",
        errors="replace",
    )
    lines: queue.Queue[str | None] = queue.Queue()

    def read() -> None:
        assert process.stdout is not None
        for line in process.stdout:
            lines.put(line.rstrip())
        lines.put(None)

    threading.Thread(target=read, daemon=True).start()
    tail: collections.deque[str] = collections.deque(maxlen=30)
    peaks: dict[str, int] = {}
    total = params["steps"]
    log_path = os.path.join(params["output_dir"], "trainer-output.log")
    try:
        with open(log_path, "a", encoding="utf-8") as log:
            while True:
                context.check_cancelled()
                try:
                    line = lines.get(timeout=0.25)
                except queue.Empty:
                    continue
                if line is None:
                    break
                log.write(line + "\n")
                if found := PEAK.search(line):
                    peaks[f"peak_{found[1]}_mib"] = int(found[2])
                parsed = parse_line(line)
                if not parsed:
                    # The parameter listing the trainer prints is noise in an error report.
                    if line and not line.endswith((" True", " False")):
                        tail.append(line)
                    continue
                split, step, values = parsed
                for name, value in values.items():
                    if value == value and abs(value) != float("inf"):
                        context.metric(f"{split}/{name}", value, step)
                if split == "train":
                    context.progress(min(1.0, (step + 1) / total), f"step {step + 1} of {total}")
        code = process.wait()
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()

    if code != 0:
        report = "\n".join(tail)
        if "out of memory" in report.lower():
            raise WorkerFailure("out_of_memory", OOM_ADVICE, retryable=False)
        raise WorkerFailure("internal", f"the trainer stopped with code {code}:\n{report[-2000:]}")
    done, checkpoint = steps_done(params["output_dir"])
    if checkpoint is None:
        raise WorkerFailure("internal", "the trainer finished without writing a checkpoint")
    return {
        "steps_done": done,
        "checkpoint": checkpoint,
        "seconds": time.perf_counter() - started,
        "peak_allocated_mib": peaks.get("peak_allocated_mib"),
        "peak_reserved_mib": peaks.get("peak_reserved_mib"),
    }


def main() -> None:
    Worker("voxcpm-training", __version__, {"train": train}).run()


if __name__ == "__main__":
    main()
