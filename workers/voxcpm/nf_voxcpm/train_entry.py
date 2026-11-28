"""Runs the official trainer as its own program, then reports peak GPU memory."""

import runpy
import sys

# Most of the card PyTorch may reserve, and what is left free for everything else.
MAX_FRACTION = 0.85
HEADROOM_BYTES = 1 << 30


def memory_fraction(free_bytes: int, total_bytes: int) -> float:
    """The share of the card PyTorch may reserve, from what is free when training starts.

    Without a limit its cache grows past the card and Windows pages it into system memory,
    which made single steps take three times as long. With one, cached memory is reused first.
    It changes nothing about precision.
    """
    return min(MAX_FRACTION, max(0.05, (free_bytes - HEADROOM_BYTES) / total_bytes))


if __name__ == "__main__":
    import torch

    trainer, config = sys.argv[1], sys.argv[2]
    torch.cuda.set_per_process_memory_fraction(memory_fraction(*torch.cuda.mem_get_info()))
    sys.argv = [trainer, "--config_path", config]
    runpy.run_path(trainer, run_name="__main__")
    print(f"NF peak_allocated_mib={torch.cuda.max_memory_allocated() // 2**20}")
    print(f"NF peak_reserved_mib={torch.cuda.max_memory_reserved() // 2**20}")
