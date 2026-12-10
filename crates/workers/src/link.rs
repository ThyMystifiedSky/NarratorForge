//! Messages between a hub and a GPU node: JSON text frames on one WebSocket that the node
//! opens. The node runs workers on the hub's behalf; each worker is a session. Files travel
//! separately over HTTP. See `contracts/worker-protocol.md`, "GPU nodes".

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::io::AsyncReadExt;
use uuid::Uuid;

use crate::{Update, WorkerError};

pub const LINK_VERSION: u32 = 1;

/// The hub's path for the node to connect to, relative to its address.
pub const CONNECT_PATH: &str = "/api/node/connect";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuState {
    pub name: String,
    pub total_mib: u64,
    pub free_mib: u64,
}

/// Whether the node can run one kind of worker; `problem` says why not.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Readiness {
    pub kind: String,
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteError {
    pub code: String,
    pub message: String,
    pub retryable: bool,
}

impl From<&WorkerError> for RemoteError {
    fn from(error: &WorkerError) -> Self {
        match error {
            WorkerError::Remote {
                code,
                message,
                retryable,
            } => Self {
                code: code.clone(),
                message: message.clone(),
                retryable: *retryable,
            },
            WorkerError::Cancelled => Self {
                code: "cancelled".into(),
                message: "cancelled".into(),
                retryable: false,
            },
            other => Self {
                code: "worker_failed".into(),
                message: other.to_string(),
                retryable: false,
            },
        }
    }
}

impl From<RemoteError> for WorkerError {
    fn from(error: RemoteError) -> Self {
        if error.code == "cancelled" {
            Self::Cancelled
        } else {
            Self::Remote {
                code: error.code,
                message: error.message,
                retryable: error.retryable,
            }
        }
    }
}

/// One input file the hub offers for a request. For a folder, `relative` places it inside.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputFile {
    pub param: String,
    pub relative: Option<String>,
    pub sha256: String,
    pub size: u64,
}

/// From the node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum NodeMessage {
    Hello {
        name: String,
        version: String,
        link_version: u32,
        gpu: Option<GpuState>,
        workers: Vec<Readiness>,
    },
    Status {
        gpu: Option<GpuState>,
    },
    Opened {
        session: Uuid,
    },
    Update {
        session: Uuid,
        update: Update,
    },
    Result {
        session: Uuid,
        data: Value,
    },
    Error {
        session: Uuid,
        error: RemoteError,
    },
    /// The worker is gone; the session cannot be used again.
    Closed {
        session: Uuid,
        reason: String,
    },
}

/// From the hub.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HubMessage {
    Welcome {
        node_id: Uuid,
        name: String,
    },
    Open {
        session: Uuid,
        kind: String,
        request_timeout_secs: u64,
        heartbeat_timeout_secs: u64,
    },
    Request {
        session: Uuid,
        method: String,
        params: Value,
        job_id: Option<Uuid>,
        inputs: Vec<InputFile>,
    },
    Cancel {
        session: Uuid,
    },
    Close {
        session: Uuid,
    },
}

/// Where a node uploads one output file: `/api/node/sessions/{session}/outputs/{param}`, plus
/// the file's place inside a folder.
pub fn output_path(session: Uuid, param: &str, relative: Option<&str>) -> String {
    match relative {
        Some(relative) => format!("/api/node/sessions/{session}/outputs/{param}/{relative}"),
        None => format!("/api/node/sessions/{session}/outputs/{param}"),
    }
}

pub fn input_path(sha256: &str) -> String {
    format!("/api/node/files/{sha256}")
}

/// How a node names, in a result, a path it was given for a parameter: the hub turns
/// `nf-path:output_dir/checkpoints` back into its own folder.
pub const PATH_REF_PREFIX: &str = "nf-path:";

pub fn path_ref(param: &str) -> String {
    format!("{PATH_REF_PREFIX}{param}")
}

/// Rewrites every string in `value` that starts with one of the `from` prefixes, joining the
/// rest with `/`.
pub fn replace_path_prefixes(value: &mut Value, pairs: &[(String, String)]) {
    match value {
        Value::String(text) => {
            for (from, to) in pairs {
                if let Some(rest) = text.strip_prefix(from.as_str())
                    && (rest.is_empty() || rest.starts_with(['/', '\\']))
                {
                    *text = format!("{to}{}", rest.replace('\\', "/"));
                    return;
                }
            }
        }
        Value::Array(items) => items
            .iter_mut()
            .for_each(|v| replace_path_prefixes(v, pairs)),
        Value::Object(map) => map
            .values_mut()
            .for_each(|v| replace_path_prefixes(v, pairs)),
        _ => {}
    }
}

/// Lowercase hex SHA-256 of a file's contents.
pub async fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut file = tokio::fs::File::open(path).await?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buffer).await?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

pub fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A `/`-separated path from the other side as a path inside a folder, or `None` if it
/// could leave the folder or name something unusual.
pub fn safe_relative(relative: &str) -> Option<PathBuf> {
    let mut path = PathBuf::new();
    for part in relative.split('/') {
        let plain = !part.is_empty()
            && part != "."
            && part != ".."
            && part.len() <= 255
            && !part.chars().any(|c| {
                c.is_control() || matches!(c, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            });
        if !plain {
            return None;
        }
        path.push(part);
    }
    (!path.as_os_str().is_empty()).then_some(path)
}

/// Every file under `dir`, with its `/`-separated place inside it. Links are not followed.
pub fn files_under(dir: &Path) -> std::io::Result<Vec<(PathBuf, String)>> {
    let mut found = Vec::new();
    let mut pending = vec![(dir.to_path_buf(), String::new())];
    while let Some((folder, prefix)) = pending.pop() {
        for entry in std::fs::read_dir(&folder)? {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let relative = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            let kind = entry.file_type()?;
            if kind.is_dir() {
                pending.push((entry.path(), relative));
            } else if kind.is_file() {
                found.push((entry.path(), relative));
            }
        }
    }
    found.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_stay_inside() {
        assert_eq!(
            safe_relative("step_100/lora.safetensors"),
            Some(PathBuf::from("step_100").join("lora.safetensors"))
        );
        for bad in ["", "../x", "a/../b", "/abs", "a//b", "C:x", "a\\b", "./a"] {
            assert_eq!(safe_relative(bad), None, "{bad}");
        }
    }

    #[test]
    fn hashes_are_lowercase_hex() {
        assert!(is_sha256(&"ab".repeat(32)));
        assert!(!is_sha256(&"AB".repeat(32)));
        assert!(!is_sha256("abc"));
    }

    #[test]
    fn messages_are_tagged_json() {
        let message = HubMessage::Cancel {
            session: Uuid::nil(),
        };
        let text = serde_json::to_string(&message).unwrap_or_default();
        assert_eq!(
            text,
            r#"{"type":"cancel","session":"00000000-0000-0000-0000-000000000000"}"#
        );
        let update = NodeMessage::Update {
            session: Uuid::nil(),
            update: Update::Progress {
                fraction: 0.5,
                message: "half".into(),
            },
        };
        let back: Result<NodeMessage, _> =
            serde_json::from_str(&serde_json::to_string(&update).unwrap_or_default());
        assert_eq!(back.ok(), Some(update));
    }

    #[test]
    fn fixtures_parse_and_serialize_unchanged() {
        let fixtures = include_str!("../../../contracts/fixtures/link_v1.jsonl");
        let mut count = 0;
        for line in fixtures.lines().filter(|l| !l.trim().is_empty()) {
            let entry: Value = serde_json::from_str(line).unwrap_or_default();
            let message = entry["message"].clone();
            let again = match entry["from"].as_str() {
                Some("node") => serde_json::from_value::<NodeMessage>(message.clone())
                    .and_then(serde_json::to_value),
                Some("hub") => serde_json::from_value::<HubMessage>(message.clone())
                    .and_then(serde_json::to_value),
                other => panic!("unknown sender {other:?}"),
            };
            assert_eq!(again.ok(), Some(message), "{line}");
            count += 1;
        }
        assert_eq!(count, 13);
    }

    #[test]
    fn result_paths_return_to_the_hub() {
        let mut data = serde_json::json!({
            "checkpoint": "nf-path:output_dir\\checkpoints",
            "other": "nf-path:output_directory",
            "list": ["nf-path:output_dir"],
        });
        replace_path_prefixes(
            &mut data,
            &[("nf-path:output_dir".into(), "D:/voices/run".into())],
        );
        assert_eq!(data["checkpoint"], "D:/voices/run/checkpoints");
        assert_eq!(data["other"], "nf-path:output_directory");
        assert_eq!(data["list"][0], "D:/voices/run");
    }

    #[test]
    fn cancellation_survives_the_trip() {
        let error = RemoteError::from(&WorkerError::Cancelled);
        assert!(matches!(WorkerError::from(error), WorkerError::Cancelled));
    }
}
