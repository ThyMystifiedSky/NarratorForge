"""Runs the official trainer as its own program, then reports peak GPU memory."""

import runpy
import sys

if __name__ == "__main__":
    import torch

    trainer, config = sys.argv[1], sys.argv[2]
    sys.argv = [trainer, "--config_path", config]
    runpy.run_path(trainer, run_name="__main__")
    print(f"NF peak_allocated_mib={torch.cuda.max_memory_allocated() // 2**20}")
    print(f"NF peak_reserved_mib={torch.cuda.max_memory_reserved() // 2**20}")
