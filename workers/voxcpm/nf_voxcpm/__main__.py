from nf_worker import Worker

from . import __version__
from .engine import Engine


def main() -> None:
    engine = Engine()
    Worker(
        "voxcpm2-native",
        __version__,
        {"load": engine.load, "synthesize": engine.synthesize},
        gpu_memory_reserved_mib=engine.reserved_mib,
    ).run()


if __name__ == "__main__":
    main()
