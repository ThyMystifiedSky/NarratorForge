# Research: transcription, alignment, characters and LLMs

Checked 2026-11-26. faster-whisper is integrated, and Ollama is used through its
OpenAI-compatible API for [characters](../architecture/characters.md). The rest are not.

- **faster-whisper** (MIT): CTranslate2 Whisper. Needs CUDA 12 cuBLAS and cuDNN 9 libraries;
  Windows setup of those needs care. Verify on Blackwell before pinning.
- **WhisperX** (BSD-2-Clause): wav2vec2 word alignment per language; optional pyannote
  diarization needs a Hugging Face token and accepted terms.
- **Montreal Forced Aligner** (MIT): Kaldi-based alternative, usually installed with conda.
- **BookNLP** (MIT): English character clustering and quote attribution. Last push July 2024
  with old Python assumptions. Expect an isolated environment, and compare with LLM
  attribution before committing.
- **Basalt** (MIT): Blackwell-specific LLM server with an OpenAI-compatible API, builds for
  Linux and Windows x64, needs CUDA 13. Release v0.5.7 includes a Windows archive.
  Qwen3.8-27B is supported on one 32 GB card. Untested here.
- **Ollama**: already installed on the development machine with `qwen3.8:27b` (about 17 GB),
  so it is the cheapest first backend for an OpenAI-compatible interface.

A 27B model and VoxCPM2 together would be tight on 32 GB, so analysis and synthesis should be
separate GPU stages.
