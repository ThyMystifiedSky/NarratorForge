//! Newline-delimited JSON over stdin/stdout. See `contracts/worker-protocol.md`.
//! The Python side lives in `workers/common/nf_worker`; both are tested against
//! `contracts/fixtures/protocol_v1.jsonl`.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

pub const PROTOCOL_VERSION: u32 = 1;

/// Rust to worker, written to the worker's stdin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HostMessage {
    Hello {
        protocol_versions: Vec<u32>,
    },
    Request {
        id: Uuid,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        job_id: Option<Uuid>,
        method: String,
        params: Value,
    },
    Cancel {
        id: Uuid,
    },
    Shutdown,
}

/// Worker to Rust, written to the worker's stdout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WorkerMessage {
    Ready {
        protocol_version: u32,
        worker: String,
        worker_version: String,
        methods: Vec<String>,
        pid: u32,
    },
    Progress {
        id: Uuid,
        fraction: f64,
        message: String,
    },
    Log {
        level: String,
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<Uuid>,
    },
    Metric {
        id: Uuid,
        name: String,
        value: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<u64>,
    },
    Heartbeat {
        busy: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gpu_memory_reserved_mib: Option<u64>,
    },
    Result {
        id: Uuid,
        data: Value,
    },
    Error {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<Uuid>,
        code: String,
        message: String,
        retryable: bool,
    },
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn every_contract_fixture_round_trips() {
        let fixtures = include_str!("../../../contracts/fixtures/protocol_v1.jsonl");
        let mut seen = 0;
        for line in fixtures.lines().filter(|l| !l.trim().is_empty()) {
            let entry: Value = serde_json::from_str(line).unwrap();
            let message = entry["message"].clone();
            let again = match entry["from"].as_str().unwrap() {
                "host" => serde_json::to_value(
                    serde_json::from_value::<HostMessage>(message.clone()).unwrap(),
                ),
                "worker" => serde_json::to_value(
                    serde_json::from_value::<WorkerMessage>(message.clone()).unwrap(),
                ),
                other => panic!("unknown sender {other}"),
            }
            .unwrap();
            assert_eq!(again, message, "{line}");
            seen += 1;
        }
        assert_eq!(seen, 11);
    }
}
