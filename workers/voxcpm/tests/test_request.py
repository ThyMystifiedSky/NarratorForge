import os

import pytest
from nf_worker import WorkerFailure

from nf_voxcpm.engine import Engine
from nf_voxcpm.request import parse_synthesis


def params(tmp_path, **extra):
    return {
        "text": " Hello ",
        "output_path": str(tmp_path / "out.wav"),
        "cfg_value": 2.0,
        "inference_timesteps": 10,
        "seed": 7,
        **extra,
    }


def test_voice_description_becomes_a_prefix(tmp_path):
    parsed = parse_synthesis(params(tmp_path, voice_description=" calm narrator "))
    assert parsed.text == "(calm narrator)Hello"


def test_prompt_text_is_ignored_without_reference(tmp_path):
    assert parse_synthesis(params(tmp_path, prompt_text="x")).prompt_text is None


@pytest.mark.parametrize(
    "bad",
    [
        {"text": "  "},
        {"output_path": os.path.join("relative", "out.wav")},
        {"seed": "abc"},
        {"reference_path": "does-not-exist.wav"},
    ],
)
def test_rejects_bad_parameters(tmp_path, bad):
    with pytest.raises(WorkerFailure) as failure:
        parse_synthesis(params(tmp_path, **bad))
    assert failure.value.code == "invalid_request"


def test_synthesize_before_load_is_an_error(tmp_path):
    with pytest.raises(WorkerFailure) as failure:
        Engine().synthesize(params(tmp_path), context=None)
    assert failure.value.code == "not_loaded"
