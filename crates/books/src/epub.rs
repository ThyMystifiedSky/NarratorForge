//! EPUB 2 and 3: container → package document → spine, in reading order.

use std::collections::HashMap;
use std::io::{Read, Seek};

use scraper::node::Node;
use scraper::{Html, Selector};
use zip::ZipArchive;

use crate::{Book, BookError, Chapter, normalize_line};

const MAX_ENTRY_BYTES: u64 = 8 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 100 * 1024 * 1024;
const MAX_SPINE_ITEMS: usize = 3_000;
/// Font obfuscation is not copy protection; anything else encrypted is.
const FONT_OBFUSCATION: &[&str] = &[
    "http://www.idpf.org/2008/embedding",
    "http://ns.adobe.com/pdf/enc#RC",
];

struct Archive<R: Read + Seek> {
    zip: ZipArchive<R>,
    read_bytes: u64,
}

impl<R: Read + Seek> Archive<R> {
    /// Reads one entry into memory, bounded regardless of what its header claims.
    fn read(&mut self, name: &str) -> Result<String, BookError> {
        let entry = self
            .zip
            .by_name(name)
            .map_err(|e| BookError::Invalid(format!("{name}: {e}")))?;
        let mut bytes = Vec::new();
        entry.take(MAX_ENTRY_BYTES + 1).read_to_end(&mut bytes)?;
        let size = bytes.len() as u64;
        self.read_bytes += size;
        if size > MAX_ENTRY_BYTES || self.read_bytes > MAX_TOTAL_BYTES {
            return Err(BookError::TooLarge(name.into()));
        }
        Ok(String::from_utf8_lossy(&bytes)
            .trim_start_matches('\u{feff}')
            .to_string())
    }

    fn contains(&self, name: &str) -> bool {
        // A name that cannot be decoded is not one we are looking for.
        self.zip.file_names().any(|n| n.is_ok_and(|n| n == name))
    }
}

fn xml(text: &str) -> Result<roxmltree::Document<'_>, BookError> {
    // DTDs are refused by default, which rules out entity expansion attacks.
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        ..Default::default()
    };
    roxmltree::Document::parse_with_options(text, options)
        .map_err(|e| BookError::Invalid(e.to_string()))
}

/// Joins an OPF-relative href to the OPF's folder. Entry names never leave the archive, but
/// `..` must be resolved to find them.
fn resolve(base: &str, href: &str) -> Option<String> {
    let href = href.split('#').next().unwrap_or(href);
    let mut parts: Vec<&str> = base.split('/').filter(|p| !p.is_empty()).collect();
    for part in href.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    Some(percent_decode(&parts.join("/")))
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%')
            .then(|| text.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(byte) => {
                out.push(byte);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn check_protection<R: Read + Seek>(archive: &mut Archive<R>) -> Result<(), BookError> {
    const ENCRYPTION: &str = "META-INF/encryption.xml";
    if archive.contains("META-INF/rights.xml") {
        return Err(BookError::Protected);
    }
    if !archive.contains(ENCRYPTION) {
        return Ok(());
    }
    let text = archive.read(ENCRYPTION)?;
    let document = xml(&text)?;
    let protected = document
        .descendants()
        .filter(|n| n.tag_name().name() == "EncryptionMethod")
        .any(|n| !FONT_OBFUSCATION.contains(&n.attribute("Algorithm").unwrap_or_default()));
    if protected {
        return Err(BookError::Protected);
    }
    Ok(())
}

pub fn parse<R: Read + Seek>(reader: R) -> Result<Book, BookError> {
    let zip = ZipArchive::new(reader).map_err(|e| BookError::Invalid(e.to_string()))?;
    let mut archive = Archive { zip, read_bytes: 0 };
    check_protection(&mut archive)?;

    let container = archive.read("META-INF/container.xml")?;
    let opf_path = xml(&container)?
        .descendants()
        .find(|n| n.tag_name().name() == "rootfile")
        .and_then(|n| n.attribute("full-path").map(String::from))
        .ok_or_else(|| BookError::Invalid("no package document".into()))?;
    let base = opf_path
        .rsplit_once('/')
        .map_or("", |(dir, _)| dir)
        .to_string();
    let opf_text = archive.read(&opf_path)?;
    let opf = xml(&opf_text)?;

    let metadata = |name: &str| {
        opf.descendants()
            .filter(|n| n.tag_name().name() == name)
            .filter_map(|n| n.text())
            .map(normalize_line)
            .filter(|t| !t.is_empty())
            .take(20)
            .collect::<Vec<_>>()
    };
    let manifest: HashMap<&str, (&str, &str)> = opf
        .descendants()
        .filter(|n| n.tag_name().name() == "item")
        .filter_map(|n| {
            Some((
                n.attribute("id")?,
                (
                    n.attribute("href")?,
                    n.attribute("properties").unwrap_or(""),
                ),
            ))
        })
        .collect();
    let spine: Vec<(&str, &str)> = opf
        .descendants()
        .filter(|n| n.tag_name().name() == "itemref")
        // linear="no" marks pop-ups and notes outside the reading order.
        .filter(|n| n.attribute("linear") != Some("no"))
        .filter_map(|n| manifest.get(n.attribute("idref")?).copied())
        .collect();
    if spine.len() > MAX_SPINE_ITEMS {
        return Err(BookError::TooLarge("too many sections".into()));
    }

    let mut chapters = Vec::new();
    for (href, properties) in spine {
        if properties.split(' ').any(|p| p == "nav") {
            continue;
        }
        let Some(name) = resolve(&base, href) else {
            continue;
        };
        let document = archive.read(&name)?;
        if let Some(chapter) = chapter_from_html(&document) {
            chapters.push(chapter);
        }
    }

    Ok(Book {
        title: metadata("title").into_iter().next(),
        authors: metadata("creator"),
        language: metadata("language").into_iter().next(),
        chapters,
    })
}

const BLOCKS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "br",
    "dd",
    "div",
    "dl",
    "dt",
    "figcaption",
    "figure",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "li",
    "main",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "td",
    "th",
    "tr",
    "ul",
];
const IGNORED: &[&str] = &["script", "style", "nav", "head", "svg", "math", "template"];

/// Paragraph per block element; inline markup never splits a word.
fn chapter_from_html(source: &str) -> Option<Chapter> {
    let html = Html::parse_document(source);
    let mut paragraphs = Vec::new();
    let mut current = String::new();
    let flush = |current: &mut String, out: &mut Vec<String>| {
        let line = normalize_line(current);
        if !line.is_empty() {
            out.push(line);
        }
        current.clear();
    };

    // Depth-first without recursion, so deeply nested markup cannot overflow the stack.
    let mut stack = vec![(html.tree.root(), false)];
    while let Some((node, closing)) = stack.pop() {
        match node.value() {
            Node::Text(text) => current.push_str(text),
            Node::Element(element) => {
                let name = element.name();
                if IGNORED.contains(&name) {
                    continue;
                }
                if BLOCKS.contains(&name) {
                    flush(&mut current, &mut paragraphs);
                }
                if closing {
                    continue;
                }
                stack.push((node, true));
                stack.extend(node.children().rev().map(|c| (c, false)));
            }
            _ if !closing => stack.extend(node.children().rev().map(|c| (c, false))),
            _ => {}
        }
    }
    flush(&mut current, &mut paragraphs);
    if paragraphs.is_empty() {
        return None;
    }
    let title = Selector::parse("h1, h2, h3").ok().and_then(|selector| {
        html.select(&selector)
            .map(|h| normalize_line(&h.text().collect::<String>()))
            .find(|t| !t.is_empty())
    });
    Some(Chapter {
        title,
        text: paragraphs.join("\n\n"),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::io::{Cursor, Write};

    use zip::write::SimpleFileOptions;

    use super::*;

    const CONTAINER: &str = r#"<?xml version="1.0"?><container version="1.0"
        xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles>
        <rootfile full-path="OPS/book.opf" media-type="application/oebps-package+xml"/>
        </rootfiles></container>"#;
    const OPF: &str = r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0">
        <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
          <dc:title>The Lamp</dc:title><dc:creator>A. Writer</dc:creator><dc:language>en</dc:language>
        </metadata>
        <manifest>
          <item id="nav" href="nav.xhtml" properties="nav"/>
          <item id="two" href="text/ch%202.xhtml"/>
          <item id="one" href="text/ch1.xhtml"/>
          <item id="note" href="text/note.xhtml"/>
          <item id="blank" href="text/blank.xhtml"/>
        </manifest>
        <spine>
          <itemref idref="nav"/><itemref idref="one"/><itemref idref="blank"/>
          <itemref idref="note" linear="no"/><itemref idref="two"/>
        </spine></package>"#;

    fn epub(extra: &[(&str, &str)]) -> Cursor<Vec<u8>> {
        let mut entries = vec![
            ("META-INF/container.xml", CONTAINER),
            ("OPS/book.opf", OPF),
            ("OPS/nav.xhtml", "<html><body><p>Contents</p></body></html>"),
            (
                "OPS/text/ch1.xhtml",
                "<html><head><title>x</title><style>p{}</style></head><body><h1>One</h1>\
                 <p>The <em>light</em>house was\n  dark.</p><script>var a;</script>\
                 <p>\u{201c}Who&#8217;s there?\u{201d}</p></body></html>",
            ),
            (
                "OPS/text/ch 2.xhtml",
                "<html><body><div>Nobody answered.<br/>Not yet.</div></body></html>",
            ),
            (
                "OPS/text/note.xhtml",
                "<html><body><p>A footnote.</p></body></html>",
            ),
            (
                "OPS/text/blank.xhtml",
                "<html><body><svg><text>art</text></svg></body></html>",
            ),
        ];
        entries.extend_from_slice(extra);
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, body) in entries {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        let mut done = zip.finish().unwrap();
        done.set_position(0);
        done
    }

    #[test]
    fn reads_metadata_and_text_in_spine_order() {
        let book = parse(epub(&[])).unwrap();
        assert_eq!(book.title.as_deref(), Some("The Lamp"));
        assert_eq!(book.authors, ["A. Writer"]);
        assert_eq!(book.language.as_deref(), Some("en"));
        assert_eq!(
            book.chapters.len(),
            2,
            "nav, notes and empty pages are skipped"
        );
        assert_eq!(book.chapters[0].title.as_deref(), Some("One"));
        assert_eq!(
            book.chapters[0].text,
            "One\n\nThe lighthouse was dark.\n\n\u{201c}Who\u{2019}s there?\u{201d}"
        );
        assert_eq!(book.chapters[1].text, "Nobody answered.\n\nNot yet.");
        assert_eq!(book.chapters[0].word_count(), 7);
    }

    #[test]
    fn encrypted_books_are_refused_but_obfuscated_fonts_are_fine() {
        let encryption = |algorithm: &str| {
            format!(
                "<encryption xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\
                 <EncryptedData><EncryptionMethod Algorithm=\"{algorithm}\"/></EncryptedData></encryption>"
            )
        };
        let drm = encryption("http://www.w3.org/2001/04/xmlenc#aes128-cbc");
        assert!(matches!(
            parse(epub(&[("META-INF/encryption.xml", &drm)])),
            Err(BookError::Protected)
        ));
        let fonts = encryption("http://www.idpf.org/2008/embedding");
        assert!(parse(epub(&[("META-INF/encryption.xml", &fonts)])).is_ok());
    }

    #[test]
    fn hostile_archives_fail_safely() {
        assert!(matches!(
            parse(Cursor::new(b"not a zip".to_vec())),
            Err(BookError::Invalid(_))
        ));
        let huge = "a".repeat(9 * 1024 * 1024);
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("META-INF/container.xml", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(huge.as_bytes()).unwrap();
        let mut bomb = zip.finish().unwrap();
        bomb.set_position(0);
        assert!(matches!(parse(bomb), Err(BookError::TooLarge(_))));
        assert_eq!(resolve("OPS", "../../etc/passwd"), None);
    }
}
