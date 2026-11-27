"""Importing a native library while the host pipe is being read must not hang (Windows)."""

import json
import subprocess
import sys
import textwrap

WORKER = textwrap.dedent(
    """
    from nf_worker import Worker

    def load(params, context):
        import numpy
        import torch

        return {"numpy": numpy.__version__, "torch": torch.__version__}

    Worker("probe", "0", {"load": load}).run()
    """
)


def test_native_imports_finish_with_an_open_stdin_pipe():
    child = subprocess.Popen(
        [sys.executable, "-u", "-c", WORKER],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        text=True,
    )
    try:
        # stdin deliberately stays open: that is what triggered the deadlock.
        child.stdin.write(json.dumps({"type": "hello", "protocol_versions": [1]}) + "\n")
        child.stdin.write(json.dumps({"type": "request", "id": "r", "method": "load", "params": {}}) + "\n")
        child.stdin.flush()
        out, _ = _read_until_result(child)
        assert out["type"] == "result", out
    finally:
        child.kill()
        child.wait()


def _read_until_result(child, timeout=120):
    import threading

    found = {}

    def read():
        for line in child.stdout:
            message = json.loads(line)
            if message["type"] in ("result", "error"):
                found.update(message)
                return

    reader = threading.Thread(target=read, daemon=True)
    reader.start()
    reader.join(timeout)
    assert found, "the worker hung while importing"
    return found, reader
