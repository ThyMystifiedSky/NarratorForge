//! Ebook parsing (EPUB and plain text). The text is preserved as written: only markup is
//! removed and runs of whitespace are collapsed. Nothing is extracted to disk.

mod epub;

use std::path::Path;

use serde::{Deserialize, Serialize};

pub const EXTENSIONS: &[&str] = &["epub", "txt"];
const MAX_TEXT_FILE_BYTES: u64 = 20 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum BookError {
    #[error("unsupported book type: {0}")]
    Unsupported(String),
    #[error("this book is copy protected; NarratorForge does not remove DRM")]
    Protected,
    #[error("not a readable book: {0}")]
    Invalid(String),
    #[error("the book is too large to be genuine: {0}")]
    TooLarge(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
    pub title: Option<String>,
    /// Paragraphs separated by blank lines.
    pub text: String,
}

impl Chapter {
    pub fn word_count(&self) -> usize {
        self.text.split_whitespace().count()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Book {
    pub title: Option<String>,
    pub authors: Vec<String>,
    pub language: Option<String>,
    /// In reading order. Sections without any text are left out.
    pub chapters: Vec<Chapter>,
}

pub fn is_supported(path: &Path) -> bool {
    extension(path).is_some_and(|e| EXTENSIONS.contains(&e.as_str()))
}

fn extension(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
}

/// Collapses whitespace inside one paragraph and drops control characters.
fn normalize_line(text: &str) -> String {
    text.split_whitespace()
        .map(|w| w.chars().filter(|c| !c.is_control()).collect::<String>())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn parse(path: &Path) -> Result<Book, BookError> {
    let book = match extension(path).as_deref() {
        Some("epub") => epub::parse(std::fs::File::open(path)?)?,
        Some("txt") => parse_text(path)?,
        _ => return Err(BookError::Unsupported(path.display().to_string())),
    };
    if book.chapters.is_empty() {
        return Err(BookError::Invalid("no readable text was found".into()));
    }
    Ok(book)
}

/// Blank lines separate paragraphs; a line starting "Chapter" followed by a number or
/// word, standing alone, starts a chapter.
fn parse_text(path: &Path) -> Result<Book, BookError> {
    if std::fs::metadata(path)?.len() > MAX_TEXT_FILE_BYTES {
        return Err(BookError::TooLarge("text file over 20 MB".into()));
    }
    let raw = std::fs::read(path)?;
    let text = String::from_utf8(raw)
        .map_err(|_| BookError::Invalid("the text file is not UTF-8".into()))?;
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");

    let mut chapters = Vec::new();
    let mut title = None;
    let mut paragraphs: Vec<String> = Vec::new();
    let flush =
        |title: &mut Option<String>, paragraphs: &mut Vec<String>, out: &mut Vec<Chapter>| {
            if !paragraphs.is_empty() {
                out.push(Chapter {
                    title: title.take(),
                    text: std::mem::take(paragraphs).join("\n\n"),
                });
            }
        };
    for block in text.split("\n\n") {
        let line = normalize_line(block);
        if line.is_empty() {
            continue;
        }
        let words: Vec<&str> = line.split(' ').collect();
        let heading = words.len() <= 8
            && words.len() >= 2
            && words[0].eq_ignore_ascii_case("chapter")
            && !block.trim().contains('\n');
        if heading {
            flush(&mut title, &mut paragraphs, &mut chapters);
            title = Some(line.clone());
        }
        // The heading is read aloud too, so it stays in the text.
        paragraphs.push(line);
    }
    flush(&mut title, &mut paragraphs, &mut chapters);
    Ok(Book {
        title: path.file_stem().and_then(|s| s.to_str()).map(String::from),
        authors: Vec::new(),
        language: None,
        chapters,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_splits_on_chapter_headings_and_keeps_the_words() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("novel.txt");
        std::fs::write(
            &path,
            "\u{feff}Chapter One\r\n\r\nThe  tide\r\nturned.\r\n\r\n\r\nChapter Two\r\n\r\n\
             \"Chapter and verse,\" she said, and kept talking for a good long while after that.",
        )
        .unwrap();
        let book = parse(&path).unwrap();
        assert_eq!(book.title.as_deref(), Some("novel"));
        assert_eq!(book.chapters.len(), 2);
        assert_eq!(book.chapters[0].title.as_deref(), Some("Chapter One"));
        assert_eq!(book.chapters[0].text, "Chapter One\n\nThe tide turned.");
        assert!(
            book.chapters[1]
                .text
                .contains("\"Chapter and verse,\" she said")
        );
    }

    #[test]
    fn empty_binary_and_unknown_files_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let empty = dir.path().join("empty.txt");
        std::fs::write(&empty, "  \n\n ").unwrap();
        assert!(matches!(parse(&empty), Err(BookError::Invalid(_))));
        let binary = dir.path().join("bin.txt");
        std::fs::write(&binary, [0xff_u8, 0xfe, 0x00, 0x81]).unwrap();
        assert!(matches!(parse(&binary), Err(BookError::Invalid(_))));
        assert!(matches!(
            parse(&dir.path().join("book.mobi")),
            Err(BookError::Unsupported(_))
        ));
    }
}
