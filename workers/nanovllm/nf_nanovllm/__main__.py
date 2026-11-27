from nf_worker import Worker

from . import __version__
from .engine import Engine


def main() -> None:
    engine = Engine()
    Worker("voxcpm2-nanovllm", __version__, {"load": engine.load, "synthesize": engine.synthesize}).run()


# Nano-vLLM starts its engine with multiprocessing "spawn", which re-imports this module.
if __name__ == "__main__":
    main()
