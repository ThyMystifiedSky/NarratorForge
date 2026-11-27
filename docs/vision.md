# Product vision

Many series have hours of narrated audiobooks for early volumes and none for later ones.
NarratorForge aims to learn, from recordings the user is authorized to use, how that narrator
performs: voice, pacing, character voices, accents, emotion, pronunciation of invented names.
It should keep that knowledge as a reusable library and apply it to new books, locally.

It is not a short-sample voice cloner or a thin text-to-speech wrapper. The defining
capabilities are real model adaptation on large datasets, persistent character intelligence
across a series, and quality checking of whole chapters.

Principles:

- **Consent and rights first.** Only authorized material; no DRM circumvention.
- **Local first.** Nothing leaves the machine unless the user configures it.
- **Preserve the text.** Models may analyze a book, never rewrite it.
- **Quality before speed.** No silent quantization or precision loss.
- **Measured, not assumed.** Claims about quality or speed come from tests, and human
  listening has the last word.

This describes the destination. For what exists, see the [README](../README.md).
