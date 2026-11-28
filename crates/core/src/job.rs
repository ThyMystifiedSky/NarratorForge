//! Job model and the explicit job state machine.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub type JobId = Uuid;

macro_rules! string_enum {
    ($(#[$m:meta])* $name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name { $(#[serde(rename = $text)] $variant),+ }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            pub fn as_str(self) -> &'static str {
                match self { $($name::$variant => $text),+ }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl FromStr for $name {
            type Err = String;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                match s {
                    $($text => Ok($name::$variant),)+
                    other => Err(format!(concat!("unknown ", stringify!($name), ": {}"), other)),
                }
            }
        }
    };
}

string_enum!(
    /// Only kinds with a registered handler are listed; new kinds arrive with their features.
    JobKind {
        SpeechSynthesis => "speech_synthesis",
        ModelDownload => "model_download",
        ModelVerify => "model_verify",
        AudioImport => "audio_import",
        BookImport => "book_import",
        RecordingTranscribe => "recording_transcribe",
        DatasetBuild => "dataset_build",
        DatasetExport => "dataset_export",
        LoraTraining => "lora_training",
        ProductionRender => "production_render",
        ProductionExport => "production_export",
        CharacterAnalysis => "character_analysis",
    }
);

string_enum!(JobStatus {
    Queued => "queued",
    Running => "running",
    Succeeded => "succeeded",
    Failed => "failed",
    Cancelled => "cancelled",
    Interrupted => "interrupted",
});

impl JobStatus {
    /// The only legal transitions. `Succeeded` is final.
    pub fn can_transition_to(self, next: JobStatus) -> bool {
        use JobStatus::*;
        matches!(
            (self, next),
            (Queued, Running | Cancelled | Failed)
                | (
                    Running,
                    Succeeded | Failed | Cancelled | Interrupted | Queued
                )
                | (Interrupted | Failed, Queued | Cancelled)
                | (Cancelled, Queued)
        )
    }

    pub fn is_terminal(self) -> bool {
        !matches!(self, JobStatus::Queued | JobStatus::Running)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceRequirements {
    /// Takes the exclusive GPU slot.
    pub gpu: bool,
    /// Free VRAM needed before the job may start.
    pub vram_mib: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    pub id: JobId,
    pub kind: JobKind,
    pub status: JobStatus,
    pub priority: i64,
    pub params: serde_json::Value,
    pub result: Option<serde_json::Value>,
    pub error: Option<String>,
    pub progress: f64,
    pub message: Option<String>,
    pub attempts: i64,
    pub max_attempts: i64,
    pub cancel_requested: bool,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn succeeded_is_final() {
        for next in JobStatus::ALL {
            assert!(!JobStatus::Succeeded.can_transition_to(*next));
        }
    }

    #[test]
    fn interrupted_can_only_be_requeued_or_cancelled() {
        for next in JobStatus::ALL {
            let allowed = matches!(next, JobStatus::Queued | JobStatus::Cancelled);
            assert_eq!(
                JobStatus::Interrupted.can_transition_to(*next),
                allowed,
                "{next}"
            );
        }
    }

    #[test]
    fn strings_round_trip() {
        for status in JobStatus::ALL {
            assert_eq!(status.as_str().parse::<JobStatus>(), Ok(*status));
        }
        for kind in JobKind::ALL {
            assert_eq!(kind.as_str().parse::<JobKind>(), Ok(*kind));
        }
        assert!("nope".parse::<JobKind>().is_err());
    }
}
