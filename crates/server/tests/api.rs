//! The HTTP API and the whole synthesis pipeline, with a stand-in worker and a tiny model.
//! Needs `python` on PATH (or `NF_TEST_PYTHON`); no GPU.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use nf_core::{AppConfig, ConfigOverrides};
use nf_models::{ModelFile, ModelSpec};
use nf_server::{App, AppError, AppOptions};
use serde_json::{Value, json};
use tower::ServiceExt;

// A one-file "model" whose content is "hello".
static TINY: ModelSpec = ModelSpec {
    id: "voxcpm2",
    display_name: "Test model",
    repo: "test/tiny",
    revision: "rev1",
    weights_license: "none",
    sample_rate: 48_000,
    files: &[ModelFile {
        name: "w.bin",
        size: 5,
        sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824",
    }],
};

static TINY_ASR: ModelSpec = ModelSpec {
    id: "whisper-large-v3",
    display_name: "Test transcriber",
    repo: "test/asr",
    revision: "rev1",
    weights_license: "none",
    sample_rate: 16_000,
    files: &[ModelFile {
        name: "w.bin",
        size: 5,
        sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824",
    }],
};

fn config(dir: &Path, token: Option<&str>) -> AppConfig {
    AppConfig::load(ConfigOverrides {
        data_dir: Some(dir.into()),
        workers_dir: Some(dir.join("no-workers")),
        web_dir: Some(dir.join("no-web")),
        api_token: token.map(String::from),
        ..Default::default()
    })
    .unwrap()
}

fn options() -> AppOptions {
    let python = std::env::var_os("NF_TEST_PYTHON").unwrap_or_else(|| {
        if cfg!(windows) {
            "python".into()
        } else {
            "python3".into()
        }
    });
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake_voxcpm.py");
    AppOptions {
        hf_hub_dir: Some(None),
        speech_model: Some(&TINY),
        speech_command: Some((
            PathBuf::from(&python),
            vec!["-u".into(), script.clone().into()],
        )),
        transcription_model: Some(&TINY_ASR),
        transcription_command: Some((PathBuf::from(python), vec!["-u".into(), script.into()])),
        training_command: None,
        ignore_gpu: true,
    }
}

struct Server {
    dir: tempfile::TempDir,
    app: Arc<App>,
    router: Router,
}

async fn server(token: Option<&str>, install_model: bool) -> Server {
    let dir = tempfile::tempdir().unwrap();
    if install_model {
        let model = dir.path().join("models/test--tiny/rev1");
        std::fs::create_dir_all(&model).unwrap();
        std::fs::write(model.join("w.bin"), "hello").unwrap();
    }
    let app = App::start_with(config(dir.path(), token), options())
        .await
        .unwrap();
    let router = nf_server::router(app.clone());
    Server { dir, app, router }
}

struct Reply {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: Vec<u8>,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
}

fn request(method: &str, uri: &str) -> axum::http::request::Builder {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "127.0.0.1:7878")
}

async fn send(server: &Server, request: Request<Body>) -> Reply {
    let response = server.router.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let body = to_bytes(body, 1 << 20).await.unwrap().to_vec();
    Reply {
        status: parts.status,
        headers: parts.headers,
        body,
    }
}

async fn get(server: &Server, uri: &str) -> Reply {
    send(server, request("GET", uri).body(Body::empty()).unwrap()).await
}

async fn post(server: &Server, uri: &str, body: Value) -> Reply {
    let request = request("POST", uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    send(server, request).await
}

async fn wait_for(server: &Server, job_id: &str, status: &str) -> Value {
    for _ in 0..600 {
        let job = get(server, &format!("/api/jobs/{job_id}")).await.json()["job"].clone();
        if job["status"] == status {
            return job;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!(
        "job did not become {status}: {}",
        get(server, &format!("/api/jobs/{job_id}")).await.json()
    );
}

async fn submit(server: &Server, text: &str) -> String {
    let reply = post(server, "/api/speech", json!({ "text": text })).await;
    assert_eq!(reply.status, StatusCode::ACCEPTED, "{}", reply.json());
    reply.json()["id"].as_str().unwrap().to_string()
}

/// A server whose transcription model is installed too, so speech gets checked.
async fn checking_server() -> Server {
    let server = server(None, true).await;
    let model = server.dir.path().join("models/test--asr/rev1");
    std::fs::create_dir_all(&model).unwrap();
    std::fs::write(model.join("w.bin"), "hello").unwrap();
    server
}

async fn generate(server: &Server, body: Value) -> (Value, Value) {
    let reply = post(server, "/api/speech", body).await;
    assert_eq!(reply.status, StatusCode::ACCEPTED, "{}", reply.json());
    let id = reply.json()["id"].as_str().unwrap().to_string();
    let job = wait_for(server, &id, "succeeded").await;
    let generations = get(server, "/api/generations").await.json();
    let generation = generations["generations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["job_id"] == json!(id))
        .unwrap()
        .clone();
    (job, generation)
}

fn audio_files(server: &Server) -> Vec<String> {
    std::fs::read_dir(server.dir.path().join("artifacts/audio"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

#[tokio::test]
async fn clean_speech_passes_on_the_first_take() {
    let server = checking_server().await;
    let body = json!({ "text": "The tide was turning at last.", "seed": 100 });
    let (_, generation) = generate(&server, body).await;
    let check = &generation["verification"];
    assert_eq!(check["status"], "passed", "{check}");
    assert_eq!(check["takes"].as_array().unwrap().len(), 1);
    assert_eq!(audio_files(&server).len(), 1);
    server.app.shutdown().await;
}

#[tokio::test]
async fn a_repeated_sentence_is_regenerated_with_a_new_seed() {
    let server = checking_server().await;
    let body = json!({ "text": "Please stutter once on this line.", "seed": 100 });
    let (_, generation) = generate(&server, body).await;
    let check = &generation["verification"];
    assert_eq!(check["status"], "passed", "{check}");
    assert_eq!(check["kept"], 1);
    assert_eq!(check["takes"][0]["comparison"]["passed"], false);
    // The stored request reproduces the take that was kept, and only that take remains.
    assert_eq!(generation["request"]["seed"], 101);
    assert_eq!(audio_files(&server).len(), 1);
    server.app.shutdown().await;
}

#[tokio::test]
async fn retakes_are_bounded_and_then_flagged_for_review() {
    let server = checking_server().await;
    let body = json!({ "text": "Please stutter always on this line.", "seed": 100 });
    let (job, generation) = generate(&server, body).await;
    let check = &generation["verification"];
    assert_eq!(check["status"], "needs_review", "{check}");
    // One take plus the default two retakes, inside a single job attempt.
    assert_eq!(check["takes"].as_array().unwrap().len(), 3);
    assert_eq!(job["attempts"], 1);
    assert_eq!(audio_files(&server).len(), 1);
    server.app.shutdown().await;
}

#[tokio::test]
async fn unchecked_audio_says_why() {
    let server = server(None, true).await;
    let (_, generation) = generate(&server, json!({ "text": "No transcriber here." })).await;
    assert_eq!(generation["verification"]["status"], "not_checked");
    let reason = generation["verification"]["reason"].as_str().unwrap();
    assert!(reason.contains("not installed"), "{reason}");
    // Asking for the check explicitly refuses rather than skipping it.
    let reply = post(
        &server,
        "/api/speech",
        json!({ "text": "x", "verify": true }),
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    server.app.shutdown().await;
}

#[tokio::test]
async fn a_failing_transcriber_keeps_the_audio_unchecked() {
    let server = checking_server().await;
    let body = json!({ "text": "A deaf transcriber hears nothing." });
    let (_, generation) = generate(&server, body).await;
    assert_eq!(generation["verification"]["status"], "not_checked");
    let reason = generation["verification"]["reason"].as_str().unwrap();
    assert!(reason.contains("transcription failed"), "{reason}");
    assert_eq!(
        audio_files(&server)
            .iter()
            .filter(|f| f.ends_with(".wav"))
            .count(),
        1
    );
    server.app.shutdown().await;
}

#[tokio::test]
async fn synthesis_produces_a_stored_playable_generation() {
    let server = server(None, true).await;
    let id = submit(&server, "A short line.").await;
    let job = wait_for(&server, &id, "succeeded").await;
    assert_eq!(job["result"]["sample_rate"], 48_000);

    let generations = get(&server, "/api/generations").await.json();
    let generation = &generations["generations"][0];
    assert_eq!(generation["job_id"], json!(id));
    assert_eq!(generation["model_revision"], "rev1");
    assert_eq!(generation["metrics"]["cold_start"], true);
    assert!((generation["duration_secs"].as_f64().unwrap() - 0.1).abs() < 1e-9);
    assert!(
        generation.get("audio_path").is_none(),
        "server paths are not exposed"
    );

    let audio_url = format!(
        "/api/generations/{}/audio",
        generation["id"].as_str().unwrap()
    );
    let ranged = request("GET", &audio_url)
        .header(header::RANGE, "bytes=0-3")
        .body(Body::empty())
        .unwrap();
    let reply = send(&server, ranged).await;
    assert_eq!(reply.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(reply.body, b"RIFF");

    // The second request reuses the loaded worker.
    let second = submit(&server, "Another line.").await;
    let job = wait_for(&server, &second, "succeeded").await;
    assert_eq!(job["result"]["metrics"]["cold_start"], false);
    server.app.shutdown().await;
}

#[tokio::test]
async fn worker_failures_retry_once_and_cancel_works() {
    let server = server(None, true).await;
    let failing = submit(&server, "please fail").await;
    let job = wait_for(&server, &failing, "failed").await;
    assert_eq!(job["attempts"], 2);
    assert!(job["error"].as_str().unwrap().contains("out of memory"));

    let hanging = submit(&server, "please hang").await;
    wait_for(&server, &hanging, "running").await;
    let reply = post(&server, &format!("/api/jobs/{hanging}/cancel"), json!({})).await;
    assert_eq!(reply.status, StatusCode::OK);
    wait_for(&server, &hanging, "cancelled").await;
    // No partial files are left behind.
    let leftovers = std::fs::read_dir(server.dir.path().join("artifacts/audio"))
        .unwrap()
        .count();
    assert_eq!(leftovers, 0);
    server.app.shutdown().await;
}

#[tokio::test]
async fn missing_model_fails_with_guidance() {
    let server = server(None, false).await;
    let id = submit(&server, "Hello").await;
    let job = wait_for(&server, &id, "failed").await;
    assert!(
        job["error"].as_str().unwrap().contains("download it first"),
        "{job}"
    );
    server.app.shutdown().await;
}

#[tokio::test]
async fn rejects_invalid_input_with_a_consistent_error_shape() {
    let server = server(None, true).await;
    for body in [
        json!({ "text": "" }),
        json!({ "text": "x", "cfg_value": 99 }),
        // Reference audio paths must never be accepted over HTTP.
        json!({ "text": "x", "reference": { "path": "C:/secret.wav" } }),
    ] {
        let reply = post(&server, "/api/speech", body.clone()).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(reply.json()["error"]["code"], "invalid_request");
    }
    assert_eq!(
        post(&server, "/api/models/other/download", json!({}))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&server, "/api/nope").await.json()["error"]["code"],
        "not_found"
    );
    let huge = post(
        &server,
        "/api/speech",
        json!({ "text": "a".repeat(100_000) }),
    )
    .await;
    assert_eq!(huge.status, StatusCode::PAYLOAD_TOO_LARGE);
    server.app.shutdown().await;
}

#[tokio::test]
async fn settings_persist_and_are_validated() {
    let server = server(None, true).await;
    let mut settings = get(&server, "/api/settings").await.json();
    settings["idle_unload_seconds"] = json!(60);
    let put = |body: &Value| {
        request("PUT", "/api/settings")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    assert_eq!(send(&server, put(&settings)).await.status, StatusCode::OK);
    assert_eq!(
        get(&server, "/api/settings").await.json()["idle_unload_seconds"],
        60
    );
    settings["default_cfg_value"] = json!(0);
    assert_eq!(
        send(&server, put(&settings)).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    server.app.shutdown().await;
}

#[tokio::test]
async fn blocks_dns_rebinding_and_cross_site_requests() {
    let server = server(None, true).await;
    let rebound = Request::builder()
        .uri("/api/health")
        .header(header::HOST, "attacker.example")
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&server, rebound).await.status, StatusCode::FORBIDDEN);

    let cross = request("POST", "/api/providers/unload")
        .header(header::ORIGIN, "https://attacker.example")
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&server, cross).await.status, StatusCode::FORBIDDEN);

    let same = request("POST", "/api/providers/unload")
        .header(header::ORIGIN, "http://127.0.0.1:7878")
        .body(Body::empty())
        .unwrap();
    let reply = send(&server, same).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.headers["x-frame-options"], "DENY");
    server.app.shutdown().await;
}

#[tokio::test]
async fn token_protects_the_api() {
    let token = "t".repeat(32);
    let server = server(Some(&token), true).await;
    assert_eq!(get(&server, "/api/health").await.status, StatusCode::OK);
    assert_eq!(
        get(&server, "/api/jobs").await.status,
        StatusCode::UNAUTHORIZED
    );

    let bearer = request("GET", "/api/jobs")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&server, bearer).await.status, StatusCode::OK);

    let wrong = post(&server, "/api/session", json!({ "token": "no" })).await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    let login = post(&server, "/api/session", json!({ "token": token })).await;
    let cookie = login.headers[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .to_string();
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));
    assert!(!cookie.contains(&token));
    let with_cookie = request("GET", "/api/jobs")
        .header(header::COOKIE, cookie.split(';').next().unwrap())
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&server, with_cookie).await.status, StatusCode::OK);
    server.app.shutdown().await;
}

#[tokio::test]
async fn a_chosen_provider_is_used_and_unknown_ones_are_rejected() {
    let server = server(None, true).await;
    let unknown = post(
        &server,
        "/api/speech",
        json!({ "text": "x", "provider": "nope" }),
    )
    .await;
    assert_eq!(unknown.status, StatusCode::UNPROCESSABLE_ENTITY);

    for provider in ["voxcpm2-native", "voxcpm2-nanovllm", "voxcpm2-native"] {
        let body = json!({ "text": "A line.", "provider": provider });
        let reply = post(&server, "/api/speech", body).await;
        let id = reply.json()["id"].as_str().unwrap().to_string();
        let job = wait_for(&server, &id, "succeeded").await;
        // Switching engines unloads the other one, so each of these is a cold start.
        assert_eq!(job["result"]["metrics"]["cold_start"], true, "{provider}");
        let loaded: Vec<_> = get(&server, "/api/providers").await.json()["providers"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["loaded"] == true)
            .map(|p| p["id"].clone())
            .collect();
        assert_eq!(loaded, [json!(provider)]);
    }
    server.app.shutdown().await;
}

#[tokio::test]
async fn leftover_partial_audio_is_removed_at_startup() {
    let dir = tempfile::tempdir().unwrap();
    let audio = dir.path().join("artifacts/audio");
    std::fs::create_dir_all(&audio).unwrap();
    std::fs::write(audio.join("a.wav.partial"), "x").unwrap();
    std::fs::write(audio.join("b.wav"), "x").unwrap();
    let app = App::start_with(config(dir.path(), None), options())
        .await
        .unwrap();
    assert!(!audio.join("a.wav.partial").exists());
    assert!(audio.join("b.wav").exists());
    app.shutdown().await;
}

#[tokio::test]
async fn one_process_per_data_directory() {
    let server = server(None, true).await;
    let second = App::start_with(config(server.dir.path(), None), options()).await;
    assert!(matches!(second, Err(AppError::AlreadyRunning(_))));
    server.app.shutdown().await;
}
