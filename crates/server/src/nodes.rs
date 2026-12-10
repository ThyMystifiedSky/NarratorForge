//! GPU nodes: other computers that run this server's model workers on their own GPU. A node
//! dials in over a WebSocket (`/api/node/connect`) with a token made here, and the workers it
//! starts speak the usual worker protocol through that link. Files never travel as paths:
//! inputs are offered by content hash and fetched over HTTP, outputs are uploaded back.
//! See `contracts/worker-protocol.md`, "GPU nodes", and ADR 0008.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use async_trait::async_trait;
use axum::Json;
use axum::body::Body;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use futures_util::{SinkExt, StreamExt};
use nf_core::{GPU_AUTO, GPU_LOCAL, now_ms};
use nf_database::{Db, GpuNode};
use nf_models::ModelStore;
use nf_workers::link::{
    self, GpuState, HubMessage, InputFile, LINK_VERSION, NodeMessage, Readiness,
};
use nf_workers::roles::{self, MODEL_REF_PREFIX, Role};
use nf_workers::{Launcher, Placement, Update, Worker, WorkerError, WorkerProcess, WorkerSpec};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;
use tokio_util::io::ReaderStream;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::app::{App, AppError, clean_name};
use crate::error::ApiError;

/// A node that has said nothing for this long is treated as gone.
const SILENCE_LIMIT: Duration = Duration::from_secs(60);
const PING_EVERY: Duration = Duration::from_secs(15);
const HELLO_WITHIN: Duration = Duration::from_secs(15);
/// After a cancel, how long the node gets to report back before the session is abandoned.
const CANCEL_WAIT: Duration = Duration::from_secs(60);
const TOKEN_PREFIX: &str = "nfn_";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn token_hash(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn new_token() -> String {
    format!(
        "{TOKEN_PREFIX}{}{}",
        Uuid::new_v4().simple(),
        Uuid::new_v4().simple()
    )
}

/// One open link to a node.
struct Connection {
    link: Uuid,
    name: String,
    version: String,
    gpu: Option<GpuState>,
    workers: Vec<Readiness>,
    outbox: mpsc::UnboundedSender<HubMessage>,
    stop: CancellationToken,
    connected_at: i64,
}

enum Output {
    File(PathBuf),
    Dir(PathBuf),
}

/// A worker session: where its messages go and where its uploads may land.
struct Route {
    node: Uuid,
    link: Uuid,
    inbox: mpsc::UnboundedSender<NodeMessage>,
    outputs: HashMap<String, Output>,
}

struct Offer {
    path: PathBuf,
    sessions: HashSet<Uuid>,
}

#[derive(Default)]
struct Registry {
    target: String,
    connected: HashMap<Uuid, Connection>,
    sessions: HashMap<Uuid, Route>,
    offers: HashMap<String, Offer>,
}

/// Where GPU work goes, as the setting resolves right now.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    Here,
    Node(Uuid),
    /// The setting names a node that is not connected.
    Missing(String),
}

#[derive(Debug, Clone, Serialize)]
pub struct NodeView {
    #[serde(flatten)]
    pub node: GpuNode,
    pub connected: bool,
    pub version: Option<String>,
    pub gpu: Option<GpuState>,
    pub workers: Vec<Readiness>,
    pub connected_at: Option<i64>,
    pub sessions: usize,
}

/// A file's content hash, valid while its size and modification time stay the same.
type Hashed = (u64, Option<SystemTime>, String);

pub struct Nodes {
    db: Db,
    version: &'static str,
    state: Mutex<Registry>,
    hashes: Mutex<HashMap<PathBuf, Hashed>>,
    stop: CancellationToken,
}

impl Nodes {
    pub fn new(db: Db, target: &str, stop: CancellationToken) -> Arc<Self> {
        Arc::new(Self {
            db,
            version: env!("CARGO_PKG_VERSION"),
            state: Mutex::new(Registry {
                target: target.to_string(),
                ..Default::default()
            }),
            hashes: Mutex::default(),
            stop,
        })
    }

    pub fn set_target(&self, target: &str) {
        lock(&self.state).target = target.trim().to_string();
    }

    fn resolve(state: &Registry) -> Target {
        let target = state.target.as_str();
        if target.eq_ignore_ascii_case(GPU_LOCAL) {
            return Target::Here;
        }
        if target.eq_ignore_ascii_case(GPU_AUTO) || target.is_empty() {
            // The connected node with the most free memory; the oldest link breaks ties.
            return state
                .connected
                .iter()
                .max_by_key(|(_, c)| {
                    (
                        c.gpu.as_ref().map_or(0, |g| g.free_mib),
                        std::cmp::Reverse(c.connected_at),
                    )
                })
                .map_or(Target::Here, |(id, _)| Target::Node(*id));
        }
        state
            .connected
            .iter()
            .find(|(_, c)| c.name.eq_ignore_ascii_case(target))
            .map_or_else(
                || Target::Missing(target.to_string()),
                |(id, _)| Target::Node(*id),
            )
    }

    /// Whether model workers would start on a node, which then uses its own model copies.
    pub fn runs_elsewhere(&self) -> bool {
        Self::resolve(&lock(&self.state)) != Target::Here
    }

    /// `None` when GPU work runs here; otherwise the chosen node's free memory, if known.
    pub fn node_free_vram_mib(&self) -> Option<Option<u64>> {
        let state = lock(&self.state);
        match Self::resolve(&state) {
            Target::Here => None,
            Target::Node(id) => Some(
                state
                    .connected
                    .get(&id)
                    .and_then(|c| c.gpu.as_ref())
                    .map(|g| g.free_mib),
            ),
            Target::Missing(_) => Some(None),
        }
    }

    fn readiness(&self, connection: &Connection, kind: &str) -> Result<(), String> {
        if connection.version != self.version {
            return Err(format!(
                "it runs NarratorForge {}, and this server runs {}; update both to the same version",
                connection.version, self.version
            ));
        }
        match connection.workers.iter().find(|w| w.kind == kind) {
            Some(Readiness { problem: None, .. }) => Ok(()),
            Some(Readiness {
                problem: Some(problem),
                ..
            }) => Err(problem.clone()),
            None => Err(format!("it does not offer {kind}")),
        }
    }

    pub fn placement(&self, kind: &str) -> Placement {
        let state = lock(&self.state);
        match Self::resolve(&state) {
            Target::Here => Placement::Here,
            Target::Node(id) => {
                let connection = &state.connected[&id];
                Placement::Node {
                    name: connection.name.clone(),
                    ready: self.readiness(connection, kind),
                }
            }
            Target::Missing(name) => Placement::Node {
                name,
                ready: Err("that GPU node is not connected".into()),
            },
        }
    }

    /// The name of the node GPU work goes to, if any.
    pub fn using(&self) -> Option<String> {
        let state = lock(&self.state);
        match Self::resolve(&state) {
            Target::Here => None,
            Target::Node(id) => Some(state.connected[&id].name.clone()),
            Target::Missing(name) => Some(name),
        }
    }

    pub async fn views(&self) -> Result<Vec<NodeView>, AppError> {
        let nodes = self.db.gpu_nodes().await?;
        let state = lock(&self.state);
        Ok(nodes
            .into_iter()
            .map(|node| {
                let connection = state.connected.get(&node.id);
                let sessions = state
                    .sessions
                    .values()
                    .filter(|r| r.node == node.id)
                    .count();
                NodeView {
                    connected: connection.is_some(),
                    version: connection.map(|c| c.version.clone()),
                    gpu: connection.and_then(|c| c.gpu.clone()),
                    workers: connection.map(|c| c.workers.clone()).unwrap_or_default(),
                    connected_at: connection.map(|c| c.connected_at),
                    sessions,
                    node,
                }
            })
            .collect())
    }

    /// Adds a node; the token is returned once and only its hash is kept.
    pub async fn create(&self, name: &str) -> Result<(GpuNode, String), AppError> {
        let name = clean_name(name);
        if name.is_empty() || name.chars().count() > 60 {
            return Err(AppError::Invalid(
                "give the computer a name of at most 60 characters".into(),
            ));
        }
        if name.eq_ignore_ascii_case(GPU_AUTO) || name.eq_ignore_ascii_case(GPU_LOCAL) {
            return Err(AppError::Invalid(format!(
                "{name} is reserved; choose another name"
            )));
        }
        let token = new_token();
        let node = self
            .db
            .create_gpu_node(&name, &token_hash(&token))
            .await?
            .ok_or_else(|| AppError::Invalid(format!("a GPU node named {name} exists already")))?;
        Ok((node, token))
    }

    /// Forgets a node and closes its link; its token stops working at once.
    pub async fn delete(&self, id: Uuid) -> Result<bool, AppError> {
        let deleted = self.db.delete_gpu_node(id).await?;
        if let Some(connection) = lock(&self.state).connected.get(&id) {
            connection.stop.cancel();
        }
        Ok(deleted)
    }

    async fn authenticate(&self, headers: &HeaderMap) -> Result<GpuNode, ApiError> {
        let token = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .filter(|t| t.starts_with(TOKEN_PREFIX));
        let node = match token {
            Some(token) => self.db.gpu_node_with_token(&token_hash(token)).await?,
            None => None,
        };
        match node {
            Some(node) => Ok(node),
            None => {
                tokio::time::sleep(Duration::from_millis(500)).await;
                Err(ApiError::new(
                    StatusCode::UNAUTHORIZED,
                    "unauthorized",
                    "a valid GPU node token is required",
                ))
            }
        }
    }

    /// Runs one node link until either side ends it.
    async fn serve_link(self: Arc<Self>, node: GpuNode, socket: WebSocket) {
        let (mut sink, mut stream) = socket.split();
        let hello = tokio::time::timeout(HELLO_WITHIN, stream.next()).await;
        let Ok(Some(Ok(Message::Text(text)))) = hello else {
            return;
        };
        let Ok(NodeMessage::Hello {
            version,
            link_version,
            gpu,
            workers,
            ..
        }) = serde_json::from_str::<NodeMessage>(&text)
        else {
            return;
        };
        if link_version != LINK_VERSION {
            tracing::warn!(node = %node.name, link_version, "GPU node speaks another link version");
            let _ = sink.send(Message::Close(None)).await;
            return;
        }

        let link = Uuid::now_v7();
        let (outbox, mut outgoing) = mpsc::unbounded_channel();
        let stop = self.stop.child_token();
        {
            let mut state = lock(&self.state);
            let replaced = state.connected.insert(
                node.id,
                Connection {
                    link,
                    name: node.name.clone(),
                    version,
                    gpu,
                    workers,
                    outbox,
                    stop: stop.clone(),
                    connected_at: now_ms(),
                },
            );
            if let Some(old) = replaced {
                old.stop.cancel();
            }
        }
        tracing::info!(node = %node.name, "GPU node connected");
        let _ = self.db.gpu_node_seen(node.id).await;

        let welcome = HubMessage::Welcome {
            node_id: node.id,
            name: node.name.clone(),
        };
        let mut open = send(&mut sink, &welcome).await;
        let mut ping = tokio::time::interval(PING_EVERY);
        let mut heard = Instant::now();
        let mut seen_logged = Instant::now();
        while open {
            tokio::select! {
                () = stop.cancelled() => break,
                message = outgoing.recv() => match message {
                    Some(message) => open = send(&mut sink, &message).await,
                    None => break,
                },
                frame = stream.next() => match frame {
                    Some(Ok(Message::Text(text))) => {
                        heard = Instant::now();
                        self.receive(node.id, link, &text);
                    }
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                    Some(Ok(_)) => heard = Instant::now(),
                },
                _ = ping.tick() => {
                    if heard.elapsed() > SILENCE_LIMIT {
                        tracing::warn!(node = %node.name, "GPU node went silent");
                        break;
                    }
                    open = sink.send(Message::Ping(Default::default())).await.is_ok();
                    if seen_logged.elapsed() > Duration::from_secs(60) {
                        seen_logged = Instant::now();
                        let _ = self.db.gpu_node_seen(node.id).await;
                    }
                }
            }
        }
        let _ = sink.send(Message::Close(None)).await;
        self.drop_link(node.id, link);
        let _ = self.db.gpu_node_seen(node.id).await;
        tracing::info!(node = %node.name, "GPU node disconnected");
    }

    fn receive(&self, node: Uuid, link: Uuid, text: &str) {
        let message = match serde_json::from_str::<NodeMessage>(text) {
            Ok(message) => message,
            Err(error) => {
                tracing::warn!(%error, "unreadable message from a GPU node");
                return;
            }
        };
        let mut state = lock(&self.state);
        let session = match &message {
            NodeMessage::Status { gpu } => {
                if let Some(c) = state.connected.get_mut(&node).filter(|c| c.link == link) {
                    c.gpu = gpu.clone();
                }
                return;
            }
            NodeMessage::Hello { .. } => return,
            NodeMessage::Opened { session }
            | NodeMessage::Update { session, .. }
            | NodeMessage::Result { session, .. }
            | NodeMessage::Error { session, .. }
            | NodeMessage::Closed { session, .. } => *session,
        };
        let closed = matches!(message, NodeMessage::Closed { .. });
        if let Some(route) = state
            .sessions
            .get(&session)
            .filter(|r| r.node == node && r.link == link)
        {
            let _ = route.inbox.send(message);
        }
        if closed {
            Self::forget(&mut state, session);
        }
    }

    fn forget(state: &mut Registry, session: Uuid) {
        state.sessions.remove(&session);
        state.offers.retain(|_, offer| {
            offer.sessions.remove(&session);
            !offer.sessions.is_empty()
        });
    }

    fn drop_link(&self, node: Uuid, link: Uuid) {
        let mut state = lock(&self.state);
        if state.connected.get(&node).is_some_and(|c| c.link == link) {
            state.connected.remove(&node);
        }
        let gone: Vec<Uuid> = state
            .sessions
            .iter()
            .filter(|(_, r)| r.link == link)
            .map(|(id, _)| *id)
            .collect();
        for session in gone {
            Self::forget(&mut state, session);
        }
    }

    async fn hash(&self, path: &Path) -> std::io::Result<(String, u64)> {
        let meta = tokio::fs::metadata(path).await?;
        let modified = meta.modified().ok();
        if let Some((size, when, sha)) = lock(&self.hashes).get(path)
            && *size == meta.len()
            && *when == modified
        {
            return Ok((sha.clone(), *size));
        }
        let sha = link::sha256_file(path).await?;
        let mut hashes = lock(&self.hashes);
        if hashes.len() > 50_000 {
            hashes.clear();
        }
        hashes.insert(path.to_path_buf(), (meta.len(), modified, sha.clone()));
        Ok((sha, meta.len()))
    }

    /// Starts a worker session on a node and waits until its worker is ready.
    async fn open(
        self: &Arc<Self>,
        node: Uuid,
        spec: &WorkerSpec,
    ) -> Result<RemoteWorker, WorkerError> {
        let session = Uuid::now_v7();
        let (inbox, mut messages) = mpsc::unbounded_channel();
        let (outbox, name) = {
            let mut state = lock(&self.state);
            let Some(connection) = state.connected.get(&node) else {
                return Err(unavailable("the GPU node disconnected"));
            };
            self.readiness(connection, &spec.name)
                .map_err(|why| unavailable(&format!("{}: {why}", connection.name)))?;
            let (outbox, name, link) = (
                connection.outbox.clone(),
                connection.name.clone(),
                connection.link,
            );
            state.sessions.insert(
                session,
                Route {
                    node,
                    link,
                    inbox,
                    outputs: HashMap::new(),
                },
            );
            (outbox, name)
        };
        let mut worker = RemoteWorker {
            nodes: self.clone(),
            session,
            kind: spec.name.clone(),
            node: name.clone(),
            outbox,
            inbox: None,
            alive: true,
        };
        let sent = worker.outbox.send(HubMessage::Open {
            session,
            kind: spec.name.clone(),
            request_timeout_secs: spec.request_timeout.as_secs(),
            heartbeat_timeout_secs: spec.heartbeat_timeout.as_secs(),
        });
        if sent.is_err() {
            return Err(lost(&name));
        }
        let wait = spec.startup_timeout + Duration::from_secs(30);
        match tokio::time::timeout(wait, messages.recv()).await {
            Ok(Some(NodeMessage::Opened { .. })) => {
                worker.inbox = Some(messages);
                Ok(worker)
            }
            Ok(Some(NodeMessage::Closed { reason, .. })) => Err(WorkerError::Remote {
                code: "worker_failed".into(),
                message: format!("{name} could not start {}: {reason}", spec.name),
                retryable: false,
            }),
            Ok(Some(NodeMessage::Error { error, .. })) => Err(error.into()),
            Ok(_) => Err(lost(&name)),
            Err(_) => Err(WorkerError::StartupTimeout(wait)),
        }
    }
}

fn unavailable(message: &str) -> WorkerError {
    WorkerError::Remote {
        code: "node_unavailable".into(),
        message: message.to_string(),
        retryable: false,
    }
}

fn lost(node: &str) -> WorkerError {
    WorkerError::Remote {
        code: "node_disconnected".into(),
        message: format!("the connection to GPU node {node} was lost"),
        retryable: true,
    }
}

async fn send(
    sink: &mut futures_util::stream::SplitSink<WebSocket, Message>,
    message: &HubMessage,
) -> bool {
    match serde_json::to_string(message) {
        Ok(text) => sink.send(Message::Text(text.into())).await.is_ok(),
        Err(_) => true,
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .filter(|n| link::safe_relative(n).is_some())
        .unwrap_or("file")
        .to_string()
}

struct Prepared {
    params: Value,
    inputs: Vec<InputFile>,
    offered: Vec<PathBuf>,
    outputs: HashMap<String, Output>,
    /// What the node calls each path in results, and the path here.
    paths: Vec<(String, String)>,
}

/// A worker running on a node, reached through its link.
struct RemoteWorker {
    nodes: Arc<Nodes>,
    session: Uuid,
    kind: String,
    node: String,
    outbox: mpsc::UnboundedSender<HubMessage>,
    inbox: Option<mpsc::UnboundedReceiver<NodeMessage>>,
    alive: bool,
}

impl RemoteWorker {
    /// Rewrites file parameters for the node, offering inputs and noting where outputs go.
    async fn prepare(&self, method: &str, mut params: Value) -> Result<Prepared, WorkerError> {
        let Some(roles) = roles::roles(&self.kind, method) else {
            return Err(WorkerError::Remote {
                code: "unsupported".into(),
                message: format!("{method} cannot run on a GPU node"),
                retryable: false,
            });
        };
        let unreadable = |path: &Path, error: std::io::Error| WorkerError::Remote {
            code: "input_unavailable".into(),
            message: format!("{}: {error}", crate::library::display_path(path)),
            retryable: false,
        };
        let mut inputs = Vec::new();
        let mut offered = Vec::new();
        let mut outputs = HashMap::new();
        let mut paths = Vec::new();
        for (param, role) in roles {
            let Some(value) = params
                .get(*param)
                .and_then(Value::as_str)
                .map(str::to_string)
            else {
                continue;
            };
            let path = PathBuf::from(&value);
            if !matches!(role, Role::Model) {
                paths.push((link::path_ref(param), value.clone()));
            }
            let replacement = match role {
                Role::Model => {
                    let id = roles::model_ref(&value)
                        .map(str::to_string)
                        .or_else(|| nf_providers::local::model_for(&self.kind).map(String::from))
                        .unwrap_or_default();
                    json!(format!("{MODEL_REF_PREFIX}{id}"))
                }
                Role::InputFile => {
                    let (sha256, size) = self
                        .nodes
                        .hash(&path)
                        .await
                        .map_err(|e| unreadable(&path, e))?;
                    inputs.push(InputFile {
                        param: param.to_string(),
                        relative: None,
                        sha256,
                        size,
                    });
                    offered.push(path.clone());
                    json!(file_name(&path))
                }
                Role::InputDir | Role::WorkDir => {
                    if *role == Role::WorkDir {
                        tokio::fs::create_dir_all(&path)
                            .await
                            .map_err(|e| unreadable(&path, e))?;
                        outputs.insert(param.to_string(), Output::Dir(path.clone()));
                    }
                    let listed = path.clone();
                    let files = tokio::task::spawn_blocking(move || link::files_under(&listed))
                        .await
                        .map_err(|e| unreadable(&path, std::io::Error::other(e)))?
                        .map_err(|e| unreadable(&path, e))?;
                    for (file, relative) in files {
                        let (sha256, size) = self
                            .nodes
                            .hash(&file)
                            .await
                            .map_err(|e| unreadable(&file, e))?;
                        inputs.push(InputFile {
                            param: param.to_string(),
                            relative: Some(relative),
                            sha256,
                            size,
                        });
                        offered.push(file);
                    }
                    json!(file_name(&path))
                }
                Role::OutputFile => {
                    outputs.insert(param.to_string(), Output::File(path.clone()));
                    json!(file_name(&path))
                }
                Role::Scratch | Role::Trainer => Value::Null,
            };
            params[*param] = replacement;
        }
        Ok(Prepared {
            params,
            inputs,
            offered,
            outputs,
            paths,
        })
    }

    fn release(&self) {
        let mut state = lock(&self.nodes.state);
        if let Some(route) = state.sessions.get_mut(&self.session) {
            route.outputs.clear();
        }
        let session = self.session;
        state.offers.retain(|_, offer| {
            offer.sessions.remove(&session);
            !offer.sessions.is_empty()
        });
    }
}

#[async_trait]
impl Worker for RemoteWorker {
    async fn request(
        &mut self,
        method: &str,
        params: Value,
        job_id: Option<Uuid>,
        cancel: &CancellationToken,
        on_update: &mut (dyn FnMut(Update) + Send),
    ) -> Result<Value, WorkerError> {
        if !self.is_alive() {
            return Err(lost(&self.node));
        }
        let Prepared {
            params,
            inputs,
            offered,
            outputs,
            paths,
        } = self.prepare(method, params).await?;
        {
            let mut state = lock(&self.nodes.state);
            let Some(route) = state.sessions.get_mut(&self.session) else {
                return Err(lost(&self.node));
            };
            route.outputs = outputs;
            for (path, input) in offered.into_iter().zip(&inputs) {
                state
                    .offers
                    .entry(input.sha256.clone())
                    .or_insert_with(|| Offer {
                        path,
                        sessions: HashSet::new(),
                    })
                    .sessions
                    .insert(self.session);
            }
        }
        let sent = self.outbox.send(HubMessage::Request {
            session: self.session,
            method: method.to_string(),
            params,
            job_id,
            inputs,
        });
        if sent.is_err() {
            self.alive = false;
            self.release();
            return Err(lost(&self.node));
        }

        let Some(inbox) = self.inbox.as_mut() else {
            return Err(lost(&self.node));
        };
        let mut deadline: Option<tokio::time::Instant> = None;
        let outcome = loop {
            let give_up = async {
                match deadline {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                message = inbox.recv() => match message {
                    Some(NodeMessage::Update { update, .. }) => on_update(update),
                    Some(NodeMessage::Result { data, .. }) => break Ok(data),
                    Some(NodeMessage::Error { error, .. }) => break Err(error.into()),
                    Some(NodeMessage::Closed { reason, .. }) => {
                        self.alive = false;
                        break Err(WorkerError::Exited { status: format!("on {}: {reason}", self.node), stderr_tail: String::new() });
                    }
                    Some(_) => {}
                    None => {
                        self.alive = false;
                        break Err(lost(&self.node));
                    }
                },
                () = cancel.cancelled(), if deadline.is_none() => {
                    let _ = self.outbox.send(HubMessage::Cancel { session: self.session });
                    deadline = Some(tokio::time::Instant::now() + CANCEL_WAIT);
                }
                () = give_up => {
                    self.alive = false;
                    break Err(WorkerError::Cancelled);
                }
            }
        };
        self.release();
        let mut data = outcome?;
        link::replace_path_prefixes(&mut data, &paths);
        Ok(data)
    }

    fn is_alive(&mut self) -> bool {
        self.alive && self.inbox.as_ref().is_some_and(|i| !i.is_closed())
    }

    async fn shutdown(self: Box<Self>) {
        // Dropping closes the session.
    }
}

impl Drop for RemoteWorker {
    fn drop(&mut self) {
        let _ = self.outbox.send(HubMessage::Close {
            session: self.session,
        });
        Nodes::forget(&mut lock(&self.nodes.state), self.session);
    }
}

/// A local worker that can be handed model references: if a GPU node went away between
/// choosing the model and starting the worker, the reference resolves to this computer's copy.
struct LocalWorker {
    inner: WorkerProcess,
    models: ModelStore,
}

impl LocalWorker {
    fn resolve(&self, mut params: Value) -> Result<Value, WorkerError> {
        if let Some(object) = params.as_object_mut() {
            for value in object.values_mut() {
                let Some(id) = value.as_str().and_then(roles::model_ref) else {
                    continue;
                };
                let dir = nf_models::find(id)
                    .and_then(|spec| {
                        let (dir, _) = self.models.locate(spec)?;
                        self.models.is_verified(spec, &dir).then_some(dir)
                    })
                    .ok_or_else(|| WorkerError::Remote {
                        code: "model_missing".into(),
                        message: format!(
                            "{id} is not verified on this computer, and no GPU node is connected"
                        ),
                        retryable: false,
                    })?;
                *value = json!(dir);
            }
        }
        Ok(params)
    }
}

#[async_trait]
impl Worker for LocalWorker {
    async fn request(
        &mut self,
        method: &str,
        params: Value,
        job_id: Option<Uuid>,
        cancel: &CancellationToken,
        on_update: &mut (dyn FnMut(Update) + Send),
    ) -> Result<Value, WorkerError> {
        let params = self.resolve(params)?;
        Worker::request(&mut self.inner, method, params, job_id, cancel, on_update).await
    }

    fn is_alive(&mut self) -> bool {
        self.inner.is_alive()
    }

    async fn shutdown(self: Box<Self>) {
        self.inner.shutdown().await;
    }
}

/// Starts workers where the `gpu_target` setting says.
pub struct NodeLauncher {
    pub nodes: Arc<Nodes>,
    pub models: ModelStore,
}

#[async_trait]
impl Launcher for NodeLauncher {
    fn placement(&self, kind: &str) -> Placement {
        self.nodes.placement(kind)
    }

    async fn launch(&self, spec: &WorkerSpec) -> Result<Box<dyn Worker>, WorkerError> {
        let target = Nodes::resolve(&lock(&self.nodes.state));
        match target {
            Target::Here => Ok(Box::new(LocalWorker {
                inner: WorkerProcess::spawn(spec).await?,
                models: self.models.clone(),
            })),
            Target::Missing(name) => Err(unavailable(&format!(
                "GPU node {name} is not connected; GPU work is set to run there"
            ))),
            Target::Node(id) => Ok(Box::new(self.nodes.open(id, spec).await?)),
        }
    }
}

// HTTP

type Shared = State<Arc<App>>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NewNode {
    name: String,
}

pub(crate) async fn list(State(app): Shared) -> Result<Json<Value>, ApiError> {
    Ok(Json(json!({
        "nodes": app.nodes.views().await?,
        "using": app.nodes.using(),
        "version": env!("CARGO_PKG_VERSION"),
    })))
}

pub(crate) async fn create(
    State(app): Shared,
    crate::api::Body(request): crate::api::Body<NewNode>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let (node, token) = app.nodes.create(&request.name).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "node": node, "token": token })),
    ))
}

pub(crate) async fn delete(
    State(app): Shared,
    UrlPath(id): UrlPath<Uuid>,
) -> Result<Json<Value>, ApiError> {
    if !app.nodes.delete(id).await? {
        return Err(ApiError::not_found());
    }
    Ok(Json(json!({ "ok": true })))
}

pub(crate) async fn connect(
    State(app): Shared,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let node = app.nodes.authenticate(&headers).await?;
    let nodes = app.nodes.clone();
    Ok(upgrade
        .max_message_size(64 << 20)
        .on_upgrade(move |socket| nodes.serve_link(node, socket)))
}

pub(crate) async fn fetch_file(
    State(app): Shared,
    headers: HeaderMap,
    UrlPath(sha256): UrlPath<String>,
) -> Result<Response, ApiError> {
    let node = app.nodes.authenticate(&headers).await?;
    let path = {
        let state = lock(&app.nodes.state);
        state
            .offers
            .get(&sha256)
            .filter(|offer| {
                offer
                    .sessions
                    .iter()
                    .any(|s| state.sessions.get(s).is_some_and(|r| r.node == node.id))
            })
            .map(|offer| offer.path.clone())
    };
    let path = path.ok_or_else(ApiError::not_found)?;
    let file = tokio::fs::File::open(&path)
        .await
        .map_err(|_| ApiError::not_found())?;
    let size = file.metadata().await.map(|m| m.len()).unwrap_or_default();
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_string()),
            (header::CONTENT_LENGTH, size.to_string()),
        ],
        Body::from_stream(ReaderStream::with_capacity(file, 1 << 20)),
    )
        .into_response())
}

pub(crate) async fn upload_output(
    State(app): Shared,
    headers: HeaderMap,
    UrlPath((session, param)): UrlPath<(Uuid, String)>,
    body: Body,
) -> Result<StatusCode, ApiError> {
    receive_output(&app, &headers, session, &param, None, body).await
}

pub(crate) async fn upload_output_in(
    State(app): Shared,
    headers: HeaderMap,
    UrlPath((session, param, relative)): UrlPath<(Uuid, String, String)>,
    body: Body,
) -> Result<StatusCode, ApiError> {
    receive_output(&app, &headers, session, &param, Some(&relative), body).await
}

async fn receive_output(
    app: &App,
    headers: &HeaderMap,
    session: Uuid,
    param: &str,
    relative: Option<&str>,
    body: Body,
) -> Result<StatusCode, ApiError> {
    let node = app.nodes.authenticate(headers).await?;
    let refused = || {
        ApiError::new(
            StatusCode::FORBIDDEN,
            "forbidden",
            "this session expects no such file",
        )
    };
    let target = {
        let state = lock(&app.nodes.state);
        let route = state
            .sessions
            .get(&session)
            .filter(|r| r.node == node.id)
            .ok_or_else(ApiError::not_found)?;
        match (route.outputs.get(param), relative) {
            (Some(Output::File(path)), None) => path.clone(),
            (Some(Output::Dir(dir)), Some(relative)) => {
                dir.join(link::safe_relative(relative).ok_or_else(refused)?)
            }
            _ => return Err(refused()),
        }
    };
    if let Some(parent) = target.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(ApiError::internal)?;
    }
    let mut partial = target.clone().into_os_string();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    let written = async {
        let mut file = tokio::fs::File::create(&partial).await?;
        let mut stream = body.into_data_stream();
        while let Some(chunk) = stream.next().await {
            file.write_all(&chunk.map_err(std::io::Error::other)?)
                .await?;
        }
        file.flush().await?;
        file.sync_all().await?;
        drop(file);
        tokio::fs::rename(&partial, &target).await
    }
    .await;
    if let Err(error) = written {
        let _ = tokio::fs::remove_file(&partial).await;
        return Err(ApiError::internal(error));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_long_and_hashed() {
        let token = new_token();
        assert!(token.starts_with(TOKEN_PREFIX));
        assert_eq!(token.len(), TOKEN_PREFIX.len() + 64);
        assert_ne!(new_token(), token);
        assert_eq!(token_hash(&token).len(), 64);
    }
}
