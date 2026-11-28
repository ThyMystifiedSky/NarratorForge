# Model license inventory

A code license does not cover weights, and a weights license says nothing about training data.
Each is listed separately.

## In use

| Model | Revision | Code license | Weights license | Training data |
|---|---|---|---|---|
| [openbmb/VoxCPM2](https://huggingface.co/openbmb/VoxCPM2) | `7936080b41163874f38610f46f438e2c0757f9fd` | Apache-2.0 | Apache-2.0 (model card) | Described by the authors; individual dataset licenses **not reviewed** |
| [Systran/faster-whisper-large-v3](https://huggingface.co/Systran/faster-whisper-large-v3) | `edaa852ec7e145841d8ffdb056a99866b5f0a478` | MIT (faster-whisper) | MIT (model card) | Whisper's training data is not public |

Files fetched: `config.json`, `special_tokens_map.json`, `tokenizer.json`,
`tokenizer_config.json`, `audiovae.pth`, `model.safetensors`. The repository's
`tokenization_voxcpm2.py` is deliberately not downloaded or executed. `audiovae.pth` is a
pickle-format file; it is checksum-pinned and loaded with `weights_only=True`.

The ZipEnhancer denoiser that VoxCPM can load is disabled and not downloaded.

## Used only by benchmark scripts

| Model | Use | Weights license |
|---|---|---|
| [openai/whisper-large-v3-turbo](https://huggingface.co/openai/whisper-large-v3-turbo) | `benchmarks/asr_check.py` | MIT (model card) |
| [speechbrain/spkrec-ecapa-voxceleb](https://huggingface.co/speechbrain/spkrec-ecapa-voxceleb), revision `0f99f2d0ebe89ac095bcc5903c4dd8f72b367286`, `embedding_model.ckpt` only | `benchmarks/voice_measure.py` | Apache-2.0 (model card); trained on VoxCeleb, whose terms were **not reviewed** |

The Whisper model is not pinned to a revision. The ECAPA checkpoint is a pickle file loaded with
`weights_only=True`; its repository configuration code is not run. Neither is part of the
application. The measurement uses SpeechBrain (Apache-2.0) in a throwaway environment.

## Candidates, not integrated (verify before use)

| Model | Intended use | Note |
|---|---|---|
| wav2vec2 alignment models | Forced alignment | Differ per language, with differing licenses |
| pyannote diarization | Optional | Gated; requires accepting terms |
| BookNLP models | Character analysis | Code is MIT; weight terms not reviewed |
| Qwen3.8-27B | Dialogue attribution, through a server you run (tested: Ollama `qwen3.8:27b`, Q4_K_M) | Not downloaded by NarratorForge; check the card of the exact build |
| Qwen3-TTS | Future speech provider | Code is Apache-2.0; check each model card |

## Packages whose metadata declares no license

`llvmlite`, `kaldiio` and the newer `torchcodec` in the Nano-vLLM environment show as "NOT
DECLARED" in the generated inventory. Confirm their
upstream license files before distributing anything that bundles them.

## Fetched source

`scripts/fetch_trainer.ps1` fetches `scripts/train_voxcpm_finetune.py` from
[OpenBMB/VoxCPM](https://github.com/OpenBMB/VoxCPM) tag 2.0.3 (commit
`19b6bf7590025418821a86dcb817504e0ad7e5df`, Apache-2.0). It is not redistributed here.
