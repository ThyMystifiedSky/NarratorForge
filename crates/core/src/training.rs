//! Settings of a LoRA training run.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TrainingConfig {
    pub steps: u32,
    pub batch_size: u32,
    pub grad_accum_steps: u32,
    pub learning_rate: f64,
    pub lora_rank: u32,
    pub lora_alpha: u32,
    /// Steps between checkpoints; a stopped run resumes from the last one.
    pub save_interval: u32,
    /// Steps between measurements on the held-out chapters.
    pub valid_interval: u32,
}

impl Default for TrainingConfig {
    fn default() -> Self {
        Self {
            steps: 1000,
            // 4 x 4 trains 1.8 times as fast as 2 x 8 on a 32 GB card, with the same
            // effective batch of 16.
            batch_size: 4,
            grad_accum_steps: 4,
            learning_rate: 1e-4,
            lora_rank: 32,
            lora_alpha: 32,
            save_interval: 250,
            // Measuring generates audio too and costs most of a minute, so not often.
            valid_interval: 250,
        }
    }
}

impl TrainingConfig {
    pub fn validate(&self) -> Result<(), String> {
        let within = |name: &str, value: u32, low: u32, high: u32| {
            if (low..=high).contains(&value) {
                Ok(())
            } else {
                Err(format!("{name} must be between {low} and {high}"))
            }
        };
        within("steps", self.steps, 10, 200_000)?;
        within("batch_size", self.batch_size, 1, 16)?;
        within("grad_accum_steps", self.grad_accum_steps, 1, 64)?;
        within("lora_rank", self.lora_rank, 4, 128)?;
        within("lora_alpha", self.lora_alpha, 1, 256)?;
        within("save_interval", self.save_interval, 10, 200_000)?;
        within("valid_interval", self.valid_interval, 10, 200_000)?;
        if !(1e-6..=1e-2).contains(&self.learning_rate) {
            return Err("learning_rate must be between 0.000001 and 0.01".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid_and_extremes_are_not() {
        assert!(TrainingConfig::default().validate().is_ok());
        for bad in [
            TrainingConfig {
                steps: 1,
                ..Default::default()
            },
            TrainingConfig {
                learning_rate: 1.0,
                ..Default::default()
            },
            TrainingConfig {
                learning_rate: f64::NAN,
                ..Default::default()
            },
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
    }
}
