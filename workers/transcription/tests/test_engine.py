"""Behaviour that needs neither a GPU nor the model."""

import pytest
from nf_worker import WorkerFailure

from nf_transcription.engine import Engine


def test_transcribe_before_load_is_an_error():
    with pytest.raises(WorkerFailure) as failure:
        Engine().transcribe({}, context=None)
    assert failure.value.code == "not_loaded"


def test_load_rejects_a_missing_model_directory(tmp_path):
    with pytest.raises(WorkerFailure) as failure:
        Engine().load({"model_dir": str(tmp_path / "nope")}, context=None)
    assert failure.value.code == "invalid_request"
