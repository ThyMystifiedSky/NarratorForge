from nf_worker import Worker

from . import __version__
from .engine import Engine


def main() -> None:
    engine = Engine()
    Worker("transcription", __version__, {"load": engine.load, "transcribe": engine.transcribe}).run()


if __name__ == "__main__":
    main()
