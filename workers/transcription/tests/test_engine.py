"""Behaviour that needs neither a GPU nor the model."""

from types import SimpleNamespace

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


class FakeContext:
    def check_cancelled(self):
        pass

    def progress(self, fraction, message):
        pass


class FakeRecognizer:
    def __init__(self):
        self.calls = []

    def transcribe(self, audio, **options):
        self.calls.append(options)
        return [], SimpleNamespace(language="en", duration=1.0)


@pytest.mark.parametrize("skip_silence", [True, False])
def test_only_long_recordings_are_transcribed_in_batches(tmp_path, monkeypatch, skip_silence):
    one_at_a_time, batched = FakeRecognizer(), FakeRecognizer()
    monkeypatch.setattr("faster_whisper.BatchedInferencePipeline", lambda model: batched)  # no GPU
    audio = tmp_path / "a.wav"
    audio.write_bytes(b"x")
    engine = Engine()
    engine._model = one_at_a_time
    engine.transcribe({"audio_path": str(audio), "skip_silence": skip_silence}, FakeContext())
    used, unused = (batched, one_at_a_time) if skip_silence else (one_at_a_time, batched)
    assert len(used.calls) == 1 and not unused.calls
    assert used.calls[0]["word_timestamps"] is True
    assert used.calls[0].get("batch_size") == (8 if skip_silence else None)
    # A check on generated speech must hear everything, repeats included.
    assert used.calls[0]["vad_filter"] is skip_silence
    assert "hotwords" not in used.calls[0]


def test_names_are_passed_as_hotwords(tmp_path):
    recognizer = FakeRecognizer()
    audio = tmp_path / "a.wav"
    audio.write_bytes(b"x")
    engine = Engine()
    engine._model = recognizer
    engine.transcribe({"audio_path": str(audio), "hotwords": " Stormwarden Esmira "}, FakeContext())
    assert recognizer.calls[0]["hotwords"] == "Stormwarden Esmira"
