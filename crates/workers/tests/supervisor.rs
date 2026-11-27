//! Exercises the supervisor against a real Python child process.
//! Needs `python` on PATH (or `NF_TEST_PYTHON`); no GPU and no third-party packages.
#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::time::Duration;

use nf_workers::{Update, WorkerError, WorkerProcess, WorkerSpec};
use serde_json::json;
use tokio_util::sync::CancellationToken;

fn spec() -> WorkerSpec {
    let python = std::env::var_os("NF_TEST_PYTHON").unwrap_or_else(|| {
        if cfg!(windows) {
            "python".into()
        } else {
            "python3".into()
        }
    });
    let mut spec = WorkerSpec::new("fake", python);
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake_worker.py");
    spec.args = vec!["-u".into(), script.into()];
    spec.heartbeat_timeout = Duration::from_secs(10);
    spec.cancel_grace = Duration::from_millis(700);
    spec
}

/// Starts `method` and cancels it once the worker reports progress.
async fn cancel_after_start(worker: &mut WorkerProcess, method: &str) -> Result<(), WorkerError> {
    let cancel = CancellationToken::new();
    let trigger = cancel.clone();
    worker
        .request(method, json!({}), None, &cancel, move |_| trigger.cancel())
        .await
        .map(|_| ())
}

#[tokio::test]
async fn round_trip_with_progress_logs_and_noisy_libraries() {
    let mut worker = WorkerProcess::spawn(&spec()).await.unwrap();
    assert!(worker.methods().iter().any(|m| m == "echo"));
    let mut updates = Vec::new();
    let result = worker
        .request(
            "echo",
            json!({"n": 1}),
            None,
            &CancellationToken::new(),
            |u| updates.push(u),
        )
        .await
        .unwrap();
    assert_eq!(result, json!({"echo": {"n": 1}}));
    assert!(updates.contains(&Update::Progress {
        fraction: 0.5,
        message: "halfway".into()
    }));
    assert!(updates.contains(&Update::Log {
        level: "info".into(),
        message: "a log line[31m".into()
    }));
    worker.shutdown().await;
}

#[tokio::test]
async fn cooperative_cancel_keeps_the_worker_alive() {
    let mut worker = WorkerProcess::spawn(&spec()).await.unwrap();
    let outcome = cancel_after_start(&mut worker, "cooperative").await;
    assert!(
        matches!(outcome, Err(WorkerError::Cancelled)),
        "{outcome:?}"
    );
    assert!(worker.is_alive());
    worker.shutdown().await;
}

#[tokio::test]
async fn unresponsive_cancel_kills_the_worker() {
    let mut worker = WorkerProcess::spawn(&spec()).await.unwrap();
    let outcome = cancel_after_start(&mut worker, "stubborn").await;
    assert!(
        matches!(outcome, Err(WorkerError::Cancelled)),
        "{outcome:?}"
    );
    assert!(!worker.is_alive());
}

#[tokio::test]
async fn crashes_and_typed_errors_are_reported() {
    let cancel = CancellationToken::new();
    let mut worker = WorkerProcess::spawn(&spec()).await.unwrap();
    match worker
        .request("fail", json!({}), None, &cancel, |_| {})
        .await
    {
        Err(WorkerError::Remote {
            code, retryable, ..
        }) => {
            assert_eq!(code, "out_of_memory");
            assert!(retryable);
        }
        other => panic!("{other:?}"),
    }
    match worker
        .request("crash", json!({}), None, &cancel, |_| {})
        .await
    {
        Err(WorkerError::Exited {
            status,
            stderr_tail,
        }) => {
            assert!(status.contains('3'), "{status}");
            assert!(stderr_tail.contains("simulated segfault"), "{stderr_tail}");
        }
        other => panic!("{other:?}"),
    }
    assert!(!worker.is_alive());
}

#[tokio::test]
async fn silence_triggers_the_watchdog() {
    let mut quiet = spec();
    // Shorter than the fake worker's 200 ms heartbeat, so it looks hung.
    quiet.heartbeat_timeout = Duration::from_millis(50);
    let mut worker = WorkerProcess::spawn(&quiet).await.unwrap();
    let outcome = worker
        .request(
            "stubborn",
            json!({}),
            None,
            &CancellationToken::new(),
            |_| {},
        )
        .await;
    assert!(
        matches!(outcome, Err(WorkerError::Unresponsive)),
        "{outcome:?}"
    );
}

#[tokio::test]
async fn a_heartbeating_but_stuck_request_times_out() {
    let mut limited = spec();
    limited.request_timeout = Duration::from_millis(600);
    let mut worker = WorkerProcess::spawn(&limited).await.unwrap();
    let outcome = worker
        .request(
            "stubborn",
            json!({}),
            None,
            &CancellationToken::new(),
            |_| {},
        )
        .await;
    assert!(
        matches!(outcome, Err(WorkerError::TimedOut { .. })),
        "{outcome:?}"
    );
    assert!(!worker.is_alive());
}

#[tokio::test]
async fn missing_program_is_a_spawn_error() {
    let spec = WorkerSpec::new("nope", "definitely-not-a-real-program-nf");
    assert!(matches!(
        WorkerProcess::spawn(&spec).await,
        Err(WorkerError::Spawn { .. })
    ));
}
