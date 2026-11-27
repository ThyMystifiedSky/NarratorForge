//! In-process event fan-out used for live progress (SSE, CLI).

use serde::Serialize;
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::job::{Job, JobId};

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    Job {
        job: Box<Job>,
    },
    WorkerLog {
        job_id: Option<JobId>,
        level: String,
        message: String,
    },
    GenerationCreated {
        generation_id: Uuid,
        job_id: JobId,
    },
}

#[derive(Debug, Clone)]
pub struct EventBus(broadcast::Sender<Event>);

impl Default for EventBus {
    fn default() -> Self {
        Self(broadcast::channel(512).0)
    }
}

impl EventBus {
    pub fn publish(&self, event: Event) {
        // No subscribers is a normal state.
        let _ = self.0.send(event);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.0.subscribe()
    }
}
