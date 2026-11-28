"""The training worker without PyTorch or a GPU: a stand-in script plays the official trainer."""

import hashlib
import threading

import pytest
import yaml
from nf_worker.runtime import Cancelled, WorkerFailure

from nf_voxcpm import train, train_entry

# Lines as the official trainer printed them on a real run.
LINE = (
    "[train] step 3: loss/diff: 1.073689, loss/stop: 0.073817, lr: 0.000080, epoch: 0.004872, "
    "grad_norm: 0.070004, log interval: 1.59s"
)


class FakeContext:
    def __init__(self):
        self.metrics, self.messages = [], []
        self.cancelled = threading.Event()

    def check_cancelled(self):
        if self.cancelled.is_set():
            raise Cancelled()

    def progress(self, fraction, message):
        self.messages.append((fraction, message))

    def metric(self, name, value, step=None):
        self.metrics.append((name, value, step))

    def log(self, message, level="info"):
        pass


def test_reads_the_trainers_metric_lines():
    split, step, values = train.parse_line(LINE)
    assert (split, step) == ("train", 3)
    assert values == {
        "loss/diff": 1.073689,
        "loss/stop": 0.073817,
        "lr": 0.00008,
        "epoch": 0.004872,
        "grad_norm": 0.070004,
    }
    assert train.parse_line("[val] step 0: loss/total: 1.145157")[0] == "val"
    assert train.parse_line("[Audio] Generated audio for sample 0: duration=5.60s") is None
    assert train.parse_line("Map: 100%|####| 9853/9853") is None


def parameters(tmp_path, script):
    trainer = tmp_path / "trainer.py"
    trainer.write_text(script, encoding="utf-8")
    dataset = tmp_path / "dataset"
    dataset.mkdir()
    for name in ("train.jsonl", "validation.jsonl"):
        (dataset / name).write_text("{}\n", encoding="utf-8")
    return {
        "trainer": str(trainer),
        "trainer_sha256": hashlib.sha256(trainer.read_bytes()).hexdigest(),
        "model_dir": str(tmp_path),
        "dataset_dir": str(dataset),
        "output_dir": str(tmp_path / "out"),
        "cache_dir": str(tmp_path / "cache"),
        "steps": 4,
        "batch_size": 2,
        "grad_accum_steps": 8,
        "learning_rate": 1e-5,
        "lora_rank": 32,
        "lora_alpha": 32,
        "save_interval": 2,
        "valid_interval": 2,
    }


# Stands in for the entry script: "trains" by printing lines and writing a checkpoint.
GOOD = """
import json, os, sys, yaml
config = yaml.safe_load(open(sys.argv[1], encoding="utf-8"))
assert isinstance(config["learning_rate"], float), "YAML must read the rate as a number"
assert os.path.isfile(config["train_manifest"]) and os.getcwd() == os.path.dirname(config["train_manifest"])
assert os.environ["HF_HUB_OFFLINE"] == "1"
for step in range(config["num_iters"]):
    print(f"[train] step {step}: loss/diff: {1.0 - step / 10}, lr: 0.000010", flush=True)
folder = os.path.join(config["save_path"], "latest")
os.makedirs(folder)
json.dump({"step": config["num_iters"]}, open(os.path.join(folder, "training_state.json"), "w"))
print("NF peak_reserved_mib=19036")
"""


@pytest.fixture(autouse=True)
def plain_entry(monkeypatch):
    # Run the stand-in directly instead of through the torch-importing entry script.
    monkeypatch.setattr(train, "command", lambda trainer, config: [train.sys.executable, trainer, config])


def test_reports_metrics_progress_and_the_checkpoint(tmp_path):
    context = FakeContext()
    result = train.train(parameters(tmp_path, GOOD), context)
    assert result["steps_done"] == 4
    assert result["checkpoint"].endswith("latest")
    assert result["peak_reserved_mib"] == 19036
    assert ("train/loss/diff", 1.0, 0) in context.metrics
    assert context.messages[-1] == (1.0, "step 4 of 4")


@pytest.mark.parametrize("batch_size", [1, 2, 8])
def test_a_larger_batch_does_not_drop_longer_clips(tmp_path, batch_size):
    # The trainer silently drops clips longer than max_batch_tokens // batch_size.
    params = parameters(tmp_path, GOOD) | {"batch_size": batch_size}
    (tmp_path / "out").mkdir()
    with open(train.write_config(params), encoding="utf-8") as file:
        config = yaml.safe_load(file)
    assert config["max_batch_tokens"] // config["batch_size"] == 4096


def test_pytorch_is_kept_within_the_memory_that_is_free():
    gib = 1 << 30
    assert train_entry.memory_fraction(30 * gib, 32 * gib) == 0.85
    # Another program holds 12 GiB: stay inside the rest, with a GiB to spare.
    assert train_entry.memory_fraction(20 * gib, 32 * gib) == 19 / 32
    assert train_entry.memory_fraction(0, 32 * gib) == 0.05


def test_an_altered_trainer_is_refused(tmp_path):
    params = parameters(tmp_path, GOOD)
    params["trainer_sha256"] = "0" * 64
    with pytest.raises(WorkerFailure) as failure:
        train.train(params, FakeContext())
    assert failure.value.code == "invalid_request"


def test_failures_carry_the_trainers_last_words(tmp_path):
    script = "print('CUDA out of memory. Tried to allocate 2 GiB')\nraise SystemExit(1)\n"
    with pytest.raises(WorkerFailure) as failure:
        train.train(parameters(tmp_path, script), FakeContext())
    assert failure.value.code == "out_of_memory"
    assert "does not quantize" in str(failure.value)


def test_cancelling_stops_the_trainer(tmp_path):
    context = FakeContext()
    script = "import time\nprint('[train] step 0: loss/diff: 1.0', flush=True)\ntime.sleep(60)\n"
    threading.Timer(1.0, context.cancelled.set).start()
    with pytest.raises(Cancelled):
        train.train(parameters(tmp_path, script), context)
