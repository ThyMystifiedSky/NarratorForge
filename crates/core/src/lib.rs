//! Domain types shared by every NarratorForge component. No HTTP, database or UI frameworks here.

pub mod config;
pub mod events;
pub mod hearing;
pub mod job;
pub mod narration;
pub mod numbers;
pub mod speech;
pub mod training;
pub mod verify;

pub use config::{AppConfig, ConfigError, ConfigOverrides, GPU_AUTO, GPU_LOCAL, RuntimeSettings};
pub use events::{Event, EventBus};
pub use job::{Job, JobId, JobKind, JobStatus, ResourceRequirements};

/// Milliseconds since the Unix epoch.
pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
