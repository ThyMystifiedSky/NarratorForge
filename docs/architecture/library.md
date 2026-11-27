# Library: audiobooks and ebooks

## What can be imported

| Kind | Formats | Notes |
|---|---|---|
| Audio | MP3, M4B, M4A, WAV, FLAC, AAC, OGG, Opus | One file, or a folder of tracks (up to 2 levels, ordered by number) |
| Ebooks | EPUB 2/3, UTF-8 TXT | Text by section in reading order |

Copy-protected files are refused. Playlists are not accepted. VTT and SRT transcripts and
cover art extraction are not implemented yet.

## Behavior

- Originals are only read. Choose **reference** (default) or **copy** into
  `<data>/library/<id>/`. Removing an item deletes our copy, never the original.
- Duplicates are refused by content hash, per file.
- Audio: FFprobe supplies duration, streams, tags and embedded chapters; a file without
  chapters is one chapter. Chapter times are relative to their own file.
- Title comes from tags (album for multi-file books), then the file or folder name. The
  narrator is taken from a `narrator` or `composer` tag, which is a convention, not a fact.
- A recording can be linked to one ebook. Alignment will use that link.
- EPUB text is preserved apart from markup and whitespace. Sections marked non-linear, the
  navigation page and pages without text are skipped. Front matter is **not** detected and
  appears as sections.

## Where imports may come from

Over HTTP, only library folders: those in `library_roots` (config.toml) or `--library-root`,
and those added in the app on a local server ([security](security.md)). Paths are
canonicalized, so links and `..` cannot escape.
`narratorforge import` on the command line accepts any path.

## Not yet handled

Audio is inspected, not fully decoded, at import, so damage inside a file is found only when
it is processed. If a referenced file later moves, nothing notices until it is used.
