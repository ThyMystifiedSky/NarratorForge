//! Speech synthesis request types shared by the API, scheduler and providers.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub const MAX_TEXT_CHARS: usize = 2_000;
pub const MAX_VOICE_DESCRIPTION_CHARS: usize = 200;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReferenceAudio {
    pub path: PathBuf,
    /// Exact transcript of the clip; enables continuation-style cloning.
    pub transcript: Option<String>,
    /// The user's statement that they hold the rights and the speaker's consent.
    pub consent_confirmed: bool,
}

/// A trained adapter to speak with: one checkpoint of a training run.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Voice {
    pub run_id: uuid::Uuid,
    pub step: u32,
    /// For people: narrator and run name.
    pub name: String,
    /// Folder holding the adapter weights and their `lora_config.json`.
    pub adapter_dir: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SynthesisRequest {
    pub text: String,
    #[serde(default)]
    pub voice_description: Option<String>,
    #[serde(default)]
    pub reference: Option<ReferenceAudio>,
    #[serde(default)]
    pub voice: Option<Voice>,
    pub cfg_value: f64,
    pub inference_timesteps: u32,
    pub seed: u32,
}

impl SynthesisRequest {
    pub fn validate(&self) -> Result<(), String> {
        if self.text.trim().is_empty() {
            return Err("text must not be empty".into());
        }
        let chars = self.text.chars().count();
        if chars > MAX_TEXT_CHARS {
            return Err(format!(
                "text is {chars} characters; the limit is {MAX_TEXT_CHARS}"
            ));
        }
        if let Some(voice) = &self.voice_description {
            if voice.chars().count() > MAX_VOICE_DESCRIPTION_CHARS {
                return Err(format!(
                    "voice description exceeds {MAX_VOICE_DESCRIPTION_CHARS} characters"
                ));
            }
            // VoxCPM2 reads a leading "(...)" as the description, so it must not nest.
            if voice.contains(['(', ')']) {
                return Err("voice description must not contain parentheses".into());
            }
        }
        if !(1.0..=5.0).contains(&self.cfg_value) {
            return Err("cfg_value must be between 1.0 and 5.0".into());
        }
        if !(4..=50).contains(&self.inference_timesteps) {
            return Err("inference_timesteps must be between 4 and 50".into());
        }
        if let Some(reference) = &self.reference
            && !reference.consent_confirmed
        {
            return Err("voice adaptation requires confirmed rights and speaker consent".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> SynthesisRequest {
        SynthesisRequest {
            text: "Hello".into(),
            voice_description: None,
            reference: None,
            voice: None,
            cfg_value: 2.0,
            inference_timesteps: 10,
            seed: 1,
        }
    }

    #[test]
    fn accepts_defaults_and_rejects_bad_input() {
        assert!(request().validate().is_ok());
        let bad = [
            SynthesisRequest {
                text: "  ".into(),
                ..request()
            },
            SynthesisRequest {
                text: "a".repeat(MAX_TEXT_CHARS + 1),
                ..request()
            },
            SynthesisRequest {
                voice_description: Some("a) b".into()),
                ..request()
            },
            SynthesisRequest {
                cfg_value: f64::NAN,
                ..request()
            },
            SynthesisRequest {
                inference_timesteps: 0,
                ..request()
            },
        ];
        for request in bad {
            assert!(request.validate().is_err(), "{request:?}");
        }
    }

    #[test]
    fn reference_requires_consent() {
        let reference = ReferenceAudio {
            path: "a.wav".into(),
            transcript: None,
            consent_confirmed: false,
        };
        assert!(
            SynthesisRequest {
                reference: Some(reference),
                ..request()
            }
            .validate()
            .is_err()
        );
    }
}
