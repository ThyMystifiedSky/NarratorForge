import io
import json
import threading
from pathlib import Path

from nf_worker import PROTOCOL_VERSION, Context, Worker, WorkerFailure

FIXTURES = Path(__file__).parents[3] / "contracts" / "fixtures" / "protocol_v1.jsonl"


def fixtures():
    return [json.loads(line) for line in FIXTURES.read_text(encoding="utf-8").splitlines() if line.strip()]


class Stdout(io.StringIO):
    """Signals once every request has been answered."""

    def __init__(self, expected):
        super().__init__()
        self.pending = expected
        self.answered = threading.Event()

    def write(self, text):
        written = super().write(text)
        if json.loads(text)["type"] in ("result", "error"):
            self.pending -= 1
            if self.pending <= 0:
                self.answered.set()
        return written


class Stdin:
    """Stays open until the replies arrive, like a live host, unless told to close early."""

    def __init__(self, messages, stdout, hold_open):
        self.lines = [json.dumps(m) + "\n" for m in messages]
        self.stdout = stdout
        self.hold_open = hold_open

    def readline(self):
        return self.lines.pop(0)

    def __iter__(self):
        yield from self.lines
        if self.hold_open:
            self.stdout.answered.wait(5)


def run(handlers, *messages, hold_open=True):
    stdout = Stdout(sum(m["type"] == "request" for m in messages))
    stdin = Stdin(messages, stdout, hold_open)
    Worker("t", "1", handlers, heartbeat_seconds=60, stdin=stdin, stdout=stdout).run()
    return [json.loads(line) for line in stdout.getvalue().splitlines()]


HELLO = {"type": "hello", "protocol_versions": [PROTOCOL_VERSION]}


def request(method, request_id="r1"):
    return {"type": "request", "id": request_id, "method": method, "params": {"a": 1}}


def test_emitted_messages_match_contract_field_names():
    allowed = {e["message"]["type"]: set(e["message"]) for e in fixtures() if e["from"] == "worker"}

    def chatty(params, context: Context):
        context.progress(0.5, "p")
        context.log("l")
        context.metric("loss", 1.0, step=1)
        return params

    out = run({"go": chatty}, HELLO, request("go"))
    assert [m["type"] for m in out] == ["ready", "progress", "log", "metric", "result"]
    for message in out:
        assert set(message) <= allowed[message["type"]] | {"id"}, message
    assert out[-1] == {"type": "result", "id": "r1", "data": {"a": 1}}


def test_version_mismatch_is_reported():
    out = run({}, {"type": "hello", "protocol_versions": [999]})
    assert out[0]["code"] == "protocol_mismatch"


def test_failures_become_typed_errors():
    def oom(params, context):
        raise WorkerFailure("out_of_memory", "no memory", retryable=True)

    def boom(params, context):
        raise RuntimeError("surprise")

    out = run({"oom": oom, "boom": boom}, HELLO, request("oom", "a"), request("boom", "b"), request("x", "c"))
    codes = {m["id"]: (m["code"], m["retryable"]) for m in out if m["type"] == "error"}
    assert codes == {"a": ("out_of_memory", True), "b": ("internal", False), "c": ("unknown_method", False)}


def test_cancel_message_stops_a_cooperative_handler():
    def wait(params, context: Context):
        while True:
            context.check_cancelled()

    out = run({"wait": wait}, HELLO, request("wait"), {"type": "cancel", "id": "r1"})
    assert (out[-1]["type"], out[-1]["code"]) == ("error", "cancelled")


def test_closing_stdin_cancels_in_flight_work():
    def wait(params, context: Context):
        while True:
            context.check_cancelled()

    out = run({"wait": wait}, HELLO, request("wait"), hold_open=False)
    assert out[-1]["code"] == "cancelled"
