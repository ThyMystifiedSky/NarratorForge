//! Importing audiobooks and ebooks. Source files are read, hashed and optionally copied;
//! nothing here ever writes to, moves or deletes an original.

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use nf_audio::{AudioError, AudioInfo, Ffmpeg};
use nf_core::{Job, JobKind, ResourceRequirements, now_ms};
use nf_database::{Db, LibraryBook, Recording, RecordingChapter, RecordingFile};
use nf_scheduler::{JobContext, JobError, JobHandler};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const MAX_FILES: usize = 2_000;
const MAX_DEPTH: usize = 2;
const CHUNK: usize = 1 << 20;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportParams {
    pub path: PathBuf,
    /// Copy into NarratorForge's library instead of referencing the file where it is.
    #[serde(default)]
    pub copy: bool,
    #[serde(default)]
    pub title: Option<String>,
    /// Used instead of whatever the file's tags say.
    #[serde(default)]
    pub narrator: Option<String>,
    /// Set for requests from the API: every file read must resolve inside one of these.
    #[serde(default)]
    pub allowed_roots: Option<Vec<PathBuf>>,
}

/// The canonical form of `path` if it lies inside one of the canonical `roots`. Symbolic
/// links are resolved first, so a link cannot lead outside.
pub fn within(path: &Path, roots: &[PathBuf]) -> Option<PathBuf> {
    let real = std::fs::canonicalize(path).ok()?;
    roots
        .iter()
        .filter_map(|root| std::fs::canonicalize(root).ok())
        .any(|root| real.starts_with(root))
        .then_some(real)
}

#[derive(Debug, Serialize)]
pub struct BrowseEntry {
    pub name: String,
    pub path: String,
    /// `directory`, `audio` or `book`.
    pub kind: &'static str,
    pub size_bytes: Option<u64>,
    /// This file is already in the library.
    pub imported: bool,
}

/// Windows canonical paths carry a `\\?\` prefix that means nothing to a reader.
pub fn display_path(path: &Path) -> String {
    let text = path.display().to_string();
    match text.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_string(),
    }
}

/// One folder level, directories and importable files only.
pub fn browse(directory: &Path) -> std::io::Result<Vec<BrowseEntry>> {
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(directory)?.take(MAX_FILES * 2) {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(metadata) = std::fs::metadata(&path) else {
            continue;
        };
        let kind = if name.starts_with('.') {
            continue;
        } else if metadata.is_dir() {
            "directory"
        } else if nf_audio::is_supported(&path) {
            "audio"
        } else if nf_books::is_supported(&path) {
            "book"
        } else {
            continue;
        };
        entries.push(BrowseEntry {
            name,
            path: display_path(&path),
            kind,
            size_bytes: metadata.is_file().then_some(metadata.len()),
            imported: false,
        });
    }
    entries.sort_by(|a, b| {
        (a.kind != "directory", natural_key(&a.name))
            .cmp(&(b.kind != "directory", natural_key(&b.name)))
    });
    Ok(entries)
}

#[derive(Debug, Serialize)]
pub struct FolderEntry {
    pub name: String,
    pub path: String,
}

/// Where the folder picker starts: the user's own folder, then drives or `/`.
pub fn places() -> Vec<FolderEntry> {
    let mut found = Vec::new();
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    if let Some(home) = home.map(PathBuf::from).filter(|p| p.is_dir()) {
        found.push(FolderEntry {
            name: "Home".into(),
            path: display_path(&home),
        });
    }
    let drives: Vec<String> = if cfg!(windows) {
        ('A'..='Z').map(|letter| format!("{letter}:\\")).collect()
    } else {
        vec!["/".into()]
    };
    found.extend(
        drives
            .into_iter()
            .filter(|d| Path::new(d).is_dir())
            .map(|d| FolderEntry {
                name: d.clone(),
                path: d,
            }),
    );
    found
}

/// The folders directly inside `directory`, for choosing one. Files are never listed.
pub fn folders(directory: &Path) -> std::io::Result<Vec<FolderEntry>> {
    let mut found: Vec<FolderEntry> = std::fs::read_dir(directory)?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            // Hidden and system folders such as "$Recycle.Bin" are noise here.
            (!name.starts_with(['.', '$'])).then(|| FolderEntry {
                path: display_path(&entry.path()),
                name,
            })
        })
        .take(MAX_FILES)
        .collect();
    found.sort_by_cached_key(|f| natural_key(&f.name));
    Ok(found)
}

/// Orders "part 2" before "part 10".
fn natural_key(name: &str) -> Vec<(u8, u64, String)> {
    let mut key = Vec::new();
    let mut digits = String::new();
    let mut other = String::new();
    for c in name.chars().chain(std::iter::once('\0')) {
        if c.is_ascii_digit() {
            if !other.is_empty() {
                key.push((1, 0, std::mem::take(&mut other)));
            }
            digits.push(c);
        } else {
            if !digits.is_empty() {
                key.push((
                    0,
                    digits.parse().unwrap_or(u64::MAX),
                    std::mem::take(&mut digits),
                ));
            }
            other.extend(c.to_lowercase());
        }
    }
    key.push((1, 0, other));
    key
}

/// The audio files of an import: the file itself, or those in a folder in reading order.
fn collect_audio(path: &Path) -> Result<Vec<PathBuf>, JobError> {
    if path.is_file() {
        return Ok(vec![path.to_path_buf()]);
    }
    let mut found = Vec::new();
    let mut pending = vec![(path.to_path_buf(), 0)];
    while let Some((directory, depth)) = pending.pop() {
        let entries = std::fs::read_dir(&directory).map_err(|e| {
            JobError::fatal(format!("cannot read {}: {e}", display_path(&directory)))
        })?;
        for entry in entries.filter_map(Result::ok) {
            let child = entry.path();
            if child.is_dir() && depth < MAX_DEPTH {
                pending.push((child, depth + 1));
            } else if child.is_file() && nf_audio::is_supported(&child) {
                found.push(child);
            }
        }
        if found.len() > MAX_FILES {
            return Err(JobError::fatal(format!(
                "more than {MAX_FILES} audio files"
            )));
        }
    }
    if found.is_empty() {
        return Err(JobError::fatal("no supported audio files were found"));
    }
    found.sort_by_cached_key(|p| {
        p.strip_prefix(path)
            .unwrap_or(p)
            .components()
            .map(|c| natural_key(&c.as_os_str().to_string_lossy()))
            .collect::<Vec<_>>()
    });
    Ok(found)
}

fn check_allowed(file: &Path, params: &ImportParams) -> Result<(), JobError> {
    match &params.allowed_roots {
        Some(roots) if within(file, roots).is_none() => Err(JobError::fatal(format!(
            "{} is outside the library folders",
            display_path(file)
        ))),
        _ => Ok(()),
    }
}

/// Hashes `source`, writing a copy as it goes when `copy_to` is given.
async fn hash_and_copy(
    source: &Path,
    copy_to: Option<&Path>,
    cancel: &CancellationToken,
    mut progress: impl FnMut(u64),
) -> Result<(String, u64), JobError> {
    let failed = |e: std::io::Error| JobError::fatal(format!("{}: {e}", display_path(source)));
    let mut input = tokio::fs::File::open(source).await.map_err(failed)?;
    let mut output = match copy_to {
        Some(target) => Some(tokio::fs::File::create(target).await.map_err(failed)?),
        None => None,
    };
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; CHUNK];
    let mut size = 0u64;
    loop {
        if cancel.is_cancelled() {
            return Err(JobError::Cancelled);
        }
        let read = input.read(&mut buffer).await.map_err(failed)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        if let Some(output) = &mut output {
            output.write_all(&buffer[..read]).await.map_err(failed)?;
        }
        size += read as u64;
        progress(read as u64);
    }
    if let Some(output) = &mut output {
        output.flush().await.map_err(failed)?;
        output.sync_all().await.map_err(failed)?;
    }
    let digest = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok((digest, size))
}

fn audio_error(error: AudioError) -> JobError {
    match error {
        AudioError::Cancelled => JobError::Cancelled,
        other => JobError::fatal(other.to_string()),
    }
}

fn tag(info: &AudioInfo, names: &[&str]) -> Option<String> {
    names
        .iter()
        .find_map(|n| info.tags.get(*n))
        .filter(|v| !v.is_empty())
        .cloned()
}

pub struct AudioImport {
    pub db: Db,
    pub library_dir: PathBuf,
}

impl AudioImport {
    async fn import(
        &self,
        context: &JobContext,
        params: &ImportParams,
        id: Uuid,
        copy_dir: Option<&Path>,
    ) -> Result<Value, JobError> {
        let sources = collect_audio(&params.path)?;
        let tools = Ffmpeg::locate().map_err(audio_error)?;
        let mut probed = Vec::with_capacity(sources.len());
        let mut total_bytes = 0u64;
        for (index, source) in sources.iter().enumerate() {
            check_allowed(source, params)?;
            context
                .progress(
                    0.2 * index as f64 / sources.len() as f64,
                    "inspecting audio",
                )
                .await;
            let info = tools
                .probe(source, &context.cancel)
                .await
                .map_err(audio_error)?;
            total_bytes += std::fs::metadata(source).map_or(0, |m| m.len());
            probed.push(info);
        }
        if let Some(dir) = copy_dir {
            tokio::fs::create_dir_all(dir)
                .await
                .map_err(|e| JobError::fatal(format!("cannot create the library folder: {e}")))?;
        }

        let sender = context.progress_channel();
        let verb = if params.copy { "copying" } else { "reading" };
        let mut done = 0u64;
        let mut reported = 0u64;
        let mut files = Vec::with_capacity(sources.len());
        for (position, (source, info)) in sources.iter().zip(&probed).enumerate() {
            let extension = source
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("audio");
            let copy = copy_dir.map(|d| d.join(format!("{position:04}.{extension}")));
            let (sha256, size) = hash_and_copy(source, copy.as_deref(), &context.cancel, |read| {
                done += read;
                if done - reported >= total_bytes / 100 {
                    reported = done;
                    sender.send(
                        0.2 + 0.8 * done as f64 / total_bytes.max(1) as f64,
                        format!("{verb} audio"),
                    );
                }
            })
            .await?;
            let existing = self
                .db
                .recording_with_file(&sha256)
                .await
                .map_err(|e| JobError::fatal(e.to_string()))?;
            if let Some(title) = existing {
                return Err(JobError::fatal(format!(
                    "already in the library as \"{title}\""
                )));
            }
            if files.iter().any(|f: &RecordingFile| f.sha256 == sha256) {
                return Err(JobError::fatal(format!(
                    "{} is identical to another file in the same import",
                    display_path(source)
                )));
            }
            files.push(RecordingFile {
                position: position as i64,
                path: display_path(copy.as_deref().unwrap_or(source)),
                sha256,
                size_bytes: size as i64,
                duration_secs: info.duration_secs,
                codec: info.codec.clone(),
                sample_rate: i64::from(info.sample_rate),
                channels: i64::from(info.channels),
                bit_rate: info.bit_rate.map(|b| b as i64),
            });
        }
        sender.finish().await;

        // Embedded chapters where a file has them, otherwise the file is one chapter.
        let mut chapters = Vec::new();
        for (file_position, (source, info)) in sources.iter().zip(&probed).enumerate() {
            let mut push = |title: Option<String>, start_secs: f64, end_secs: f64| {
                chapters.push(RecordingChapter {
                    position: chapters.len() as i64,
                    file_position: file_position as i64,
                    title,
                    start_secs,
                    end_secs,
                });
            };
            if info.chapters.is_empty() {
                let name = tag(info, &["title"]).or_else(|| {
                    source
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .map(String::from)
                });
                push(name, 0.0, info.duration_secs);
            } else {
                for chapter in &info.chapters {
                    push(chapter.title.clone(), chapter.start_secs, chapter.end_secs);
                }
            }
        }

        let first = &probed[0];
        let stem = params
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(String::from);
        // For a folder of tracks the album names the book and "title" names a track.
        let from_tags = if sources.len() > 1 {
            tag(first, &["album"])
        } else {
            tag(first, &["album", "title"])
        };
        let recording = Recording {
            id,
            title: params
                .title
                .clone()
                .or(from_tags)
                .or(stem)
                .unwrap_or_else(|| "Untitled".into()),
            // Some publishers put the narrator in "album_artist", so "artist" comes first.
            author: tag(first, &["artist", "author", "album_artist"]),
            narrator: params
                .narrator
                .clone()
                .or_else(|| tag(first, &["narrator", "composer"])),
            duration_secs: probed.iter().map(|i| i.duration_secs).sum(),
            size_bytes: files.iter().map(|f| f.size_bytes).sum(),
            managed: params.copy,
            book_id: None,
            imported_at: now_ms(),
        };
        self.db
            .insert_recording(&recording, &files, &chapters)
            .await
            .map_err(|e| JobError::fatal(format!("could not record the import: {e}")))?;
        Ok(json!({
            "recording_id": id,
            "title": recording.title,
            "files": files.len(),
            "chapters": chapters.len(),
            "duration_secs": recording.duration_secs,
        }))
    }
}

fn import_params(context: &JobContext) -> Result<ImportParams, JobError> {
    let params: ImportParams = serde_json::from_value(context.job.params.clone())
        .map_err(|e| JobError::fatal(format!("invalid job parameters: {e}")))?;
    if !params.path.exists() {
        return Err(JobError::fatal(format!(
            "{} does not exist",
            display_path(&params.path)
        )));
    }
    check_allowed(&params.path, &params)?;
    Ok(params)
}

#[async_trait]
impl JobHandler for AudioImport {
    fn kind(&self) -> JobKind {
        JobKind::AudioImport
    }

    async fn requirements(&self, _job: &Job) -> ResourceRequirements {
        ResourceRequirements::default()
    }

    async fn run(&self, context: JobContext) -> Result<Value, JobError> {
        let params = import_params(&context)?;
        let id = Uuid::now_v7();
        let copy_dir = params.copy.then(|| self.library_dir.join(id.to_string()));
        let result = self
            .import(&context, &params, id, copy_dir.as_deref())
            .await;
        // A failed or cancelled import leaves no copies behind. This folder is ours.
        if result.is_err()
            && let Some(dir) = &copy_dir
        {
            let _ = tokio::fs::remove_dir_all(dir).await;
        }
        result
    }
}

pub struct BookImport {
    pub db: Db,
    pub library_dir: PathBuf,
}

#[async_trait]
impl JobHandler for BookImport {
    fn kind(&self) -> JobKind {
        JobKind::BookImport
    }

    async fn requirements(&self, _job: &Job) -> ResourceRequirements {
        ResourceRequirements::default()
    }

    async fn run(&self, context: JobContext) -> Result<Value, JobError> {
        let params = import_params(&context)?;
        if !params.path.is_file() || !nf_books::is_supported(&params.path) {
            return Err(JobError::fatal("choose an EPUB or TXT file"));
        }
        let (sha256, size) = hash_and_copy(&params.path, None, &context.cancel, |_| {}).await?;
        if let Some(title) = self
            .db
            .book_with_hash(&sha256)
            .await
            .map_err(|e| JobError::fatal(e.to_string()))?
        {
            return Err(JobError::fatal(format!(
                "already in the library as \"{title}\""
            )));
        }
        context.progress(0.3, "reading the book").await;
        let source = params.path.clone();
        // Parsing is CPU work on untrusted input; keep it off the async threads.
        let parsed = tokio::task::spawn_blocking(move || nf_books::parse(&source))
            .await
            .map_err(|e| JobError::fatal(format!("the book parser crashed: {e}")))?
            .map_err(|e| JobError::fatal(e.to_string()))?;

        let id = Uuid::now_v7();
        let copy = params.copy.then(|| {
            let extension = params
                .path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("book");
            self.library_dir
                .join(id.to_string())
                .join(format!("book.{extension}"))
        });
        if let Some(target) = &copy {
            let failed = |e: std::io::Error| JobError::fatal(format!("could not copy: {e}"));
            if let Some(parent) = target.parent() {
                tokio::fs::create_dir_all(parent).await.map_err(failed)?;
            }
            tokio::fs::copy(&params.path, target)
                .await
                .map_err(failed)?;
        }
        let chapters: Vec<(Option<String>, String, i64)> = parsed
            .chapters
            .iter()
            .map(|c| (c.title.clone(), c.text.clone(), c.word_count() as i64))
            .collect();
        let stem = params
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(String::from);
        let book = LibraryBook {
            id,
            title: params
                .title
                .clone()
                .or(parsed.title)
                .or(stem)
                .unwrap_or_else(|| "Untitled".into()),
            authors: parsed.authors,
            language: parsed.language,
            path: display_path(copy.as_deref().unwrap_or(&params.path)),
            sha256,
            size_bytes: size as i64,
            managed: params.copy,
            words: chapters.iter().map(|c| c.2).sum(),
            chapter_count: chapters.len() as i64,
            imported_at: now_ms(),
            series_id: None,
            series_number: None,
        };
        if let Err(error) = self.db.insert_book(&book, &chapters).await {
            if let Some(target) = &copy
                && let Some(parent) = target.parent()
            {
                let _ = tokio::fs::remove_dir_all(parent).await;
            }
            return Err(JobError::fatal(format!(
                "could not record the import: {error}"
            )));
        }
        Ok(json!({
            "book_id": id,
            "title": book.title,
            "chapters": book.chapter_count,
            "words": book.words,
        }))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn paths_outside_the_roots_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("audiobooks");
        std::fs::create_dir_all(root.join("series")).unwrap();
        std::fs::write(dir.path().join("secret.txt"), "x").unwrap();
        let roots = vec![root.clone()];
        assert!(within(&root.join("series"), &roots).is_some());
        assert!(within(&root.join("series/../../secret.txt"), &roots).is_none());
        assert!(within(&dir.path().join("secret.txt"), &roots).is_none());
        assert!(within(&root.join("missing"), &roots).is_none());
        assert!(within(&root, &[]).is_none());
    }

    #[test]
    fn tracks_are_ordered_by_number_not_by_character() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "Part 10.mp3",
            "part 2.mp3",
            "Part 1.mp3",
            "notes.txt",
            "cover.jpg",
        ] {
            std::fs::write(dir.path().join(name), "x").unwrap();
        }
        let names: Vec<_> = collect_audio(dir.path())
            .unwrap()
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["Part 1.mp3", "part 2.mp3", "Part 10.mp3"]);
        let listed: Vec<_> = browse(dir.path())
            .unwrap()
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(
            listed,
            ["notes.txt", "Part 1.mp3", "part 2.mp3", "Part 10.mp3"]
        );
    }
}
