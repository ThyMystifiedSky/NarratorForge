# Characters

Books are grouped into series, a series has one cast, and each quote in a book records who
speaks it.

## Analysis

The `character_analysis` job reads an ebook chapter by chapter.

1. Quotes are found in Rust (`crates/characters`): double quotation marks, or single ones in
   books typeset that way. The book text is never altered.
2. Quotes are sent in groups of at most 25, about 4,000 characters, each marked `[Q3]`, with the
   known cast. The model returns only a speaker (or null) per marker and notes on speakers.
3. Replies are validated: only markers that were asked about count, and an unusable reply is
   asked for once more.
4. Names are matched to the cast by name, then alias. Pointing words ("she", "one", "the man")
   are never stored as aliases. Only characters who speak are added.

Each finished chapter is saved, so a stopped job continues. "Read all again" repeats every
chapter. A book outside any series gets a series named after it.

## Corrections

- A speaker you set is marked yours and no later analysis changes it.
- Renaming keeps the old name as an alias. Merging moves dialogue and names to one profile.
- Moving a book to another series carries its speakers across by name.
- Deleting a character or series makes the affected quotes unknown.
- Merging and deleting are refused while a book of the series is being analyzed.

## Language model

Any OpenAI-compatible server, chosen in Settings. The default address is Ollama's
(`http://127.0.0.1:11434/v1`); no model is chosen until you pick one. A key, if the server
needs one, is read from `NARRATORFORGE_LLM_API_KEY`.

An address that is not this computer is refused until "Allow another computer to receive book
text" is on. Redirects are not followed.

A server on this computer shares the GPU: the job takes the GPU slot and unloads
NarratorForge's own models first. NarratorForge does not start, stop or unload the language
model server.

CLI: `narratorforge analyze <book id> [--model <name>] [--restart]`.

## Measured

Chapters 2 and 3 of the public-domain *The Wonderful Wizard of Oz* (3,964 words, 116 quotes),
`qwen3.8:27b` (Q4_K_M) in Ollama 0.40.15, RTX 5090: 2 min 24 s including model load. 115 quotes
were given a speaker; the other is writing on a slate and was rightly left unknown. Reading the
115 against the text found no wrong speaker. This was one reader's check of an easy book with
explicit dialogue tags, so expect worse on long untagged exchanges and large casts.

The model reported confidence 1.0 for every quote, so confidence does **not** help find errors.

Ollama loaded the model with its 262,144-token context, taking 23 GB with 31% on the CPU. A
smaller context (`OLLAMA_CONTEXT_LENGTH`, for example 16384) should fit it on the GPU and run
faster; that has not been measured.

## Limits

- [Production](production.md) can design a voice for each described character whose dialogue
  has been attributed.
- No relationships, pronunciations, reference samples, acoustic evidence or splitting.
- Only quoted speech is labelled; unquoted thoughts are not.
- The whole book is read, front matter included.
- A long book means many requests: a 40,000-word book is roughly 25 minutes at the measured
  rate (estimated, not run).
