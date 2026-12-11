use serde::{Deserialize, Serialize};

/// Punctuation cues that can be matched without inferring the character's emotions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    Statement,
    Question,
    Exclamation,
    Hesitation,
}

impl Delivery {
    pub const ALL: [Self; 4] = [
        Self::Statement,
        Self::Question,
        Self::Exclamation,
        Self::Hesitation,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Statement => "statement",
            Self::Question => "question",
            Self::Exclamation => "exclamation",
            Self::Hesitation => "hesitation",
        }
    }

    /// Use the same cues when cataloguing the recording and speaking a new line.
    pub fn of(text: &str) -> Self {
        let end = text.trim_end_matches(|ch: char| {
            ch.is_whitespace() || matches!(ch, '”' | '’' | '"' | '\'' | ')' | ']' | '»')
        });
        if end.ends_with('?') {
            Self::Question
        } else if end.ends_with('!') {
            Self::Exclamation
        } else if text.contains('…') || text.contains("...") || end.ends_with('—') {
            Self::Hesitation
        } else {
            Self::Statement
        }
    }
}
