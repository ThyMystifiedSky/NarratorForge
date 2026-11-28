# 0007: Check generated speech by transcription

**Context.** Both engines sometimes repeat or invent words: 4 of 180 clips in the stability
run, all on a short sentence. Neither engine's own checks caught them.

**Decision.** By default every clip is transcribed with Faster-Whisper large-v3 (float16) and
compared word by word in Rust (`nf_core::verify`). A clip fails when two or more words are
added or missing, or when errors of all kinds exceed the larger of 2 and 15% of the text.
A failed clip is regenerated with the next seed, up to `max_regenerations` (default 2, at
most 5). If no take passes, the closest is kept and marked **needs review**; it is never
discarded or silently accepted. When checking cannot run, the clip is marked **not checked**
with the reason, unless the request asked for the check explicitly, which is then refused.

**Why these rules.** Observed defects add whole phrases; transcriber quirks change single
words ("17th", unfamiliar names). A single extra filler word is tolerated.

**Consequences.** About 4.3 GB more VRAM and roughly 0.1 s per second of audio. Not caught:
a single wrong, added or dropped word, mispronunciation, wrong voice, odd pacing or noise.
English numbers are compared as digits, so "one hundred" and "100" match; years read in two
halves ("nineteen eighty-four"), decimals, money and other languages are not converted and can
cause false rejections. The transcriber's own mistakes can hide or invent defects.
