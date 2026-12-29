//! Prepares a separate cast revision while reusing the original narration audio.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use nf_core::{
    JobKind,
    narration::{link_only, stat_label},
    verify::token_spans,
};
use nf_database::{Production, Segment};
use uuid::Uuid;

use crate::app::{App, AppError, ProductionInput, production_settings};
use crate::production::ProductionSettings;

fn invalid(message: &str) -> AppError {
    AppError::Invalid(message.into())
}

pub(crate) struct CastRevision {
    source: Uuid,
    folder: PathBuf,
    settings: ProductionSettings,
    readings: Vec<nf_core::narration::Pronunciation>,
    segments: Vec<Segment>,
}

impl App {
    pub(crate) async fn revise_production_cast(
        &self,
        source: Uuid,
        book: Uuid,
        title: Option<String>,
    ) -> Result<Production, AppError> {
        let _queueing = self.queueing.lock().await;
        let original = self.require_production(source).await?;
        for kind in [JobKind::ProductionRender, JobKind::ProductionExport] {
            if self.unfinished_for(kind, source).await?.is_some() {
                return Err(invalid("wait for the original audiobook's jobs to finish"));
            }
        }
        let settings = production_settings(&original)?;
        if settings.book_id.is_some_and(|saved| saved != book) {
            return Err(invalid(
                "choose the ebook used to produce the original audiobook",
            ));
        }
        let segments = self.db.segments(source, None, 0, u32::MAX).await?;
        if segments.is_empty()
            || segments
                .iter()
                .any(|s| s.audio.is_none() && !link_only(&s.text))
        {
            return Err(invalid(
                "finish generating the original audiobook before revising it",
            ));
        }
        let chapters = segments.iter().map(|s| s.chapter).collect::<BTreeSet<_>>();
        let input = ProductionInput {
            book_id: book,
            automatic: false,
            remember_series_voice: false,
            title: Some(title.unwrap_or_else(|| format!("{} – cast revision", original.title))),
            chapters: Some(chapters.into_iter().collect()),
            provider: Some(settings.provider.clone()),
            voice_run: None,
            voice_step: None,
            voice_description: None,
            reference_sample_id: None,
            audio_only_reference: false,
            consent: false,
            narrator: Some(original.narrator),
            seed: None,
            verify: None,
            character_voices: Some(true),
        };
        let mut linked = settings.clone();
        linked.book_id = Some(book);
        let revision = CastRevision {
            readings: linked.readings(&self.db).await?,
            source,
            folder: self.production_folder(source),
            settings,
            segments,
        };
        self.create_production_with_revision(input, Some(revision))
            .await
    }
}

fn book_text(segment: &Segment) -> &str {
    segment.original_text.as_deref().unwrap_or(&segment.text)
}

fn book_words(segments: &[Segment]) -> impl Iterator<Item = (i64, String)> + '_ {
    segments.iter().flat_map(|s| {
        token_spans(book_text(s))
            .into_iter()
            .map(|(word, _)| (s.chapter, word))
    })
}

fn segment_keys(segments: &[Segment]) -> Vec<String> {
    segments
        .iter()
        .map(|s| {
            format!(
                "{}\n{}\n{}",
                s.chapter,
                s.speaker.as_deref().unwrap_or(""),
                book_text(s)
            )
        })
        .collect()
}

async fn keep_audio(from: &Path, to: &Path) -> Result<(), AppError> {
    if tokio::fs::hard_link(from, to).await.is_err() {
        tokio::fs::copy(from, to).await?;
    }
    Ok(())
}

impl CastRevision {
    pub(crate) async fn reuse(
        self,
        folder: &Path,
        settings: &mut ProductionSettings,
        segments: &mut [Segment],
    ) -> Result<(), AppError> {
        if !book_words(&self.segments).eq(book_words(segments)) {
            return Err(invalid(
                "this ebook's chapter text differs from the original audiobook",
            ));
        }
        let old_audio = self.folder.join("segments");
        let new_audio = folder.join("segments");
        tokio::fs::create_dir_all(&new_audio).await?;

        let matches = nf_datasets::align(&segment_keys(segments), &segment_keys(&self.segments));
        let mut kept_edits = 0;
        for (segment, original) in segments.iter_mut().zip(matches) {
            let Some(original) = original.map(|index| &self.segments[index]) else {
                continue;
            };
            if segment.speaker.is_some() {
                continue;
            }
            if original.original_text.is_some() {
                kept_edits += 1;
                segment.text.clone_from(&original.text);
                segment.original_text.clone_from(&original.original_text);
            }
            if stat_label(&segment.text).is_some()
                || nf_core::narration::contains_link(&segment.text)
                || crate::review::outdated_reading(original, &self.readings)
            {
                continue;
            }
            let Some(file) = original.audio.as_deref() else {
                continue;
            };
            let mut components = Path::new(file).components();
            if !matches!(
                (components.next(), components.next()),
                (Some(Component::Normal(_)), None)
            ) {
                return Err(invalid("an original passage has an invalid audio filename"));
            }
            let file_name = format!("reused-{:06}.wav", segment.position);
            keep_audio(&old_audio.join(file), &new_audio.join(&file_name)).await?;
            segment.audio = Some(file_name);
            segment.status.clone_from(&original.status);
            segment.duration_secs = original.duration_secs;
            segment.heard.clone_from(&original.heard);
            segment.error.clone_from(&original.error);
            segment.takes_asked = original.takes_asked;
            segment.review_note.clone_from(&original.review_note);
            segment.quality_issue.clone_from(&original.quality_issue);
        }
        if kept_edits
            != self
                .segments
                .iter()
                .filter(|s| s.original_text.is_some())
                .count()
        {
            return Err(invalid(
                "a changed voice boundary crosses a manual passage edit",
            ));
        }

        let mut original = self.settings;
        if let Some(reference) = &mut original.reference {
            let destination = folder.join("reference.flac");
            keep_audio(&reference.path, &destination).await?;
            reference.path = destination;
        }
        if let Some(voice) = original
            .designed_voices()
            .into_iter()
            .find(|voice| voice.key == "narrator")
        {
            keep_audio(&voice.clip(&old_audio), &voice.clip(&new_audio)).await?;
        }
        original.book_id = settings.book_id;
        original.revision_of = Some(self.source);
        original.series_id = settings.series_id;
        original.cast = std::mem::take(&mut settings.cast);
        *settings = original;
        Ok(())
    }
}
