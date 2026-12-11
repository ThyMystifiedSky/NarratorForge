//! Audio inspection and decoding through FFmpeg and FFprobe. Source files are only ever read.

mod assemble;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde::{Deserialize, Serialize};
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

pub use assemble::{BookTags, ChapterAudio, Passage, join};

/// Containers accepted for import. Playlists and other reference formats are deliberately
/// absent: FFmpeg would follow them to other files or URLs.
pub const EXTENSIONS: &[&str] = &["mp3", "m4b", "m4a", "wav", "flac", "aac", "ogg", "opus"];

#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("{0} was not found; install FFmpeg or set NARRATORFORGE_FFMPEG_DIR")]
    ToolMissing(&'static str),
    #[error("unsupported audio file type: {0}")]
    Unsupported(String),
    #[error("{path} is copy protected; NarratorForge does not remove DRM")]
    Protected { path: String },
    #[error("{path} could not be read as audio: {reason}")]
    Invalid { path: String, reason: String },
    #[error("cancelled")]
    Cancelled,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone)]
pub struct Ffmpeg {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
    pub title: Option<String>,
    pub start_secs: f64,
    pub end_secs: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioInfo {
    pub duration_secs: f64,
    pub container: String,
    pub codec: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub bit_rate: Option<u64>,
    pub chapters: Vec<Chapter>,
    /// Container tags with lower-case keys, such as `title`, `album` and `artist`.
    pub tags: std::collections::BTreeMap<String, String>,
    pub has_cover: bool,
}

pub fn is_supported(path: &Path) -> bool {
    extension(path).is_some_and(|e| EXTENSIONS.contains(&e.as_str()))
}

fn extension(path: &Path) -> Option<String> {
    path.extension()
        .and_then(OsStr::to_str)
        .map(str::to_ascii_lowercase)
}

fn executable(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.into()
    }
}

/// Where winget puts FFmpeg, for processes started before `PATH` was updated.
fn winget_directories() -> Vec<PathBuf> {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return Vec::new();
    };
    let packages = PathBuf::from(local).join("Microsoft/WinGet/Packages");
    let read = |dir: &Path| {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|e| e.path())
            .collect::<Vec<_>>()
    };
    read(&packages)
        .into_iter()
        .filter(|p| {
            p.file_name()
                .and_then(OsStr::to_str)
                .is_some_and(|n| n.starts_with("Gyan.FFmpeg"))
        })
        .flat_map(|p| read(&p))
        .map(|p| p.join("bin"))
        .collect()
}

impl Ffmpeg {
    /// Searches `NARRATORFORGE_FFMPEG_DIR`, then `PATH`, then winget's package folder.
    pub fn locate() -> Result<Self, AudioError> {
        let configured = std::env::var_os("NARRATORFORGE_FFMPEG_DIR").map(PathBuf::from);
        let find = |name: &'static str| {
            if let Some(dir) = &configured {
                let path = dir.join(executable(name));
                return path
                    .is_file()
                    .then_some(path)
                    .ok_or(AudioError::ToolMissing(name));
            }
            which::which(name)
                .ok()
                .or_else(|| {
                    winget_directories()
                        .into_iter()
                        .map(|d| d.join(executable(name)))
                        .find(|p| p.is_file())
                })
                .ok_or(AudioError::ToolMissing(name))
        };
        Ok(Self {
            ffmpeg: find("ffmpeg")?,
            ffprobe: find("ffprobe")?,
        })
    }

    pub fn ffmpeg_path(&self) -> &Path {
        &self.ffmpeg
    }

    /// Stretches of at least `min_secs` quieter than `threshold_db`, in order. Decodes the
    /// whole file once; trailing silence ends at infinity.
    pub async fn silences(
        &self,
        source: &Path,
        threshold_db: f64,
        min_secs: f64,
        cancel: &CancellationToken,
    ) -> Result<Vec<(f64, f64)>, AudioError> {
        let filter = format!("silencedetect=noise={threshold_db}dB:d={min_secs}");
        let mut arguments: Vec<&OsStr> = [
            "-hide_banner",
            "-nostdin",
            "-nostats",
            "-v",
            "info",
            "-protocol_whitelist",
            "file",
            "-i",
        ]
        .map(OsStr::new)
        .to_vec();
        arguments.push(source.as_os_str());
        arguments.extend(["-map", "0:a:0", "-af", &filter, "-f", "null", "-"].map(OsStr::new));
        let (_, log) = Self::run_logged(&self.ffmpeg, &arguments, source, cancel).await?;
        Ok(parse_silences(&String::from_utf8_lossy(&log)))
    }

    /// Runs a tool with fixed arguments (never through a shell), killing it on cancellation.
    async fn run(
        program: &Path,
        arguments: &[&OsStr],
        source: &Path,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, AudioError> {
        Self::run_logged(program, arguments, source, cancel)
            .await
            .map(|(output, _)| output)
    }

    /// Like `run`, also returning what the tool wrote to stderr.
    async fn run_logged(
        program: &Path,
        arguments: &[&OsStr],
        source: &Path,
        cancel: &CancellationToken,
    ) -> Result<(Vec<u8>, Vec<u8>), AudioError> {
        let mut command = Command::new(program);
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let mut child = command
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let (Some(mut stdout), Some(mut stderr)) = (child.stdout.take(), child.stderr.take())
        else {
            return Err(std::io::Error::other("missing pipes").into());
        };
        let mut output = Vec::new();
        let mut errors = Vec::new();
        let finished = async {
            let (a, b) = tokio::join!(
                stdout.read_to_end(&mut output),
                stderr.read_to_end(&mut errors)
            );
            a?;
            b?;
            child.wait().await
        };
        let status = tokio::select! {
            () = cancel.cancelled() => return Err(AudioError::Cancelled),
            status = finished => status?,
        };
        if status.success() {
            Ok((output, errors))
        } else {
            let text = String::from_utf8_lossy(&errors);
            let last = text.lines().rev().find(|l| !l.trim().is_empty());
            Err(AudioError::Invalid {
                path: source.display().to_string(),
                reason: last
                    .unwrap_or("the tool failed")
                    .chars()
                    .take(300)
                    .collect(),
            })
        }
    }

    pub async fn probe(
        &self,
        path: &Path,
        cancel: &CancellationToken,
    ) -> Result<AudioInfo, AudioError> {
        if !is_supported(path) {
            return Err(AudioError::Unsupported(path.display().to_string()));
        }
        let mut arguments: Vec<&OsStr> = [
            "-v",
            "error",
            // Only local files: crafted input must not make FFmpeg open a URL.
            "-protocol_whitelist",
            "file",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
            "-show_chapters",
        ]
        .map(OsStr::new)
        .to_vec();
        arguments.push(path.as_os_str());
        let output = Self::run(&self.ffprobe, &arguments, path, cancel).await?;
        parse_probe(&output, path)
    }

    /// Writes `start..end` as a lossless mono FLAC at the source's own sample rate: a
    /// training clip. No filtering or level changes.
    pub async fn extract_clip(
        &self,
        source: &Path,
        start_secs: f64,
        end_secs: f64,
        target: &Path,
        cancel: &CancellationToken,
    ) -> Result<(), AudioError> {
        self.extract(
            source,
            start_secs,
            end_secs,
            // Seeking can yield a first frame shorter than the smallest FLAC block, so samples
            // are regrouped first. None are added or changed.
            &[
                "-ac",
                "1",
                "-af",
                "asetnsamples=n=4096:p=0",
                "-c:a",
                "flac",
                "-f",
                "flac",
            ],
            target,
            cancel,
        )
        .await
    }

    /// Writes `start..end` of the source as 16 kHz mono 16-bit WAV, the transcription input.
    pub async fn extract_speech_input(
        &self,
        source: &Path,
        start_secs: f64,
        end_secs: f64,
        target: &Path,
        cancel: &CancellationToken,
    ) -> Result<(), AudioError> {
        let format = ["-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le", "-f", "wav"];
        self.extract(source, start_secs, end_secs, &format, target, cancel)
            .await
    }

    async fn extract(
        &self,
        source: &Path,
        start_secs: f64,
        end_secs: f64,
        format: &[&str],
        target: &Path,
        cancel: &CancellationToken,
    ) -> Result<(), AudioError> {
        let start = format!("{start_secs:.3}");
        let length = format!("{:.3}", (end_secs - start_secs).max(0.0));
        let mut arguments: Vec<&OsStr> = [
            "-v",
            "error",
            "-nostdin",
            "-y",
            "-protocol_whitelist",
            "file",
            "-ss",
            &start,
            "-t",
            &length,
            "-i",
        ]
        .map(OsStr::new)
        .to_vec();
        arguments.push(source.as_os_str());
        arguments.extend(["-map", "0:a:0"].map(OsStr::new));
        arguments.extend(format.iter().map(OsStr::new));
        arguments.push(target.as_os_str());
        Self::run(&self.ffmpeg, &arguments, source, cancel)
            .await
            .map(|_| ())
    }
}

fn parse_silences(log: &str) -> Vec<(f64, f64)> {
    let value = |line: &str, key: &str| {
        let rest = &line[line.find(key)? + key.len()..];
        rest.split_whitespace().next()?.parse::<f64>().ok()
    };
    let mut silences = Vec::new();
    let mut open = None;
    for line in log.lines() {
        if let Some(start) = value(line, "silence_start:") {
            open = Some(start.max(0.0));
        } else if let Some(end) = value(line, "silence_end:")
            && let Some(start) = open.take()
        {
            silences.push((start, end));
        }
    }
    if let Some(start) = open {
        silences.push((start, f64::INFINITY));
    }
    silences
}

#[derive(Deserialize)]
struct Probe {
    format: ProbeFormat,
    #[serde(default)]
    streams: Vec<ProbeStream>,
    #[serde(default)]
    chapters: Vec<ProbeChapter>,
}

#[derive(Deserialize)]
struct ProbeFormat {
    format_name: String,
    duration: Option<String>,
    bit_rate: Option<String>,
    #[serde(default)]
    tags: std::collections::BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct ProbeStream {
    codec_type: Option<String>,
    codec_name: Option<String>,
    codec_tag_string: Option<String>,
    sample_rate: Option<String>,
    channels: Option<u16>,
    #[serde(default)]
    disposition: std::collections::BTreeMap<String, i64>,
}

#[derive(Deserialize)]
struct ProbeChapter {
    start_time: Option<String>,
    end_time: Option<String>,
    #[serde(default)]
    tags: std::collections::BTreeMap<String, String>,
}

/// Imported metadata is untrusted: bounded and free of control characters.
fn clean(value: &str) -> String {
    value
        .chars()
        .filter(|c| !c.is_control())
        .take(500)
        .collect::<String>()
        .trim()
        .to_string()
}

fn parse_probe(json: &[u8], path: &Path) -> Result<AudioInfo, AudioError> {
    let invalid = |reason: &str| AudioError::Invalid {
        path: path.display().to_string(),
        reason: reason.into(),
    };
    let probe: Probe = serde_json::from_slice(json).map_err(|e| invalid(&e.to_string()))?;
    let audio = probe
        .streams
        .iter()
        .find(|s| s.codec_type.as_deref() == Some("audio"))
        .ok_or_else(|| invalid("no audio stream"))?;
    // Audible and FairPlay containers.
    let tag = audio.codec_tag_string.as_deref().unwrap_or_default();
    if ["drms", "aavd", "enca"].contains(&tag) {
        return Err(AudioError::Protected {
            path: path.display().to_string(),
        });
    }
    let number = |value: &Option<String>| value.as_deref().and_then(|v| v.parse::<f64>().ok());
    let duration_secs = number(&probe.format.duration)
        .filter(|d| d.is_finite() && *d > 0.0)
        .ok_or_else(|| invalid("unknown or zero duration"))?;

    let chapters = probe
        .chapters
        .iter()
        .filter_map(|c| {
            let start_secs = number(&c.start_time)?.max(0.0);
            let end_secs = number(&c.end_time)?.min(duration_secs);
            (end_secs > start_secs).then(|| Chapter {
                title: c.tags.get("title").map(|t| clean(t)),
                start_secs,
                end_secs,
            })
        })
        .collect();
    Ok(AudioInfo {
        duration_secs,
        container: clean(&probe.format.format_name),
        codec: clean(audio.codec_name.as_deref().unwrap_or("unknown")),
        sample_rate: audio
            .sample_rate
            .as_deref()
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| invalid("unknown sample rate"))?,
        channels: audio.channels.unwrap_or(0),
        bit_rate: probe
            .format
            .bit_rate
            .as_deref()
            .and_then(|v| v.parse().ok()),
        chapters,
        tags: probe
            .format
            .tags
            .iter()
            .take(64)
            .map(|(k, v)| (clean(k).to_ascii_lowercase(), clean(v)))
            .collect(),
        has_cover: probe
            .streams
            .iter()
            .any(|s| s.disposition.get("attached_pic") == Some(&1)),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// `None` skips a test on machines without FFmpeg unless `NF_REQUIRE_FFMPEG` is set.
    fn ffmpeg() -> Option<Ffmpeg> {
        match Ffmpeg::locate() {
            Ok(tools) => Some(tools),
            Err(error) => {
                assert!(std::env::var_os("NF_REQUIRE_FFMPEG").is_none(), "{error}");
                eprintln!("skipped: {error}");
                None
            }
        }
    }

    /// Three seconds of tone with two chapters and tags, written by FFmpeg itself.
    async fn fixture(tools: &Ffmpeg, dir: &Path) -> PathBuf {
        let metadata = dir.join("meta.txt");
        std::fs::write(
            &metadata,
            ";FFMETADATA1\ntitle=The Test Book\nartist=A. Writer\n\
             [CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1000\ntitle=One\n\
             [CHAPTER]\nTIMEBASE=1/1000\nSTART=1000\nEND=3000\ntitle=Two\n",
        )
        .unwrap();
        let book = dir.join("book with spaces.m4b");
        let status = std::process::Command::new(&tools.ffmpeg)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg("sine=frequency=220:duration=3:sample_rate=22050")
            .arg("-i")
            .arg(&metadata)
            .args([
                "-map_metadata",
                "1",
                "-map_chapters",
                "1",
                "-c:a",
                "aac",
                "-f",
                "mp4",
            ])
            .arg(&book)
            .status()
            .unwrap();
        assert!(status.success());
        book
    }

    impl Ffmpeg {
        /// The length of a FLAC file from its stream header, whatever it is named.
        async fn probe_flac_secs(&self, path: &Path) -> f64 {
            let named = path.with_extension("flac");
            std::fs::copy(path, &named).unwrap();
            let info = self.probe(&named, &CancellationToken::new()).await;
            info.unwrap().duration_secs
        }
    }

    #[tokio::test]
    async fn reads_duration_format_chapters_and_tags() {
        let Some(tools) = ffmpeg() else { return };
        let dir = tempfile::tempdir().unwrap();
        let book = fixture(&tools, dir.path()).await;
        let info = tools.probe(&book, &CancellationToken::new()).await.unwrap();
        assert!((info.duration_secs - 3.0).abs() < 0.1, "{info:?}");
        assert_eq!(
            (info.codec.as_str(), info.sample_rate, info.channels),
            ("aac", 22_050, 1)
        );
        let titles: Vec<_> = info
            .chapters
            .iter()
            .filter_map(|c| c.title.as_deref())
            .collect();
        assert_eq!(titles, ["One", "Two"]);
        assert_eq!(
            info.tags.get("title").map(String::as_str),
            Some("The Test Book")
        );
        assert!(!info.has_cover);
    }

    #[tokio::test]
    async fn extracts_a_section_for_transcription_without_touching_the_source() {
        let Some(tools) = ffmpeg() else { return };
        let dir = tempfile::tempdir().unwrap();
        let book = fixture(&tools, dir.path()).await;
        let before = std::fs::read(&book).unwrap();
        let clip = dir.path().join("clip.partial");
        let cancel = CancellationToken::new();
        tools
            .extract_speech_input(&book, 1.0, 2.5, &clip, &cancel)
            .await
            .unwrap();
        let bytes = std::fs::read(&clip).unwrap();
        // 1.5 s of 16 kHz mono 16-bit audio plus a header.
        assert!((47_000..50_000).contains(&bytes.len()), "{}", bytes.len());
        assert_eq!(std::fs::read(&book).unwrap(), before);
    }

    /// Seeking in AAC can leave a first decoded frame of only a few samples, which the FLAC
    /// encoder refuses as a block size. Seen on a real audiobook.
    #[tokio::test]
    async fn cuts_a_flac_clip_wherever_the_seek_lands_inside_a_frame() {
        let Some(tools) = ffmpeg() else { return };
        let dir = tempfile::tempdir().unwrap();
        let book = fixture(&tools, dir.path()).await;
        let clip = dir.path().join("clip.partial");
        let cancel = CancellationToken::new();
        // Millisecond starts that leave 2 to 12 samples of a 1024-sample frame.
        let starts = (500_u32..1_500)
            .map(|ms| f64::from(ms) / 1000.0)
            .filter(|s| (2..=12).contains(&(1024 - (s * 22_050.0).round() as u64 % 1024)))
            .take(4);
        let mut tried = 0;
        for start in starts {
            tools
                .extract_clip(&book, start, start + 1.0, &clip, &cancel)
                .await
                .unwrap();
            let seconds = tools.probe_flac_secs(&clip).await;
            assert!((seconds - 1.0).abs() < 0.01, "{start}: {seconds}");
            tried += 1;
        }
        assert_eq!(tried, 4);
    }

    #[tokio::test]
    async fn rejects_garbage_unsupported_types_and_honors_cancellation() {
        let Some(tools) = ffmpeg() else { return };
        let dir = tempfile::tempdir().unwrap();
        let cancel = CancellationToken::new();
        let junk = dir.path().join("junk.mp3");
        std::fs::write(&junk, "this is not audio").unwrap();
        assert!(matches!(
            tools.probe(&junk, &cancel).await,
            Err(AudioError::Invalid { .. })
        ));
        // A playlist could point anywhere, so it never reaches FFmpeg.
        let playlist = dir.path().join("list.m3u8");
        std::fs::write(&playlist, "#EXTM3U\nhttp://example.invalid/a.mp3\n").unwrap();
        assert!(matches!(
            tools.probe(&playlist, &cancel).await,
            Err(AudioError::Unsupported(_))
        ));
        let book = fixture(&tools, dir.path()).await;
        cancel.cancel();
        assert!(matches!(
            tools.probe(&book, &cancel).await,
            Err(AudioError::Cancelled)
        ));
    }

    #[tokio::test]
    async fn finds_silences_between_sounds() {
        let Some(tools) = ffmpeg() else { return };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gaps.wav");
        // 1 s tone, 0.5 s silence, 1 s tone, 1 s silence.
        let status = std::process::Command::new(&tools.ffmpeg)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg("aevalsrc='if(lt(t,1)+between(t,1.5,2.5),0.3*sin(2*PI*220*t),0)':d=3.5:s=16000")
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success());
        let found = tools
            .silences(&path, -40.0, 0.1, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(
            (found[0].0 - 1.0).abs() < 0.05 && (found[0].1 - 1.5).abs() < 0.05,
            "{found:?}"
        );
        assert!((found[1].0 - 2.5).abs() < 0.05, "{found:?}");
    }

    #[test]
    fn protected_audio_is_refused() {
        let json = br#"{"format":{"format_name":"mp4","duration":"10"},
            "streams":[{"codec_type":"audio","codec_name":"aac","codec_tag_string":"aavd",
            "sample_rate":"44100","channels":2}]}"#;
        assert!(matches!(
            parse_probe(json, Path::new("book.m4b")),
            Err(AudioError::Protected { .. })
        ));
    }
}
