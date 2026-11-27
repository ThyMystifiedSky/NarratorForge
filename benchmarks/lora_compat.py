"""Does a LoRA checkpoint written the way the official trainer writes it load in both engines?

This is a format test, not a quality test: the adapter holds small random values and was not
trained. Run `make` with the official environment, then `nano` with the Nano-vLLM environment:

    workers\\voxcpm\\.venv\\Scripts\\python.exe   benchmarks\\lora_compat.py make --model <dir> --work <dir>
    workers\\nanovllm\\.venv\\Scripts\\python.exe benchmarks\\lora_compat.py nano --model <dir> --work <dir>
"""

from __future__ import annotations

import argparse
import json
import os

TEXT = "The lantern swung once and went out."
RANK = 32
ALPHA = 32
LORA = {"enable_lm": True, "enable_dit": True, "enable_proj": False}
TARGETS = ["q_proj", "v_proj", "k_proj", "o_proj"]


def difference(a, b) -> dict:
    import numpy as np

    n = min(len(a), len(b))
    return {
        "samples": [len(a), len(b)],
        "max_abs_difference": float(np.abs(a[:n] - b[:n]).max()),
    }


def make(model_dir: str, work: str) -> dict:
    import torch
    from safetensors.torch import save_file
    from voxcpm import VoxCPM
    from voxcpm.model.voxcpm2 import LoRAConfig

    config = LoRAConfig(**LORA, r=RANK, alpha=ALPHA)
    model = VoxCPM(
        model_dir,
        zipenhancer_model_path=None,
        enable_denoiser=False,
        optimize=False,
        device="cuda",
        lora_config=config,
    )

    def generate():
        torch.manual_seed(5)
        torch.cuda.manual_seed_all(5)
        return model.generate(text=TEXT, cfg_value=2.0, inference_timesteps=10)

    base = generate()
    generator = torch.Generator(device="cuda").manual_seed(0)
    with torch.no_grad():
        for name, param in model.tts_model.named_parameters():
            if name.endswith("lora_B"):
                noise = torch.randn(param.shape, generator=generator, device="cuda", dtype=param.dtype)
                param.copy_(noise * 0.002)
    adapted = generate()

    # Exactly what save_checkpoint() in the official training script writes.
    checkpoint = os.path.join(work, "checkpoint")
    os.makedirs(checkpoint, exist_ok=True)
    state = {k: v.cpu() for k, v in model.tts_model.state_dict().items() if "lora_" in k}
    save_file(state, os.path.join(checkpoint, "lora_weights.safetensors"))
    with open(os.path.join(checkpoint, "lora_config.json"), "w", encoding="utf-8") as file:
        json.dump({"base_model": model_dir, "lora_config": config.model_dump()}, file, indent=2)

    # Load the file back into zeroed adapters and confirm it reproduces the adapted output.
    model.unload_lora()
    loaded, skipped = model.load_lora(checkpoint)
    reloaded = generate()
    return {
        "tensors_saved": len(state),
        "official_loaded": len(loaded),
        "official_skipped": len(skipped),
        "adapter_changes_output": difference(base, adapted),
        "reloaded_matches_adapted": difference(adapted, reloaded),
    }


def nano(model_dir: str, work: str) -> dict:
    import numpy as np
    import torch
    from nanovllm_voxcpm import VoxCPM
    from nanovllm_voxcpm.models.voxcpm2.config import LoRAConfig
    from nanovllm_voxcpm.models.voxcpm2.lora_loader import load_voxcpm2_lora_checkpoint
    from safetensors import safe_open

    checkpoint = os.path.join(work, "checkpoint")
    with safe_open(os.path.join(checkpoint, "lora_weights.safetensors"), framework="pt") as file:
        tensors = len(list(file.keys()))
    payload = load_voxcpm2_lora_checkpoint(checkpoint)
    # qkv adapters are packed: one module holds a stack of A matrices and a list of B matrices.
    adapters = sum(len(m.lora_b) if isinstance(m.lora_b, list) else 1 for m in payload.modules.values())

    total = torch.cuda.get_device_properties(0).total_memory / 2**20
    server = VoxCPM.from_pretrained(
        model=model_dir,
        inference_timesteps=10,
        max_num_seqs=4,
        max_model_len=2048,
        devices=[0],
        gpu_memory_utilization=min(0.9, 12288 / total),
        lora_config=LoRAConfig(
            **LORA, max_loras=1, max_lora_rank=RANK, target_modules_lm=TARGETS, target_modules_dit=TARGETS
        ),
    )

    def generate(name=None):
        return np.concatenate(list(server.generate(target_text=TEXT, cfg_value=2.0, seed=5, lora_name=name)))

    try:
        base = generate()
        base_again = generate()
        server.register_lora("probe", checkpoint)
        adapted = generate("probe")
    finally:
        server.stop()
    return {
        "tensors_in_file": tensors,
        "adapters_understood": adapters,
        "every_tensor_pair_mapped": adapters * 2 == tensors,
        "same_seed_repeat_without_adapter": difference(base, base_again),
        "adapter_changes_output": difference(base, adapted),
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("step", choices=["make", "nano"])
    parser.add_argument("--model", required=True)
    parser.add_argument("--work", required=True)
    args = parser.parse_args()
    os.makedirs(args.work, exist_ok=True)
    result = (make if args.step == "make" else nano)(args.model, args.work)
    with open(os.path.join(args.work, f"{args.step}.json"), "w", encoding="utf-8") as file:
        json.dump(result, file, indent=2)
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
