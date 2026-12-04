"""List words in an ebook that the narrator's training books rarely or never contain.

A trained voice learns a name's pronunciation only from clips in which the narrator says it.
Words a target book introduces, such as new characters, places and skills, are the likeliest
mispronunciations, so listen to them first. Reads the NarratorForge database read-only and
needs only the standard library.

Training text is the full ebook text of every book linked to a narrated recording. A word
in that text can still be missing from training audio if its clip was held back during
dataset preparation, so treat "seen" as an upper bound.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sqlite3
from collections import Counter
from dataclasses import asdict, dataclass
from pathlib import Path

WORD = re.compile(r"[A-Za-z][A-Za-z'’\-]*[A-Za-z]|[A-Za-z]")
POSSESSIVE = re.compile(r"['’]s$", re.IGNORECASE)
# Examples go to a console that may not show typographic quotes or dashes.
PLAIN_QUOTES = str.maketrans({"‘": "'", "’": "'", "“": '"', "”": '"', "—": "-", "…": "..."})


@dataclass
class Unfamiliar:
    word: str
    count: int
    seen_in_training: int
    capitalized_share: float
    first_chapter: int
    example: str


def words(text: str) -> list[tuple[str, int]]:
    """Words with their offsets; possessive endings removed."""
    return [(POSSESSIVE.sub("", m.group()), m.start()) for m in WORD.finditer(text)]


def training_counts(chapters: list[str]) -> Counter[str]:
    counts: Counter[str] = Counter()
    for text in chapters:
        counts.update(w.casefold() for w, _ in words(text))
    return counts


def unfamiliar_words(
    target: list[str], seen: Counter[str], *, below: int, context: int = 70
) -> list[Unfamiliar]:
    """Words of `target` seen fewer than `below` times in training text, most frequent first."""
    found: dict[str, Unfamiliar] = {}
    capitals: Counter[str] = Counter()
    for chapter, text in enumerate(target, start=1):
        for word, offset in words(text):
            key = word.casefold()
            if seen[key] >= below:
                continue
            capitals[key] += word[0].isupper()
            if key in found:
                found[key].count += 1
                continue
            snippet = text[max(0, offset - context) : offset + len(word) + context]
            snippet = " ".join(snippet.split()).translate(PLAIN_QUOTES)
            found[key] = Unfamiliar(word, 1, seen[key], 0.0, chapter, snippet)
    for key, entry in found.items():
        entry.capitalized_share = round(capitals[key] / entry.count, 2)
    return sorted(found.values(), key=lambda e: (-e.count, e.word.casefold()))


def load_chapters(db: sqlite3.Connection, book_id: str) -> list[str]:
    rows = db.execute(
        "SELECT text FROM book_chapters WHERE book_id = ? ORDER BY position", (book_id,)
    ).fetchall()
    return [r[0] for r in rows]


def resolve_book(db: sqlite3.Connection, query: str) -> tuple[str, str]:
    rows = db.execute("SELECT id, title FROM books").fetchall()
    exact = [r for r in rows if query in (r[0], r[1])]
    matches = exact or [r for r in rows if query.casefold() in r[1].casefold()]
    if len(matches) != 1:
        titles = "\n  ".join(r[1] for r in matches or rows)
        raise SystemExit(f"'{query}' matches {len(matches)} books; choose one of:\n  {titles}")
    return matches[0][0], matches[0][1]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    parser.add_argument("book", help="target ebook: id, exact title or a unique part of the title")
    parser.add_argument(
        "--data-dir",
        type=Path,
        default=Path(os.environ.get("LOCALAPPDATA", ""), "NarratorForge", "data"),
    )
    parser.add_argument("--below", type=int, default=3, help="report words seen fewer times (default 3)")
    parser.add_argument("--limit", type=int, default=60, help="rows per section to print")
    parser.add_argument("--json", type=Path, help="also write every word to this file")
    args = parser.parse_args()

    db = sqlite3.connect(f"file:{(args.data_dir / 'narratorforge.db').as_posix()}?mode=ro", uri=True)
    book_id, title = resolve_book(db, args.book)
    training = db.execute(
        "SELECT DISTINCT b.id, b.title FROM books b JOIN recordings r ON r.book_id = b.id WHERE b.id != ?",
        (book_id,),
    ).fetchall()
    if not training:
        raise SystemExit("no narrated books: link recordings to their ebooks first")

    seen = training_counts([t for b, _ in training for t in load_chapters(db, b)])
    found = unfamiliar_words(load_chapters(db, book_id), seen, below=args.below)
    names = [e for e in found if e.capitalized_share >= 0.9]
    other = [e for e in found if e.capitalized_share < 0.9]

    print(f"Target: {title}")
    print(f"Training text: {len(training)} narrated books, {sum(seen.values()):,} words")
    print(f"Words seen fewer than {args.below} times: {len(found)} ({len(names)} capitalized)\n")
    for heading, rows in (("Capitalized (likely names)", names), ("Other words", other)):
        print(f"{heading}, most frequent first:")
        print(f"  {'word':<24} {'uses':>5} {'seen':>5} {'ch':>4}  example")
        for e in rows[: args.limit]:
            print(f"  {e.word:<24} {e.count:>5} {e.seen_in_training:>5} {e.first_chapter:>4}  {e.example}")
        if len(rows) > args.limit:
            print(f"  ... {len(rows) - args.limit} more")
        print()

    if args.json:
        report = {
            "book": title,
            "training_books": [t for _, t in training],
            "below": args.below,
            "words": [asdict(e) for e in found],
        }
        args.json.write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")


if __name__ == "__main__":
    main()
