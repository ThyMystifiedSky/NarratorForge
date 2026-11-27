from __future__ import annotations

import json
import os
import queue
import sys
import threading
import traceback
from collections.abc import Callable
from typing import Any, TextIO

PROTOCOL_VERSION = 1


class Cancelled(Exception):
    """Raised by a handler that noticed its request was cancelled."""


class WorkerFailure(Exception):
    """An error with a stable code the host can act on."""

    def __init__(self, code: str, message: str, retryable: bool = False) -> None:
        super().__init__(message)
        self.code = code
        self.retryable = retryable


class Context:
    def __init__(self, worker: Worker, request_id: str, cancelled: threading.Event) -> None:
        self._worker = worker
        self.request_id = request_id
        self._cancelled = cancelled

    def check_cancelled(self) -> None:
        if self._cancelled.is_set():
            raise Cancelled()

    def progress(self, fraction: float, message: str) -> None:
        self._worker.send(
            {"type": "progress", "id": self.request_id, "fraction": fraction, "message": message}
        )

    def log(self, message: str, level: str = "info") -> None:
        self._worker.send({"type": "log", "level": level, "message": message, "id": self.request_id})

    def metric(self, name: str, value: float, step: int | None = None) -> None:
        message: dict[str, Any] = {"type": "metric", "id": self.request_id, "name": name, "value": value}
        if step is not None:
            message["step"] = step
        self._worker.send(message)


Handler = Callable[[dict[str, Any], Context], dict[str, Any]]


def claim_stdout() -> TextIO:
    """Reserve the real stdout for protocol messages and point everything else at stderr.

    This covers `print` in Python and writes to file descriptor 1 from native libraries.
    """
    protocol = os.fdopen(os.dup(1), "w", encoding="utf-8", newline="\n")
    sys.stdout.flush()
    os.dup2(2, 1)
    sys.stdout = sys.stderr
    return protocol


def claim_stdin() -> TextIO:
    """Move the host pipe off file descriptor 0 and leave an empty stdin behind.

    A thread blocked reading a pipe on Windows deadlocks any DLL that inspects the standard
    input handle while loading, which importing NumPy or PyTorch does.
    """
    protocol = os.fdopen(os.dup(0), encoding="utf-8")
    null = os.open(os.devnull, os.O_RDONLY)
    os.dup2(null, 0)
    os.close(null)
    return protocol


class Worker:
    def __init__(
        self,
        name: str,
        version: str,
        handlers: dict[str, Handler],
        *,
        heartbeat_seconds: float = 2.0,
        gpu_memory_reserved_mib: Callable[[], int | None] = lambda: None,
        stdin: TextIO | None = None,
        stdout: TextIO | None = None,
    ) -> None:
        self.name = name
        self.version = version
        self.handlers = handlers
        self._heartbeat_seconds = heartbeat_seconds
        self._gpu_memory = gpu_memory_reserved_mib
        self._stdin = stdin
        self._stdout = stdout
        self._write_lock = threading.Lock()
        self._requests: queue.Queue[dict[str, Any] | None] = queue.Queue()
        self._cancel_lock = threading.Lock()
        self._cancel_events: dict[str, threading.Event] = {}
        self._busy = False
        self._stopping = threading.Event()

    def send(self, message: dict[str, Any]) -> None:
        assert self._stdout is not None
        line = json.dumps(message, ensure_ascii=False, allow_nan=False)
        with self._write_lock:
            self._stdout.write(line + "\n")
            self._stdout.flush()

    def run(self) -> None:
        """Serve requests until shutdown or until the host closes stdin."""
        if self._stdout is None:
            self._stdout = claim_stdout()
        if self._stdin is None:
            self._stdin = claim_stdin()

        if not self._handshake():
            return
        threading.Thread(target=self._read, daemon=True).start()
        threading.Thread(target=self._heartbeat, daemon=True).start()
        try:
            # Handlers run on the main thread: CUDA and signal handling expect it.
            while (request := self._requests.get()) is not None:
                self._handle(request)
        finally:
            self._stopping.set()

    def _handshake(self) -> bool:
        assert self._stdin is not None
        line = self._stdin.readline()
        if not line:
            return False
        hello = json.loads(line)
        if hello.get("type") != "hello" or PROTOCOL_VERSION not in hello.get("protocol_versions", []):
            self.send(
                {
                    "type": "error",
                    "code": "protocol_mismatch",
                    "message": f"worker supports protocol {PROTOCOL_VERSION} only",
                    "retryable": False,
                }
            )
            return False
        self.send(
            {
                "type": "ready",
                "protocol_version": PROTOCOL_VERSION,
                "worker": self.name,
                "worker_version": self.version,
                "methods": sorted(self.handlers),
                "pid": os.getpid(),
            }
        )
        return True

    def _read(self) -> None:
        assert self._stdin is not None
        try:
            for line in self._stdin:
                if not line.strip():
                    continue
                try:
                    message = json.loads(line)
                    kind = message["type"]
                    if kind == "request":
                        with self._cancel_lock:
                            self._cancel_events[message["id"]] = threading.Event()
                        self._requests.put(message)
                    elif kind == "cancel":
                        with self._cancel_lock:
                            event = self._cancel_events.get(message["id"])
                        if event:
                            event.set()
                    elif kind == "shutdown":
                        break
                except (ValueError, KeyError, TypeError) as error:
                    print(f"ignoring malformed host message: {error}", file=sys.stderr)
        finally:
            # End of input means the host is gone: stop in-flight work too.
            with self._cancel_lock:
                for event in self._cancel_events.values():
                    event.set()
            self._requests.put(None)

    def _heartbeat(self) -> None:
        while not self._stopping.wait(self._heartbeat_seconds):
            message: dict[str, Any] = {"type": "heartbeat", "busy": self._busy}
            reserved = self._gpu_memory()
            if reserved is not None:
                message["gpu_memory_reserved_mib"] = reserved
            try:
                self.send(message)
            except (OSError, ValueError):
                return

    def _handle(self, request: dict[str, Any]) -> None:
        request_id = request["id"]
        with self._cancel_lock:
            cancelled = self._cancel_events.setdefault(request_id, threading.Event())
        context = Context(self, request_id, cancelled)
        self._busy = True
        try:
            handler = self.handlers.get(request["method"])
            if handler is None:
                raise WorkerFailure("unknown_method", f"unknown method {request['method']!r}")
            context.check_cancelled()
            data = handler(request.get("params") or {}, context)
            context.check_cancelled()
            self.send({"type": "result", "id": request_id, "data": data})
        except Cancelled:
            self._fail(request_id, "cancelled", "cancelled", False)
        except WorkerFailure as failure:
            self._fail(request_id, failure.code, str(failure), failure.retryable)
        except Exception as error:  # noqa: BLE001 - every failure must reach the host
            traceback.print_exc(file=sys.stderr)
            self._fail(request_id, "internal", f"{type(error).__name__}: {error}", False)
        finally:
            self._busy = False
            with self._cancel_lock:
                self._cancel_events.pop(request_id, None)

    def _fail(self, request_id: str, code: str, message: str, retryable: bool) -> None:
        self.send(
            {"type": "error", "id": request_id, "code": code, "message": message, "retryable": retryable}
        )
