//! A GPU node: lends this computer's GPU to a NarratorForge server elsewhere. The node dials
//! the server, so it works from behind a home router, and runs the workers the server asks
//! for. It opens only paths it made itself: file parameters are rewritten by role
//! (`nf_workers::roles`), inputs are fetched by content hash and outputs uploaded back.
//! See `contracts/worker-protocol.md`, "GPU nodes".

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use anyhow::{Context, bail};
use futures_util::{SinkExt, StreamExt};
use nf_models::ModelStore;
use nf_workers::link::{
    self, CONNECT_PATH, GpuState, HubMessage, InputFile, LINK_VERSION, NodeMessage, Readiness,
    RemoteError,
};
use nf_workers::roles::{self, Role};
use nf_workers::{Update, WorkerError, WorkerProcess};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::{HeaderValue, StatusCode, header};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const STATUS_EVERY: Duration = Duration::from_secs(5);
/// Training checkpoints go back to the server this often while training runs.
const SYNC_EVERY: Duration = Duration::from_secs(60);
/// A file changed more recently than this may still be being written.
const SETTLED: Duration = Duration::from_secs(10);
/// Cached input files unused for this long are removed when the node starts.
const CACHE_DAYS: u64 = 14;

pub struct NodeOptions {
    /// The server's address, such as `http://tower.local:7878`.
    pub hub: String,
    pub token: String,
    /// How this computer introduces itself; the server shows its own name for the node.
    pub name: String,
    pub workers_dir: PathBuf,
    pub models_dir: PathBuf,
    pub hf_hub_dir: Option<PathBuf>,
    /// Cached inputs and per-session folders.
    pub work_dir: PathBuf,
    /// A protocol-compatible double for every worker kind, for tests.
    pub command: Option<(PathBuf, Vec<OsString>)>,
    /// Resolve every model to this folder, for tests.
    pub model_dir: Option<PathBuf>,
    pub ignore_gpu: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum NodeStatus {
    Connecting,
    /// `name` is what the server calls this computer.
    Connected {
        name: String,
    },
    /// Waiting before trying again.
    Retrying {
        error: String,
    },
    /// The server refused the token; trying again will not help.
    Refused {
        error: String,
    },
    Stopped,
}

struct Node {
    options: NodeOptions,
    http: reqwest::Client,
    models: ModelStore,
    gpu: nf_hardware::GpuMonitor,
}

/// Keeps a link to the server open, reconnecting after failures, until `stop`. Returns an
/// error only when the server refuses the token.
pub async fn run(
    options: NodeOptions,
    stop: CancellationToken,
    status: watch::Sender<NodeStatus>,
) -> anyhow::Result<()> {
    let hub = options.hub.trim_end_matches('/').to_string();
    if !(hub.starts_with("http://") || hub.starts_with("https://")) {
        bail!("the server address must start with http:// or https://");
    }
    let options = NodeOptions { hub, ..options };
    tokio::fs::create_dir_all(options.work_dir.join("files")).await?;
    let _ = tokio::fs::remove_dir_all(options.work_dir.join("sessions")).await;
    prune_cache(&options.work_dir.join("files"));
    let node = Arc::new(Node {
        models: ModelStore::new(options.models_dir.clone(), options.hf_hub_dir.clone()),
        http: reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .build()?,
        gpu: nf_hardware::GpuMonitor::new(),
        options,
    });

    let mut wait = Duration::from_secs(2);
    while !stop.is_cancelled() {
        let _ = status.send(NodeStatus::Connecting);
        match node.clone().connect(&stop, &status).await {
            Ok(()) => wait = Duration::from_secs(2),
            Err(Failure::Refused(error)) => {
                let _ = status.send(NodeStatus::Refused {
                    error: error.clone(),
                });
                bail!(error);
            }
            Err(Failure::Other(error)) => {
                tracing::warn!(%error, "GPU node link failed");
                let _ = status.send(NodeStatus::Retrying {
                    error: error.to_string(),
                });
            }
        }
        tokio::select! {
            () = stop.cancelled() => {}
            () = tokio::time::sleep(wait) => {}
        }
        wait = (wait * 2).min(Duration::from_secs(60));
    }
    let _ = status.send(NodeStatus::Stopped);
    Ok(())
}

enum Failure {
    Refused(String),
    Other(anyhow::Error),
}

impl<E: Into<anyhow::Error>> From<E> for Failure {
    fn from(error: E) -> Self {
        Self::Other(error.into())
    }
}

/// Removes cached inputs nobody used recently. Best effort.
fn prune_cache(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let limit = Duration::from_secs(CACHE_DAYS * 86_400);
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > limit);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// What a session's request loop and the link share.
struct SessionHandle {
    requests: mpsc::UnboundedSender<HubMessage>,
    /// Cancels the request in progress.
    current: Arc<Mutex<Option<CancellationToken>>>,
    stop: CancellationToken,
}

impl Node {
    fn gpu_state(&self) -> Option<GpuState> {
        if self.options.ignore_gpu {
            return None;
        }
        self.gpu.primary().map(|g| GpuState {
            name: g.name,
            total_mib: g.memory_total_mib,
            free_mib: g.memory_free_mib,
        })
    }

    fn readiness(&self) -> Vec<Readiness> {
        nf_providers::local::KINDS
            .iter()
            .map(|kind| {
                let worker = nf_providers::local::local_worker(
                    kind,
                    &self.options.workers_dir,
                    self.options.command.clone(),
                );
                let problem = worker.err().or_else(|| self.model_problem(kind));
                Readiness {
                    kind: kind.to_string(),
                    problem,
                }
            })
            .collect()
    }

    fn model_problem(&self, kind: &str) -> Option<String> {
        if self.options.model_dir.is_some() {
            return None;
        }
        let spec = nf_providers::local::model_for(kind).and_then(nf_models::find)?;
        self.models.locate(spec).is_none().then(|| {
            format!(
                "{} is not downloaded on this computer; run `narratorforge models download {}` there",
                spec.display_name, spec.id
            )
        })
    }

    async fn connect(
        self: Arc<Self>,
        stop: &CancellationToken,
        status: &watch::Sender<NodeStatus>,
    ) -> Result<(), Failure> {
        let address = format!(
            "{}{CONNECT_PATH}",
            self.options.hub.replacen("http", "ws", 1)
        );
        let mut request = address.into_client_request()?;
        request.headers_mut().insert(
            header::AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {}", self.options.token))?,
        );
        let socket = match tokio_tungstenite::connect_async(request).await {
            Ok((socket, _)) => socket,
            Err(tokio_tungstenite::tungstenite::Error::Http(response))
                if response.status() == StatusCode::UNAUTHORIZED =>
            {
                return Err(Failure::Refused(
                    "the server does not accept this GPU node token; it may have been removed"
                        .into(),
                ));
            }
            Err(error) => return Err(error.into()),
        };
        let (mut sink, mut stream) = socket.split();
        let hello = NodeMessage::Hello {
            name: self.options.name.clone(),
            version: env!("CARGO_PKG_VERSION").into(),
            link_version: LINK_VERSION,
            gpu: self.gpu_state(),
            workers: self.readiness(),
        };
        sink.send(Message::Text(serde_json::to_string(&hello)?.into()))
            .await?;
        let welcome = tokio::time::timeout(Duration::from_secs(15), stream.next()).await;
        let name = match welcome {
            Ok(Some(Ok(Message::Text(text)))) => match serde_json::from_str(&text)? {
                HubMessage::Welcome { name, .. } => name,
                _ => return Err(anyhow::anyhow!("the server did not welcome this node").into()),
            },
            _ => {
                return Err(anyhow::anyhow!(
                    "the server closed the link; is it the same NarratorForge version?"
                )
                .into());
            }
        };
        tracing::info!(%name, hub = %self.options.hub, "lending this GPU");
        let _ = status.send(NodeStatus::Connected { name });

        let (outbox, mut outgoing) = mpsc::unbounded_channel::<NodeMessage>();
        let mut sessions: HashMap<Uuid, SessionHandle> = HashMap::new();
        let mut ticker = tokio::time::interval(STATUS_EVERY);
        let link_stop = stop.child_token();
        let outcome = loop {
            tokio::select! {
                () = link_stop.cancelled() => break Ok(()),
                message = outgoing.recv() => {
                    let Some(message) = message else { break Ok(()) };
                    if let Err(error) = sink.send(Message::Text(serde_json::to_string(&message)?.into())).await {
                        break Err(error.into());
                    }
                }
                _ = ticker.tick() => {
                    sessions.retain(|_, s| !s.requests.is_closed());
                    let status = NodeMessage::Status { gpu: self.gpu_state() };
                    if let Err(error) = sink.send(Message::Text(serde_json::to_string(&status)?.into())).await {
                        break Err(error.into());
                    }
                }
                frame = stream.next() => match frame {
                    Some(Ok(Message::Text(text))) => match serde_json::from_str::<HubMessage>(&text) {
                        Ok(message) => self.clone().handle(message, &mut sessions, &outbox, &link_stop),
                        Err(error) => tracing::warn!(%error, "unreadable message from the server"),
                    },
                    Some(Ok(Message::Close(_))) | None => break Ok(()),
                    Some(Ok(_)) => {}
                    Some(Err(error)) => break Err(error.into()),
                },
            }
        };
        link_stop.cancel();
        let _ = sink.send(Message::Close(None)).await;
        outcome
    }

    fn handle(
        self: Arc<Self>,
        message: HubMessage,
        sessions: &mut HashMap<Uuid, SessionHandle>,
        outbox: &mpsc::UnboundedSender<NodeMessage>,
        link_stop: &CancellationToken,
    ) {
        match message {
            HubMessage::Open {
                session,
                kind,
                request_timeout_secs,
                heartbeat_timeout_secs,
            } => {
                let (requests, inbox) = mpsc::unbounded_channel();
                let current = Arc::new(Mutex::new(None));
                let stop = link_stop.child_token();
                sessions.insert(
                    session,
                    SessionHandle {
                        requests,
                        current: current.clone(),
                        stop: stop.clone(),
                    },
                );
                let timeouts = (
                    Duration::from_secs(request_timeout_secs),
                    Duration::from_secs(heartbeat_timeout_secs),
                );
                tokio::spawn(self.session(
                    session,
                    kind,
                    timeouts,
                    inbox,
                    current,
                    stop,
                    outbox.clone(),
                ));
            }
            HubMessage::Request { session, .. } => match sessions.get(&session) {
                Some(handle) => {
                    let _ = handle.requests.send(message);
                }
                None => {
                    let _ = outbox.send(NodeMessage::Closed {
                        session,
                        reason: "no such session".into(),
                    });
                }
            },
            HubMessage::Cancel { session } => {
                if let Some(handle) = sessions.get(&session) {
                    let current = handle.current.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(cancel) = current.as_ref() {
                        cancel.cancel();
                    }
                }
            }
            HubMessage::Close { session } => {
                if let Some(handle) = sessions.remove(&session) {
                    handle.stop.cancel();
                }
            }
            HubMessage::Welcome { .. } => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn session(
        self: Arc<Self>,
        session: Uuid,
        kind: String,
        (request_timeout, heartbeat_timeout): (Duration, Duration),
        mut inbox: mpsc::UnboundedReceiver<HubMessage>,
        current: Arc<Mutex<Option<CancellationToken>>>,
        stop: CancellationToken,
        outbox: mpsc::UnboundedSender<NodeMessage>,
    ) {
        let closed = |reason: String| {
            let _ = outbox.send(NodeMessage::Closed { session, reason });
        };
        let mut spec = match nf_providers::local::local_worker(
            &kind,
            &self.options.workers_dir,
            self.options.command.clone(),
        ) {
            Ok(spec) => spec,
            Err(reason) => return closed(reason),
        };
        spec.request_timeout = request_timeout;
        spec.heartbeat_timeout = heartbeat_timeout;
        let mut worker = tokio::select! {
            () = stop.cancelled() => return,
            started = WorkerProcess::spawn(&spec) => match started {
                Ok(worker) => worker,
                Err(error) => return closed(error.to_string()),
            },
        };
        let _ = outbox.send(NodeMessage::Opened { session });
        let dir = self
            .options
            .work_dir
            .join("sessions")
            .join(session.to_string());
        let mut number = 0u32;
        loop {
            let message = tokio::select! {
                () = stop.cancelled() => break,
                message = inbox.recv() => match message {
                    Some(message) => message,
                    None => break,
                },
            };
            let HubMessage::Request {
                method,
                params,
                job_id,
                inputs,
                ..
            } = message
            else {
                continue;
            };
            number += 1;
            let cancel = stop.child_token();
            *current.lock().unwrap_or_else(|e| e.into_inner()) = Some(cancel.clone());
            let call = Call {
                session,
                kind: &kind,
                method: &method,
                params,
                job_id,
                inputs,
                dir: &dir,
                request_dir: dir.join(format!("request-{number}")),
                cancel: &cancel,
                outbox: &outbox,
            };
            let outcome = self.call(&mut worker, call).await;
            *current.lock().unwrap_or_else(|e| e.into_inner()) = None;
            let _ = outbox.send(match outcome {
                Ok(data) => NodeMessage::Result { session, data },
                Err(error) => NodeMessage::Error {
                    session,
                    error: RemoteError::from(&error),
                },
            });
            if !worker.is_alive() {
                closed("the worker exited".into());
                break;
            }
        }
        worker.shutdown().await;
        let _ = tokio::fs::remove_dir_all(&dir).await;
    }

    /// One request: fetch inputs, rewrite paths, run, send results back.
    async fn call(&self, worker: &mut WorkerProcess, call: Call<'_>) -> Result<Value, WorkerError> {
        let Call {
            session,
            kind,
            method,
            mut params,
            job_id,
            inputs,
            dir,
            request_dir,
            cancel,
            outbox,
        } = call;
        let Some(roles) = roles::roles(kind, method) else {
            return Err(refused(format!("{method} may not run on a GPU node")));
        };
        let send_update = |update: Update| {
            let _ = outbox.send(NodeMessage::Update { session, update });
        };

        // Where each file parameter lives here, and what the server called it.
        let mut placed: HashMap<&str, PathBuf> = HashMap::new();
        let mut originals: Vec<(String, String)> = Vec::new();
        let mut uploads: Vec<(&str, PathBuf)> = Vec::new();
        let mut work_dirs: Vec<(&str, PathBuf)> = Vec::new();
        for (param, role) in roles {
            let value = params
                .get(*param)
                .and_then(Value::as_str)
                .map(str::to_string);
            let local = match (role, &value) {
                (Role::Scratch, _) => self.options.work_dir.join("scratch").join(kind),
                (Role::Trainer, _) => {
                    nf_providers::local::trainer_script(&self.options.workers_dir)
                }
                (_, None) => continue,
                (Role::Model, Some(value)) => {
                    let id = roles::model_ref(value)
                        .ok_or_else(|| refused(format!("{param} must name a model")))?;
                    self.model(id, cancel, &send_update).await?
                }
                (Role::InputFile, Some(value)) => request_dir.join(param).join(plain_name(value)?),
                (Role::InputDir, Some(value)) => request_dir.join(param).join(plain_name(value)?),
                (Role::OutputFile, Some(value)) => {
                    let path = request_dir.join("out").join(param).join(plain_name(value)?);
                    uploads.push((param, path.clone()));
                    path
                }
                (Role::WorkDir, Some(value)) => {
                    let path = dir.join("work").join(param).join(plain_name(value)?);
                    work_dirs.push((param, path.clone()));
                    path
                }
            };
            if matches!(role, Role::InputDir | Role::WorkDir | Role::Scratch) {
                tokio::fs::create_dir_all(&local).await.map_err(io_failed)?;
            } else if let Some(parent) = local.parent()
                && *role != Role::Model
                && *role != Role::Trainer
            {
                tokio::fs::create_dir_all(parent).await.map_err(io_failed)?;
            }
            if value.is_some() && !matches!(role, Role::Model) {
                originals.push((local.to_string_lossy().into_owned(), link::path_ref(param)));
            }
            params[*param] = json!(local);
            placed.insert(param, local);
        }

        // Inputs: from the cache when possible, otherwise from the server.
        let mut synced: HashMap<&str, Synced> = HashMap::new();
        for input in &inputs {
            let Some((param, role)) = roles.iter().find(|(p, _)| *p == input.param) else {
                return Err(refused(format!("{} is not an input", input.param)));
            };
            let base = &placed
                .get(param)
                .ok_or_else(|| refused(format!("{param} has no value")))?;
            let (target, copy) = match (role, input.relative.as_deref()) {
                (Role::InputFile, None) => ((*base).clone(), false),
                (Role::InputDir, Some(relative)) => (base.join(safe(relative)?), false),
                (Role::WorkDir, Some(relative)) => (base.join(safe(relative)?), true),
                _ => return Err(refused(format!("unexpected file for {param}"))),
            };
            let cached = self.fetch(input, cancel).await?;
            place(&cached, &target, copy).await.map_err(io_failed)?;
            if copy {
                synced
                    .entry(*param)
                    .or_default()
                    .note(input.relative.clone().unwrap_or_default(), &target);
            }
        }

        // Training writes checkpoints as it goes; they go back while it runs.
        let state: Vec<(&str, PathBuf, Arc<Mutex<Synced>>)> = work_dirs
            .iter()
            .map(|(param, path)| {
                let state = synced.remove(param).unwrap_or_default();
                (*param, path.clone(), Arc::new(Mutex::new(state)))
            })
            .collect();
        let syncing = CancellationToken::new();
        let mut background = Vec::new();
        for (param, path, state) in &state {
            let (http, url, token) = self.upload_target(session, param);
            let (path, state, stop) = (path.clone(), state.clone(), syncing.clone());
            background.push(tokio::spawn(async move {
                loop {
                    tokio::select! {
                        () = stop.cancelled() => break,
                        () = tokio::time::sleep(SYNC_EVERY) => {}
                    }
                    if let Err(error) = sync_dir(&http, &url, &token, &path, &state, true).await {
                        tracing::warn!(%error, "could not send checkpoints to the server");
                    }
                }
            }));
        }

        let mut on_update = |update: Update| send_update(update);
        let outcome = worker
            .request(method, params, job_id, cancel, &mut on_update)
            .await;
        syncing.cancel();
        for task in background {
            let _ = task.await;
        }
        // Checkpoints are kept even when the run stops early.
        for (param, path, state) in &state {
            let (http, url, token) = self.upload_target(session, param);
            sync_dir(&http, &url, &token, path, state, false)
                .await
                .map_err(upload_failed)?;
        }
        let mut data = outcome?;
        for (param, path) in uploads {
            if tokio::fs::try_exists(&path).await.unwrap_or(false) {
                let (http, url, token) = self.upload_target(session, param);
                upload(&http, &url, &token, &path)
                    .await
                    .map_err(upload_failed)?;
            }
        }
        let _ = tokio::fs::remove_dir_all(&request_dir).await;
        // Paths in the result are named by parameter; the server knows its own folders.
        link::replace_path_prefixes(&mut data, &originals);
        Ok(data)
    }

    fn upload_target(&self, session: Uuid, param: &str) -> (reqwest::Client, String, String) {
        (
            self.http.clone(),
            format!(
                "{}{}",
                self.options.hub,
                link::output_path(session, param, None)
            ),
            self.options.token.clone(),
        )
    }

    async fn model(
        &self,
        id: &str,
        cancel: &CancellationToken,
        send_update: &(dyn Fn(Update) + Sync),
    ) -> Result<PathBuf, WorkerError> {
        if let Some(dir) = &self.options.model_dir {
            return Ok(dir.clone());
        }
        let spec = nf_models::find(id).ok_or_else(|| refused(format!("unknown model {id}")))?;
        self.models
            .ensure_verified(spec, cancel, |fraction, message| {
                send_update(Update::Progress {
                    fraction,
                    message: format!("checking {message} on the GPU node"),
                });
            })
            .await
            .map_err(|error| WorkerError::Remote {
                code: "model_unavailable".into(),
                message: format!("on this GPU node: {error}"),
                retryable: false,
            })
    }

    /// A verified copy of one input in the content-addressed cache.
    async fn fetch(
        &self,
        input: &InputFile,
        cancel: &CancellationToken,
    ) -> Result<PathBuf, WorkerError> {
        if !link::is_sha256(&input.sha256) {
            return Err(refused("a malformed file hash".into()));
        }
        let cached = self.options.work_dir.join("files").join(&input.sha256);
        if let Ok(meta) = tokio::fs::metadata(&cached).await
            && meta.len() == input.size
        {
            return Ok(cached);
        }
        let partial = cached.with_extension(format!("{}.part", Uuid::now_v7().simple()));
        let fetched = async {
            let url = format!("{}{}", self.options.hub, link::input_path(&input.sha256));
            let mut response = self
                .http
                .get(url)
                .bearer_auth(&self.options.token)
                .send()
                .await?
                .error_for_status()?;
            let mut file = tokio::fs::File::create(&partial).await?;
            let mut hasher = Sha256::new();
            let mut size = 0u64;
            while let Some(chunk) = response.chunk().await? {
                if cancel.is_cancelled() {
                    bail!("cancelled");
                }
                hasher.update(&chunk);
                size += chunk.len() as u64;
                file.write_all(&chunk).await?;
            }
            file.flush().await?;
            drop(file);
            let sha: String = hasher
                .finalize()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            if sha != input.sha256 || size != input.size {
                bail!("the file changed on the server while it was being sent");
            }
            tokio::fs::rename(&partial, &cached).await?;
            Ok(())
        }
        .await;
        if let Err(error) = fetched {
            let _ = tokio::fs::remove_file(&partial).await;
            if cancel.is_cancelled() {
                return Err(WorkerError::Cancelled);
            }
            return Err(WorkerError::Remote {
                code: "input_unavailable".into(),
                message: format!("could not fetch an input from the server: {error:#}"),
                retryable: true,
            });
        }
        Ok(cached)
    }
}

struct Call<'a> {
    session: Uuid,
    kind: &'a str,
    method: &'a str,
    params: Value,
    job_id: Option<Uuid>,
    inputs: Vec<InputFile>,
    dir: &'a Path,
    request_dir: PathBuf,
    cancel: &'a CancellationToken,
    outbox: &'a mpsc::UnboundedSender<NodeMessage>,
}

fn refused(message: String) -> WorkerError {
    WorkerError::Remote {
        code: "invalid_request".into(),
        message,
        retryable: false,
    }
}

fn io_failed(error: std::io::Error) -> WorkerError {
    WorkerError::Remote {
        code: "node_storage".into(),
        message: format!("on the GPU node: {error}"),
        retryable: false,
    }
}

fn upload_failed(error: anyhow::Error) -> WorkerError {
    WorkerError::Remote {
        code: "upload_failed".into(),
        message: format!("could not send a result back to the server: {error:#}"),
        retryable: true,
    }
}

/// A file or folder name from the server, as one plain path component.
fn plain_name(value: &str) -> Result<String, WorkerError> {
    let name = value.rsplit(['/', '\\']).next().unwrap_or_default();
    match link::safe_relative(name) {
        Some(_) => Ok(name.to_string()),
        None => Err(refused(format!("unusable file name {value}"))),
    }
}

fn safe(relative: &str) -> Result<PathBuf, WorkerError> {
    link::safe_relative(relative).ok_or_else(|| refused(format!("unusable path {relative}")))
}

/// Puts a cached file where the worker expects it. Inputs are linked, so they cost no space;
/// folders the worker writes into get copies, so the cache is never changed.
async fn place(cached: &Path, target: &Path, copy: bool) -> std::io::Result<()> {
    if let Some(parent) = target.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let _ = tokio::fs::remove_file(target).await;
    if copy || tokio::fs::hard_link(cached, target).await.is_err() {
        tokio::fs::copy(cached, target).await?;
    }
    Ok(())
}

/// Files of a work folder as last sent, by place inside it.
#[derive(Default)]
struct Synced(HashMap<String, (u64, Option<SystemTime>)>);

impl Synced {
    fn note(&mut self, relative: String, path: &Path) {
        if let Ok(meta) = std::fs::metadata(path) {
            self.0.insert(relative, (meta.len(), meta.modified().ok()));
        }
    }
}

/// Sends the files of `dir` that changed since the last time. `settled_only` skips files
/// written in the last few seconds, which may be incomplete.
async fn sync_dir(
    http: &reqwest::Client,
    base: &str,
    token: &str,
    dir: &Path,
    state: &Mutex<Synced>,
    settled_only: bool,
) -> anyhow::Result<()> {
    let listed = dir.to_path_buf();
    let files = tokio::task::spawn_blocking(move || link::files_under(&listed)).await??;
    for (path, relative) in files {
        let meta = tokio::fs::metadata(&path).await?;
        let stamp = (meta.len(), meta.modified().ok());
        let fresh = meta
            .modified()
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_none_or(|age| age < SETTLED);
        let unchanged = state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .0
            .get(&relative)
            == Some(&stamp);
        if unchanged || (settled_only && fresh) {
            continue;
        }
        let url = format!("{base}/{}", encode_path(&relative));
        upload(http, &url, token, &path).await?;
        state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .0
            .insert(relative, stamp);
    }
    Ok(())
}

async fn upload(http: &reqwest::Client, url: &str, token: &str, path: &Path) -> anyhow::Result<()> {
    let file = tokio::fs::File::open(path)
        .await
        .with_context(|| path.display().to_string())?;
    let size = file.metadata().await?.len();
    let body =
        reqwest::Body::wrap_stream(tokio_util::io::ReaderStream::with_capacity(file, 1 << 20));
    http.put(url)
        .bearer_auth(token)
        .header(header::CONTENT_LENGTH, size)
        .body(body)
        .send()
        .await?
        .error_for_status()?;
    Ok(())
}

/// Percent-encodes each segment of a `/`-separated path.
fn encode_path(relative: &str) -> String {
    relative
        .split('/')
        .map(|segment| {
            segment
                .bytes()
                .map(|b| match b {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                        (b as char).to_string()
                    }
                    other => format!("%{other:02X}"),
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_the_server_stay_plain() {
        assert_eq!(
            plain_name("C:\\audio\\take 1.wav").ok().as_deref(),
            Some("take 1.wav")
        );
        assert_eq!(
            plain_name("/srv/voices/step_100").ok().as_deref(),
            Some("step_100")
        );
        assert!(plain_name("..").is_err());
        assert!(plain_name("").is_err());
    }

    #[test]
    fn segments_are_encoded() {
        assert_eq!(encode_path("step 1/a#b.pt"), "step%201/a%23b.pt");
    }
}
