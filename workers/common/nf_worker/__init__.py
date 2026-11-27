"""NarratorForge worker side of the stdio protocol (contracts/worker-protocol.md).

Standard library only, so every engine environment can depend on it.
"""

from .runtime import Cancelled, Context, Worker, WorkerFailure

PROTOCOL_VERSION = 1

__all__ = ["PROTOCOL_VERSION", "Cancelled", "Context", "Worker", "WorkerFailure"]
