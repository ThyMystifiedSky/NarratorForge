//! A server and a GPU node on one computer, linked over TCP as they would be across a network.
//! Workers are the protocol-compatible double from the server's tests, and the server has no
//! model of its own: everything runs on the node. Needs `python` on PATH (or
//! `NF_TEST_PYTHON`); no GPU.
#![allow(clippy::unwrap_used)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use nf_core::training::TrainingConfig;
use nf_core::{AppConfig, ConfigOverrides};
use nf_models::{ModelFile, ModelSpec};
use nf_node::{NodeOptions, NodeStatus};
use nf_providers::{LoraTrainer, TrainingPaths, TranscribeOptions};
use nf_server::{App, AppOptions};
use nf_workers::Update;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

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

fn fake_worker() -> (PathBuf, Vec<OsString>) {
    let python = std::env::var_os("NF_TEST_PYTHON")
        .unwrap_or_else(|| if cfg!(windows) { "python" } else { "python3" }.into());
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../server/tests/fake_voxcpm.py");
    (PathBuf::from(python), vec!["-u".into(), script.into()])
}

struct Hub {
    dir: tempfile::TempDir,
    app: Arc<App>,
    url: String,
    http: reqwest::Client,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
}

impl Hub {
    async fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config = AppConfig::load(ConfigOverrides {
            data_dir: Some(dir.path().into()),
            workers_dir: Some(dir.path().join("no-workers")),
            web_dir: Some(dir.path().join("no-web")),
            ..Default::default()
        })
        .unwrap();
        // Stand-ins that would fail if the server ran them: the node must run everything.
        let missing = (PathBuf::from("no-such-program"), Vec::new());
        let options = AppOptions {
            hf_hub_dir: Some(None),
            speech_model: Some(&TINY),
            speech_command: Some(missing.clone()),
            transcription_model: Some(&TINY_ASR),
            transcription_command: Some(missing.clone()),
            training_command: Some(missing),
            ignore_gpu: true,
        };
        let app = App::start_with(config, options).await.unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(nf_server::serve(app.clone(), listener, async move {
            let _ = stopped.await;
        }));
        Self {
            dir,
            app,
            url,
            http: reqwest::Client::new(),
            stop: Some(stop),
        }
    }

    async fn call(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> (u16, Value) {
        let mut request = self.http.request(method, format!("{}{path}", self.url));
        if let Some(body) = body {
            request = request.json(&body);
        }
        let reply = request.send().await.unwrap();
        let status = reply.status().as_u16();
        (status, reply.json().await.unwrap_or(Value::Null))
    }

    async fn get(&self, path: &str) -> Value {
        self.call(reqwest::Method::GET, path, None).await.1
    }
}

struct Lender {
    task: tokio::task::JoinHandle<anyhow::Result<()>>,
    status: tokio::sync::watch::Receiver<NodeStatus>,
    stop: CancellationToken,
    _dir: tempfile::TempDir,
}

fn lend(hub: &Hub, token: &str) -> Lender {
    let dir = tempfile::tempdir().unwrap();
    let models = dir.path().join("model");
    std::fs::create_dir_all(&models).unwrap();
    std::fs::write(models.join("w.bin"), "hello").unwrap();
    let options = NodeOptions {
        hub: hub.url.clone(),
        token: token.to_string(),
        name: "test rig".into(),
        workers_dir: dir.path().join("workers"),
        models_dir: dir.path().join("models"),
        hf_hub_dir: None,
        work_dir: dir.path().join("node"),
        command: Some(fake_worker()),
        model_dir: Some(models),
        ignore_gpu: true,
    };
    let (sender, status) = tokio::sync::watch::channel(NodeStatus::Connecting);
    let stop = CancellationToken::new();
    let task = tokio::spawn(nf_node::run(options, stop.clone(), sender));
    Lender {
        task,
        status,
        stop,
        _dir: dir,
    }
}

async fn eventually(what: &str, mut check: impl AsyncFnMut() -> bool) {
    for _ in 0..500 {
        if check().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("timed out waiting for {what}");
}

/// A mono 16-bit WAV of silence.
fn write_wav(path: &Path, seconds: u32) {
    let rate = 16_000u32;
    let samples = rate * seconds;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + samples * 2).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&(samples * 2).to_le_bytes());
    bytes.resize(bytes.len() + samples as usize * 2, 0);
    std::fs::write(path, bytes).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_gpu_node_does_the_servers_gpu_work() {
    let mut hub = Hub::start().await;

    // Nothing can run before a node connects: the server has no worker of its own.
    let (status, created) = hub
        .call(
            reqwest::Method::POST,
            "/api/nodes",
            Some(json!({ "name": "Gaming PC" })),
        )
        .await;
    assert_eq!(status, 201, "{created}");
    let token = created["token"].as_str().unwrap().to_string();
    let node_id = created["node"]["id"].as_str().unwrap().to_string();
    let (status, _) = hub
        .call(
            reqwest::Method::POST,
            "/api/nodes",
            Some(json!({ "name": "gaming pc" })),
        )
        .await;
    assert_eq!(status, 422, "names are unique, ignoring case");

    // A wrong token is refused outright.
    let mut stranger = lend(&hub, "nfn_wrong");
    let outcome = tokio::time::timeout(Duration::from_secs(10), &mut stranger.task)
        .await
        .unwrap()
        .unwrap();
    assert!(outcome.is_err());
    assert!(matches!(
        *stranger.status.borrow(),
        NodeStatus::Refused { .. }
    ));

    let mut lender = lend(&hub, &token);
    eventually("the node to connect", async || {
        hub.get("/api/nodes").await["nodes"][0]["connected"] == true
    })
    .await;
    let nodes = hub.get("/api/nodes").await;
    assert_eq!(nodes["using"], "Gaming PC");
    assert!(
        matches!(&*lender.status.borrow(), NodeStatus::Connected { name } if name == "Gaming PC")
    );
    let providers = hub.get("/api/providers").await;
    assert_eq!(providers["providers"][0]["available"], true, "{providers}");

    // Speech: the model is referenced, the audio comes back to the server's own folder.
    let (status, job) = hub
        .call(
            reqwest::Method::POST,
            "/api/speech",
            Some(json!({ "text": "The lighthouse keeper counted the boats.", "verify": false })),
        )
        .await;
    assert_eq!(status, 202, "{job}");
    let id = job["id"].as_str().unwrap().to_string();
    let mut done = Value::Null;
    eventually("speech to finish", async || {
        done = hub.get(&format!("/api/jobs/{id}")).await["job"].clone();
        done["status"] == "succeeded" || done["status"] == "failed"
    })
    .await;
    assert_eq!(done["status"], "succeeded", "{done}");
    let wavs: Vec<_> = std::fs::read_dir(hub.dir.path().join("artifacts/audio"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "wav"))
        .collect();
    assert_eq!(wavs.len(), 1);
    assert!(std::fs::metadata(wavs[0].path()).unwrap().len() > 9_000);

    // Transcription: the recording is fetched by its hash.
    let audio = hub.dir.path().join("clip.wav");
    write_wav(&audio, 2);
    let mut ignore = |_: Update| {};
    let heard = hub
        .app
        .transcriber
        .transcribe(
            &audio,
            Path::new("nf-model:whisper-large-v3"),
            TranscribeOptions::default(),
            uuid::Uuid::now_v7(),
            &CancellationToken::new(),
            &mut ignore,
        )
        .await
        .unwrap();
    assert!(
        heard.text.starts_with("By noon the fog had lifted"),
        "{}",
        heard.text
    );

    // Training: checkpoints come back while it runs and when it stops, and go out again on
    // resume.
    let dataset = hub.dir.path().join("dataset");
    std::fs::create_dir_all(dataset.join("audio")).unwrap();
    std::fs::write(
        dataset.join("train.jsonl"),
        "{\"audio\": \"audio/a.flac\"}\n",
    )
    .unwrap();
    std::fs::write(dataset.join("audio/a.flac"), "not really audio").unwrap();
    let output = hub.dir.path().join("voices").join("run one");
    let cache = hub.dir.path().join("cache");
    let (program, args) = fake_worker();
    let trainer = LoraTrainer::new(&hub.dir.path().join("no-workers"))
        .with_command(program, args)
        .with_launcher(hub.app.gpu_launcher());
    let config = TrainingConfig {
        steps: 999,
        ..TrainingConfig::default()
    };
    let paths = || TrainingPaths {
        model_dir: Path::new("nf-model:voxcpm2"),
        dataset_dir: &dataset,
        output_dir: &output,
        cache_dir: &cache,
    };
    let cancel = CancellationToken::new();
    let started = cancel.clone();
    let mut on_update = move |update: Update| {
        if let Update::Progress { .. } = update {
            // The fake hangs after its first checkpoint until cancelled.
            started.cancel();
        }
    };
    let stopped = trainer
        .train(
            paths(),
            config,
            uuid::Uuid::now_v7(),
            &cancel,
            &mut on_update,
        )
        .await;
    assert!(stopped.is_err_and(|e| e.is_cancelled()));
    let first = output.join("checkpoints/step_0000000/lora_weights.safetensors");
    assert_eq!(std::fs::read(&first).unwrap(), b"weights");

    let mut quiet = |_: Update| {};
    let report = trainer
        .train(
            paths(),
            config,
            uuid::Uuid::now_v7(),
            &CancellationToken::new(),
            &mut quiet,
        )
        .await
        .unwrap();
    assert_eq!(report.steps_done, 999);
    assert!(
        output
            .join("checkpoints/step_0000999/lora_weights.safetensors")
            .is_file()
    );
    let expected = output.to_string_lossy().into_owned();
    assert!(
        report.checkpoint.starts_with(&expected),
        "{} names the server's folder",
        report.checkpoint
    );

    // Removing the node ends its link, and its token stops working.
    let (status, _) = hub
        .call(
            reqwest::Method::DELETE,
            &format!("/api/nodes/{node_id}"),
            None,
        )
        .await;
    assert_eq!(status, 200);
    let outcome = tokio::time::timeout(Duration::from_secs(20), &mut lender.task)
        .await
        .unwrap()
        .unwrap();
    assert!(outcome.is_err());
    lender.stop.cancel();
    assert_eq!(hub.get("/api/nodes").await["using"], Value::Null);

    let _ = hub.stop.take().map(|s| s.send(()));
}
