"""Test double that speaks the real protocol through the real nf_worker runtime."""

import os
import sys
import time

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "..", "..", "workers", "common"))

from nf_worker import Context, Worker, WorkerFailure  # noqa: E402


def echo(params: dict, context: Context) -> dict:
    print("library noise on stdout must not corrupt the protocol")
    os.write(1, b"native noise on fd 1\n")
    context.progress(0.5, "halfway")
    context.log("a log line\x1b[31m")
    return {"echo": params}


def cooperative(_params: dict, context: Context) -> dict:
    context.progress(0.0, "started")
    while True:
        context.check_cancelled()
        time.sleep(0.02)


def stubborn(_params: dict, context: Context) -> dict:
    context.progress(0.0, "started")
    time.sleep(60)
    return {}


def crash(_params: dict, _context: Context) -> dict:
    print("about to crash: simulated segfault", file=sys.stderr, flush=True)
    os._exit(3)


def fail(_params: dict, _context: Context) -> dict:
    raise WorkerFailure("out_of_memory", "simulated OOM", retryable=True)


Worker(
    "fake",
    "0.0.0",
    {"echo": echo, "cooperative": cooperative, "stubborn": stubborn, "crash": crash, "fail": fail},
    heartbeat_seconds=0.2,
).run()
