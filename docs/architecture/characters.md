# Characters

Books are grouped into series, a series has one cast, and each quote in a book records who
speaks it.

## Analysis

The `character_analysis` job reads an ebook chapter by chapter.

1. Quotes are found in Rust (`crates/characters`): double quotation marks, or single ones in
   books typeset that way. The book text is never altered.
2. Quotes are sent in groups of at most 25, about 4,000 characters, each marked `[Q3]`, with the
   known cast and nearby paragraphs. The model returns only a speaker (or null) per marker and
   notes on speakers.
3. Replies are validated: only markers that were asked about count, and an unusable reply is
   asked for once more.
4. Names are matched to the cast by name, then alias. An explicit speech tag for a known
   character takes precedence over the model's attribution. Pointing words ("she", "one",
   "the man") are never stored as aliases. Only characters who speak are added.

Each finished chapter is saved, so a stopped job continues. Select a chapter on **Characters**
to analyze or review it on its own. Reading a selection again keeps the other chapters' progress.
A book outside any series gets a series named after it.

## Corrections

- A speaker you set is marked yours and no later analysis changes it.
- Renaming keeps the old name as an alias. Merging moves dialogue and names to one profile.
- Moving a book to another series carries its speakers across by name.
- Deleting a character or series makes the affected quotes unknown.
- Merging and deleting are refused while a book of the series is being analyzed.

## Voices from recordings

In the alignment editor, play and review a clip that contains only one character's
performance. **Use as a character voice reference** saves it to the series cast with your
confirmation that you have the rights and the narrator's consent. The clip's recording
must be linked to an ebook in the series. A reviewed clip held out of narration training
can be used here.

**Find recorded character voices** searches selected ebook-aligned datasets from earlier
books in the series. It takes reference clips from explicitly named or manually attributed
dialogue. The clip must match the words of the quote exactly in an existing alignment window
and have room between neighbouring transcript words. The search keeps existing references,
then fills missing deliveries with the cleanest matches it finds. The Characters page links
to the clips in the alignment editor.

New productions copy the available reference clips and transcripts of their speaking cast.
Each character passage uses that character's closest delivery by punctuation. The available
matches are statements, questions, exclamations and hesitations, with the default used when
a matching clip is unavailable. The choice is repeatable and requires no additional model
call. It estimates delivery from the text. Voice likeness and performance still need a
listening check. **Voice previews** plays the default clip. A saved speaker decision takes
precedence, with explicit tags such as “said Mara” used when there is no saved attribution.
Unattributed speech uses the narrator.

## Language model

Any OpenAI-compatible server, chosen in Settings. The default address is Ollama's
(`http://127.0.0.1:11434/v1`); no model is chosen until you pick one. A key, if the server
needs one, is read from `NARRATORFORGE_LLM_API_KEY`.

An address that is not this computer is refused until "Allow another computer to receive book
text" is on. Redirects are not followed.

A server on this computer shares the GPU: the job takes the GPU slot and unloads
NarratorForge's own models first. NarratorForge does not start, stop or unload the language
model server.

Run `narratorforge analyze <book id> [--model <name>] [--restart]` from the CLI. Repeat
`--chapter <position>` to analyze specific sections by their zero-based positions.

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
  has been attributed. A trained narrator checkpoint represents the dataset as a single
  voice. Recorded character references use short-clip conditioning. Clips found automatically
  cover speakers with named, matched dialogue. Inferring speakers in untagged exchanges
  and fine-tuning separate character adapters remain separate work.
- No relationships, character-specific pronunciations or acoustic clustering.
- Only quoted speech is labelled; unquoted thoughts are not.
- The whole book is read, front matter included.
- A long book means many requests: a 40,000-word book is roughly 25 minutes at the measured
  rate (estimated, not run).
