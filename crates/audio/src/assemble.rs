//! Joining generated passages into chapters, and chapters into the exported book.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use tokio_util::sync::CancellationToken;

use crate::{AudioError, Ffmpeg};

/// Passages are brought to this loudness, since generated clips differ by several decibels.
const TARGET_RMS_DB: f64 = -20.0;
const PEAK_LIMIT: f64 = 0.97;
/// Samples quieter than this do not count towards loudness, so pauses do not skew it.
const SPEECH_FLOOR: f64 = 0.005;

pub struct Passage {
    pub path: PathBuf,
    /// Minimum quiet interval after this passage, including silence in the source clips.
    pub pause_secs: f64,
}

fn broken(path: &Path, error: impl std::fmt::Display) -> AudioError {
    AudioError::Invalid {
        path: path.display().to_string(),
        reason: error.to_string(),
    }
}

/// The gain that brings the speech in `samples` to the target without clipping.
fn gain(samples: &[f64]) -> f64 {
    let mut energy = 0.0;
    let mut count = 0_usize;
    let mut peak = 0.0_f64;
    for &sample in samples {
        if sample.abs() >= SPEECH_FLOOR {
            energy += sample * sample;
            count += 1;
            peak = peak.max(sample.abs());
        }
    }
    if count == 0 {
        return 1.0;
    }
    let rms = (energy / count as f64).sqrt();
    (10_f64.powf(TARGET_RMS_DB / 20.0) / rms).min(PEAK_LIMIT / peak)
}

/// Count quiet edge frames at the playback gain.
fn quiet_edge<'a>(frames: impl Iterator<Item = &'a [f64]>, gain: f64) -> usize {
    // -60 dBFS RMS is 40 dB below our target speech level.
    let max_energy = 1e-6 / (gain * gain);
    frames
        .take_while(|frame| {
            frame.iter().map(|sample| sample * sample).sum::<f64>()
                <= max_energy * frame.len() as f64
        })
        .map(<[f64]>::len)
        .sum()
}

fn read(path: &Path) -> Result<(u32, Vec<f64>), AudioError> {
    let mut reader = hound::WavReader::open(path).map_err(|e| broken(path, e))?;
    let spec = reader.spec();
    if spec.channels != 1 {
        return Err(broken(path, "expected mono audio"));
    }
    let samples: Result<Vec<f64>, _> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().map(|s| s.map(f64::from)).collect(),
        hound::SampleFormat::Int => {
            let scale = f64::from(1_u32 << (spec.bits_per_sample - 1));
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| f64::from(v) / scale))
                .collect()
        }
    };
    Ok((spec.sample_rate, samples.map_err(|e| broken(path, e))?))
}

/// Writes the passages as one 24-bit mono WAV, evened in loudness, with pauses between.
/// Returns its length in seconds.
pub fn join(passages: &[Passage], target: &Path) -> Result<f64, AudioError> {
    let mut writer: Option<(hound::WavWriter<_>, u32)> = None;
    let mut written = 0_u64;
    let mut remaining_pause = 0_usize;
    for passage in passages {
        let (rate, samples) = read(&passage.path)?;
        let (writer, expected) = match &mut writer {
            Some(open) => open,
            None => {
                let spec = hound::WavSpec {
                    channels: 1,
                    sample_rate: rate,
                    bits_per_sample: 24,
                    sample_format: hound::SampleFormat::Int,
                };
                let open = hound::WavWriter::create(target, spec).map_err(|e| broken(target, e))?;
                writer.insert((open, rate))
            }
        };
        if rate != *expected {
            return Err(broken(&passage.path, "sample rates differ"));
        }
        let factor = gain(&samples);
        let pause = (passage.pause_secs.max(0.0) * f64::from(rate)).round() as usize;
        let frame = (rate as usize / 100).max(1);
        let leading = quiet_edge(samples.chunks(frame), factor);
        // A generated clip can end in several seconds of near silence. Shorten
        // only that trailing run in the export, never a pause inside a line.
        let trailing = quiet_edge(samples.rchunks(frame), factor);
        let trim = if trailing > 2 * rate as usize && trailing < samples.len() {
            trailing.saturating_sub(pause.max(rate as usize))
        } else {
            0
        };
        let samples = &samples[..samples.len() - trim];
        let padding = remaining_pause.saturating_sub(leading);
        let full = f64::from(0x7f_ffff);
        for sample in std::iter::repeat_n(0.0, padding).chain(samples.iter().map(|s| s * factor)) {
            writer
                .write_sample((sample.clamp(-1.0, 1.0) * full).round() as i32)
                .map_err(|e| broken(target, e))?;
        }
        remaining_pause = pause.saturating_sub(trailing - trim);
        written += (samples.len() + padding) as u64;
    }
    let (mut writer, rate) = writer.ok_or_else(|| broken(target, "nothing to join"))?;
    for _ in 0..remaining_pause {
        writer.write_sample(0).map_err(|e| broken(target, e))?;
    }
    written += remaining_pause as u64;
    writer.finalize().map_err(|e| broken(target, e))?;
    Ok(written as f64 / f64::from(rate))
}

#[derive(Debug, Clone, Default)]
pub struct BookTags {
    pub title: String,
    pub author: Option<String>,
    pub narrator: Option<String>,
    /// Says that the speech is synthetic.
    pub comment: String,
}

/// `ffmetadata` treats these specially in values.
fn escape(value: &str) -> String {
    value
        .chars()
        .flat_map(|c| match c {
            '=' | ';' | '#' | '\\' => vec!['\\', c],
            '\n' | '\r' => vec![' '],
            other => vec![other],
        })
        .collect()
}

fn metadata_file(tags: &BookTags, chapters: &[(String, f64)]) -> String {
    let mut text = format!(
        ";FFMETADATA1\ntitle={0}\nalbum={0}\ncomment={1}\ngenre=Audiobook\n",
        escape(&tags.title),
        escape(&tags.comment)
    );
    if let Some(author) = &tags.author {
        text += &format!("artist={0}\nalbum_artist={0}\n", escape(author));
    }
    if let Some(narrator) = &tags.narrator {
        text += &format!("composer={}\n", escape(narrator));
    }
    let mut from = 0.0;
    for (title, seconds) in chapters {
        let to = from + seconds;
        text += &format!(
            "[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={}\n",
            (from * 1000.0).round() as u64,
            (to * 1000.0).round() as u64,
            escape(title)
        );
        from = to;
    }
    text
}

/// A chapter already joined into a WAV.
pub struct ChapterAudio {
    pub title: String,
    pub path: PathBuf,
    pub seconds: f64,
}

impl Ffmpeg {
    /// One chaptered M4B (AAC 128 kbit/s) from chapter WAVs. `work` receives list files.
    pub async fn write_m4b(
        &self,
        chapters: &[ChapterAudio],
        tags: &BookTags,
        work: &Path,
        target: &Path,
        cancel: &CancellationToken,
    ) -> Result<(), AudioError> {
        let list = work.join("chapters.txt");
        let entries: String = chapters
            .iter()
            .map(|c| {
                let path = c.path.display().to_string().replace('\'', "'\\''");
                format!("file '{path}'\n")
            })
            .collect();
        tokio::fs::write(&list, entries).await?;
        let metadata = work.join("metadata.txt");
        let marks: Vec<(String, f64)> = chapters
            .iter()
            .map(|c| (c.title.clone(), c.seconds))
            .collect();
        tokio::fs::write(&metadata, metadata_file(tags, &marks)).await?;
        let mut arguments: Vec<&OsStr> = [
            "-v",
            "error",
            "-nostdin",
            "-y",
            "-protocol_whitelist",
            "file",
            "-f",
            "concat",
            "-safe",
            "0",
            "-i",
        ]
        .map(OsStr::new)
        .to_vec();
        arguments.push(list.as_os_str());
        arguments.extend(["-protocol_whitelist", "file", "-i"].map(OsStr::new));
        arguments.push(metadata.as_os_str());
        arguments.extend(
            [
                "-af",
                "aformat=channel_layouts=mono",
                "-map",
                "0:a",
                "-map_metadata",
                "1",
                "-map_chapters",
                "1",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
                "-movflags",
                "+faststart",
                "-f",
                "ipod",
            ]
            .map(OsStr::new),
        );
        arguments.push(target.as_os_str());
        Self::run(&self.ffmpeg, &arguments, &list, cancel)
            .await
            .map(|_| ())
    }

    /// One chapter as `mp3` or `flac`, tagged.
    pub async fn write_chapter(
        &self,
        chapter: &ChapterAudio,
        tags: &BookTags,
        track: usize,
        format: &str,
        target: &Path,
        cancel: &CancellationToken,
    ) -> Result<(), AudioError> {
        let codec: &[&str] = match format {
            "mp3" => &["-c:a", "libmp3lame", "-b:a", "128k", "-f", "mp3"],
            "flac" => &["-c:a", "flac", "-f", "flac"],
            other => return Err(broken(target, format!("unknown format {other}"))),
        };
        let mut values = vec![
            format!("title={}", chapter.title),
            format!("album={}", tags.title),
            format!("track={track}"),
            format!("comment={}", tags.comment),
            "genre=Audiobook".into(),
        ];
        if let Some(author) = &tags.author {
            values.push(format!("artist={author}"));
        }
        if let Some(narrator) = &tags.narrator {
            values.push(format!("composer={narrator}"));
        }
        let mut arguments: Vec<&OsStr> = [
            "-v",
            "error",
            "-nostdin",
            "-y",
            "-protocol_whitelist",
            "file",
            "-i",
        ]
        .map(OsStr::new)
        .to_vec();
        arguments.push(chapter.path.as_os_str());
        // The WAV header labels mono as "front left", which encoders may refuse.
        arguments.extend(["-af", "aformat=channel_layouts=mono"].map(OsStr::new));
        for value in &values {
            arguments.push(OsStr::new("-metadata"));
            arguments.push(OsStr::new(value));
        }
        arguments.extend(codec.iter().map(OsStr::new));
        arguments.push(target.as_os_str());
        Self::run(&self.ffmpeg, &arguments, &chapter.path, cancel)
            .await
            .map(|_| ())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn tone(path: &Path, amplitude: f64, seconds: f64) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..(seconds * 48_000.0) as u32 {
            let value = amplitude * (f64::from(i) * 0.0288).sin();
            writer.write_sample(value as f32).unwrap();
        }
        writer.finalize().unwrap();
    }

    fn rms(samples: &[f64]) -> f64 {
        (samples.iter().map(|s| s * s).sum::<f64>() / samples.len() as f64).sqrt()
    }

    #[test]
    fn passages_are_evened_in_loudness_and_separated_by_pauses() {
        let dir = tempfile::tempdir().unwrap();
        let (quiet, loud) = (dir.path().join("q.wav"), dir.path().join("l.wav"));
        tone(&quiet, 0.05, 1.0);
        tone(&loud, 0.6, 1.0);
        let out = dir.path().join("chapter.wav");
        let passage = |path: &Path, pause_secs| Passage {
            path: path.into(),
            pause_secs,
        };
        let seconds = join(&[passage(&quiet, 0.5), passage(&loud, 0.0)], &out).unwrap();
        assert!((seconds - 2.5).abs() < 1e-3, "{seconds}");
        let (rate, samples) = read(&out).unwrap();
        assert_eq!(rate, 48_000);
        let (first, second) = (&samples[..48_000], &samples[72_000..]);
        assert!((rms(first) / rms(second) - 1.0).abs() < 0.05);
        assert!(rms(&samples[48_000..72_000]) < 1e-9, "the pause is silent");
        assert!(join(&[], &out).is_err());
    }

    #[test]
    fn only_excessive_trailing_silence_is_shortened_in_the_export() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.wav");
        let mut source = hound::WavWriter::create(
            &path,
            hound::WavSpec {
                channels: 1,
                sample_rate: 1000,
                bits_per_sample: 32,
                sample_format: hound::SampleFormat::Float,
            },
        )
        .unwrap();
        for (value, n) in [(0.1_f32, 100), (0.0, 2200), (0.1, 100), (0.00001, 4200)] {
            for _ in 0..n {
                source.write_sample(value).unwrap();
            }
        }
        source.finalize().unwrap();
        for (pause_secs, expected) in [(0.7, 3.4), (1.5, 3.9)] {
            let target = dir.path().join("chapter.wav");
            assert_eq!(
                join(
                    &[Passage {
                        path: path.clone(),
                        pause_secs
                    }],
                    &target
                )
                .unwrap(),
                expected
            );
            assert!(read(&target).unwrap().1[2350] > 0.05);
        }
        assert_eq!(read(&path).unwrap().1.len(), 6600);
    }

    #[test]
    fn joins_credit_quiet_edges_without_cutting_existing_sound() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 1000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut source = hound::WavWriter::create(&path, spec).unwrap();
        for sample in std::iter::repeat_n(0.0001_f32, 100)
            .chain(std::iter::repeat_n(0.1, 200))
            .chain(std::iter::repeat_n(0.0001, 200))
        {
            source.write_sample(sample).unwrap();
        }
        source.finalize().unwrap();
        let out = dir.path().join("chapter.wav");
        for (requested, padding) in [(0.25, 0), (0.5, 200)] {
            let clips = [
                Passage {
                    path: path.clone(),
                    pause_secs: requested,
                },
                Passage {
                    path: path.clone(),
                    pause_secs: 0.3,
                },
            ];
            let duration = join(&clips, &out).unwrap();
            let (_, samples) = read(&out).unwrap();
            assert_eq!(samples.len(), 1100 + padding);
            assert_eq!(duration, samples.len() as f64 / 1000.0);
            assert!(samples[499] > 0.0 && samples[500 + padding] > 0.0);
            assert!(samples[500..500 + padding].iter().all(|&v| v == 0.0));
        }
    }

    #[tokio::test]
    async fn writes_a_chaptered_book_that_reads_back() {
        let Ok(tools) = Ffmpeg::locate() else {
            assert!(std::env::var_os("NF_REQUIRE_FFMPEG").is_none());
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let mut chapters = Vec::new();
        for (i, title) in ["One", "Two; = # \\ odd"].iter().enumerate() {
            let path = dir.path().join(format!("{i} it's.wav"));
            tone(&path, 0.3, 1.0);
            chapters.push(ChapterAudio {
                title: (*title).into(),
                path,
                seconds: 1.0,
            });
        }
        let tags = BookTags {
            title: "A Book".into(),
            author: Some("A. Writer".into()),
            narrator: Some("A. Reader".into()),
            comment: "Synthetic speech.".into(),
        };
        let out = dir.path().join("book.m4b");
        let cancel = CancellationToken::new();
        tools
            .write_m4b(&chapters, &tags, dir.path(), &out, &cancel)
            .await
            .unwrap();
        let info = tools.probe(&out, &cancel).await.unwrap();
        assert!((info.duration_secs - 2.0).abs() < 0.15, "{info:?}");
        let titles: Vec<_> = info
            .chapters
            .iter()
            .filter_map(|c| c.title.clone())
            .collect();
        assert_eq!(titles, ["One", "Two; = # \\ odd"]);
        assert_eq!(info.tags["artist"], "A. Writer");
        assert_eq!(info.tags["composer"], "A. Reader");
        assert_eq!(info.tags["comment"], "Synthetic speech.");

        let mp3 = dir.path().join("01.mp3");
        tools
            .write_chapter(&chapters[0], &tags, 1, "mp3", &mp3, &cancel)
            .await
            .unwrap();
        assert_eq!(
            tools.probe(&mp3, &cancel).await.unwrap().tags["album"],
            "A Book"
        );
    }
}
