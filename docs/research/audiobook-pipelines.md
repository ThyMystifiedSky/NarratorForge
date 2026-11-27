# Research: audiobook training and production

Checked 2026-11-26.

## qwen3-tts-audiobook-finetune (Apache-2.0)
Self-reported results from one reference run on about 8.5 hours of one narrator:
- Clips of 3 to 18 s cut at quiet points near sentence ends, using word-timed captions; spans
  without caption text or near music events are discarded.
- Clips are re-transcribed with Whisper large-v3 and dropped when the text disagrees too much.
- Evaluation: WER, speaker similarity and pace (words per second) on held-out sentences and a
  longer passage. Zero-shot cloning sounded like the speaker but read about 30% fast.
- One checkpoint scored well on sentences yet skipped words on long passages.
- Reports bugs in an upstream fine-tuning script that badly inflated the starting loss.

Lessons: evaluate long passages, track pace, sanity-check the untrained model's loss before
training, and treat segmentation quality as first-class.

## Alexandria Audiobook Generator (MIT)
LLM annotation of the script into speaker and direction per line, chunks grouped by speaker
(about 500 characters) with a little preceding context, per-line regeneration, LoRA voices,
chaptered M4B and multi-track export. Useful product ideas: an editable annotated script and
selective regeneration.

## Audiobookshelf (GPL-3.0)
A target for export compatibility (chaptered M4B and metadata). Interoperate through files.
Compatibility is **untested**, since there is no export yet.
