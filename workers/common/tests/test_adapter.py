import json

import pytest

from nf_worker import WorkerFailure
from nf_worker.speech import read_adapter


def test_reads_the_settings_an_adapter_was_trained_with(tmp_path):
    config = {"r": 32, "alpha": 32, "enable_lm": True}
    (tmp_path / "lora_config.json").write_text(json.dumps({"lora_config": config}), encoding="utf-8")
    with pytest.raises(WorkerFailure):  # no weights yet
        read_adapter(str(tmp_path))
    (tmp_path / "lora_weights.safetensors").write_bytes(b"w")
    assert read_adapter(str(tmp_path)) == config


def test_a_folder_without_settings_is_refused(tmp_path):
    with pytest.raises(WorkerFailure) as failure:
        read_adapter(str(tmp_path))
    assert failure.value.code == "invalid_request"
