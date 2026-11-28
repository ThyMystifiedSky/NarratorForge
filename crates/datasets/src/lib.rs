//! Turning an ebook and a timed transcript of its narration into training samples.
//! Pure functions: no files, database or models.

mod align;
mod chunks;
mod echo;
mod segment;
mod sentences;
mod transcript;

use serde::{Deserialize, Serialize};

pub use align::align;
pub use chunks::{Chunk, chunks};
pub use segment::{
    Difference, Rejection, Sample, SegmentOptions, SentenceMatch, Silence, segment, snap_to_silence,
};
pub use sentences::{Sentence, sentences};
pub use transcript::{MIN_WORD_PROBABILITY, segment_transcript};

/// One transcribed word, timed within its audio file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpokenWord {
    pub text: String,
    pub file: u32,
    /// The audio chapter it was transcribed from.
    pub chapter: u32,
    pub start_secs: f64,
    pub end_secs: f64,
    pub confidence: Option<f64>,
}
