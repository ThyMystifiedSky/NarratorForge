use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use process_wrap::tokio::{ChildWrapper, CommandWrap, KillOnDrop};
use serde_json::Value;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::ChildStdin;
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep_until, timeout};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::protocol::{HostMessage, PROTOCOL_VERSION, WorkerMessage};

const MAX_LINE_BYTES: usize = 1 << 20;
const STDERR_TAIL_LINES: usize = 60;

#[derive(Debug, Clone)]
pub struct WorkerSpec {
    pub name: String,
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub env: Vec<(String, OsString)>,
    pub env_remove: Vec<String>,
    pub startup_timeout: Duration,
    /// Silence longer than this means the worker is hung.
    pub heartbeat_timeout: Duration,
    /// Longest any single request may run, even while heartbeats keep arriving.
    pub request_timeout: Duration,
    /// Time a cancelled request gets to stop before the process tree is killed.
    pub cancel_grace: Duration,
}

impl WorkerSpec {
    pub fn new(name: impl Into<String>, program: impl Into<PathBuf>) -> Self {
        Self {
            name: name.into(),
            program: program.into(),
            args: Vec::new(),
            env: Vec::new(),
            env_remove: Vec::new(),
            startup_timeout: Duration::from_secs(60),
            heartbeat_timeout: Duration::from_secs(120),
            request_timeout: Duration::from_secs(900),
            cancel_grace: Duration::from_secs(5),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum WorkerError {
    #[error("could not start worker {name}: {source}")]
    Spawn {
        name: String,
        source: std::io::Error,
    },
    #[error("worker did not become ready within {0:?}")]
    StartupTimeout(Duration),
    #[error("worker speaks an unsupported protocol: {0}")]
    Protocol(String),
    #[error("worker exited unexpectedly ({status}){}", tail_suffix(.stderr_tail))]
    Exited { status: String, stderr_tail: String },
    #[error("worker stopped responding and was terminated")]
    Unresponsive,
    #[error("worker exceeded the {limit:?} time limit and was terminated{}", tail_suffix(.stderr_tail))]
    TimedOut {
        limit: Duration,
        stderr_tail: String,
    },
    #[error("cancelled")]
    Cancelled,
    #[error("{message}")]
    Remote {
        code: String,
        message: String,
        retryable: bool,
    },
}

fn tail_suffix(tail: &str) -> String {
    if tail.is_empty() {
        String::new()
    } else {
        format!("; last output:\n{tail}")
    }
}

/// Non-final messages a request produces.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Update {
    Progress {
        fraction: f64,
        message: String,
    },
    Log {
        level: String,
        message: String,
    },
    Metric {
        name: String,
        value: f64,
        step: Option<u64>,
    },
}

#[derive(Debug)]
struct Shared {
    last_seen: Instant,
    stderr_tail: VecDeque<String>,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    // The guarded data stays consistent even if a holder panicked.
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Debug)]
pub struct WorkerProcess {
    name: String,
    child: Box<dyn ChildWrapper>,
    stdin: ChildStdin,
    messages: mpsc::Receiver<WorkerMessage>,
    shared: Arc<Mutex<Shared>>,
    heartbeat_timeout: Duration,
    cancel_grace: Duration,
    request_timeout: Duration,
    methods: Vec<String>,
    pid: u32,
    dead: bool,
}

impl WorkerProcess {
    pub async fn spawn(spec: &WorkerSpec) -> Result<Self, WorkerError> {
        let spawn_error = |source| WorkerError::Spawn {
            name: spec.name.clone(),
            source,
        };
        let mut command = CommandWrap::with_new(&spec.program, |command| {
            command
                .args(&spec.args)
                .envs(spec.env.iter().map(|(k, v)| (k, v)))
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            for key in &spec.env_remove {
                command.env_remove(key);
            }
        });
        // Own the whole process tree so nothing keeps holding CUDA memory.
        command.wrap(KillOnDrop);
        #[cfg(windows)]
        command.wrap(process_wrap::tokio::JobObject);
        #[cfg(unix)]
        command.wrap(process_wrap::tokio::ProcessGroup::leader());

        let mut child = command.spawn().map_err(spawn_error)?;
        let missing = || spawn_error(std::io::Error::other("missing stdio pipe"));
        let stdin = child.stdin().take().ok_or_else(missing)?;
        let stdout = child.stdout().take().ok_or_else(missing)?;
        let stderr = child.stderr().take().ok_or_else(missing)?;

        let shared = Arc::new(Mutex::new(Shared {
            last_seen: Instant::now(),
            stderr_tail: VecDeque::new(),
        }));
        let (tx, messages) = mpsc::channel(256);

        tokio::spawn(read_stdout(
            BufReader::new(stdout),
            tx,
            shared.clone(),
            spec.name.clone(),
        ));
        tokio::spawn(read_stderr(
            BufReader::new(stderr),
            shared.clone(),
            spec.name.clone(),
        ));

        let mut worker = Self {
            name: spec.name.clone(),
            child,
            stdin,
            messages,
            shared,
            heartbeat_timeout: spec.heartbeat_timeout,
            cancel_grace: spec.cancel_grace,
            request_timeout: spec.request_timeout,
            methods: Vec::new(),
            pid: 0,
            dead: false,
        };
        worker.handshake(spec.startup_timeout).await?;
        Ok(worker)
    }

    async fn handshake(&mut self, startup_timeout: Duration) -> Result<(), WorkerError> {
        self.send(&HostMessage::Hello {
            protocol_versions: vec![PROTOCOL_VERSION],
        })
        .await?;
        let ready = timeout(startup_timeout, async {
            loop {
                match self.messages.recv().await {
                    Some(WorkerMessage::Ready {
                        protocol_version,
                        methods,
                        pid,
                        ..
                    }) => {
                        return Ok((protocol_version, methods, pid));
                    }
                    Some(WorkerMessage::Error { message, .. }) => {
                        return Err(WorkerError::Protocol(message));
                    }
                    Some(_) => {}
                    None => return Err(self.exited().await),
                }
            }
        })
        .await
        .map_err(|_| WorkerError::StartupTimeout(startup_timeout))??;
        let (version, methods, pid) = ready;
        if version != PROTOCOL_VERSION {
            return Err(WorkerError::Protocol(format!(
                "worker chose version {version}"
            )));
        }
        self.methods = methods;
        self.pid = pid;
        tracing::info!(worker = %self.name, pid, "worker ready");
        Ok(())
    }

    pub fn methods(&self) -> &[String] {
        &self.methods
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn is_alive(&mut self) -> bool {
        !self.dead && matches!(self.child.try_wait(), Ok(None))
    }

    async fn send(&mut self, message: &HostMessage) -> Result<(), WorkerError> {
        let mut line =
            serde_json::to_vec(message).map_err(|e| WorkerError::Protocol(e.to_string()))?;
        line.push(b'\n');
        let written = async {
            self.stdin.write_all(&line).await?;
            self.stdin.flush().await
        }
        .await;
        match written {
            Ok(()) => Ok(()),
            Err(_) => Err(self.exited().await),
        }
    }

    async fn exited(&mut self) -> WorkerError {
        // Give the stderr reader a moment to capture the traceback.
        let status = match timeout(Duration::from_secs(2), self.child.wait()).await {
            Ok(Ok(status)) => status.to_string(),
            _ => "exit status unknown".into(),
        };
        tokio::time::sleep(Duration::from_millis(100)).await;
        self.kill().await;
        WorkerError::Exited {
            status,
            stderr_tail: self.stderr_tail(),
        }
    }

    fn stderr_tail(&self) -> String {
        lock(&self.shared)
            .stderr_tail
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Sends one request and waits for its result. `&mut self` keeps requests serialized.
    pub async fn request(
        &mut self,
        method: &str,
        params: Value,
        job_id: Option<Uuid>,
        cancel: &CancellationToken,
        mut on_update: impl FnMut(Update),
    ) -> Result<Value, WorkerError> {
        if self.dead {
            return Err(WorkerError::Exited {
                status: "already stopped".into(),
                stderr_tail: String::new(),
            });
        }
        if cancel.is_cancelled() {
            return Err(WorkerError::Cancelled);
        }
        // Drop leftovers from earlier requests.
        while self.messages.try_recv().is_ok() {}

        let id = Uuid::now_v7();
        lock(&self.shared).last_seen = Instant::now();
        self.send(&HostMessage::Request {
            id,
            job_id,
            method: method.into(),
            params,
        })
        .await?;

        let mut kill_at: Option<Instant> = None;
        let deadline = Instant::now() + self.request_timeout;
        loop {
            let silent_at = lock(&self.shared).last_seen + self.heartbeat_timeout;
            tokio::select! {
                message = self.messages.recv() => match message {
                    None => {
                        return Err(if kill_at.is_some() {
                            self.kill().await;
                            WorkerError::Cancelled
                        } else {
                            self.exited().await
                        });
                    }
                    Some(WorkerMessage::Result { id: got, data }) if got == id => {
                        // A cancel that lost the race still counts as cancelled.
                        return if kill_at.is_some() { Err(WorkerError::Cancelled) } else { Ok(data) };
                    }
                    Some(WorkerMessage::Error { id: got, code, message, retryable })
                        if got.is_none() || got == Some(id) =>
                    {
                        return Err(if kill_at.is_some() || code == "cancelled" {
                            WorkerError::Cancelled
                        } else {
                            WorkerError::Remote { code, message, retryable }
                        });
                    }
                    Some(WorkerMessage::Progress { id: got, fraction, message }) if got == id => {
                        on_update(Update::Progress { fraction, message });
                    }
                    Some(WorkerMessage::Metric { id: got, name, value, step }) if got == id => {
                        on_update(Update::Metric { name, value, step });
                    }
                    Some(WorkerMessage::Log { level, message, .. }) => {
                        on_update(Update::Log { level, message: sanitize(&message) });
                    }
                    Some(_) => {}
                },
                () = cancel.cancelled(), if kill_at.is_none() => {
                    kill_at = Some(Instant::now() + self.cancel_grace);
                    // If the pipe is already broken the process is gone anyway.
                    if self.send(&HostMessage::Cancel { id }).await.is_err() {
                        return Err(WorkerError::Cancelled);
                    }
                }
                () = sleep_until(kill_at.unwrap_or_else(Instant::now)), if kill_at.is_some() => {
                    tracing::warn!(worker = %self.name, "cancel grace expired; killing worker");
                    self.kill().await;
                    return Err(WorkerError::Cancelled);
                }
                () = sleep_until(deadline) => {
                    self.kill().await;
                    return Err(WorkerError::TimedOut {
                        limit: self.request_timeout,
                        stderr_tail: self.stderr_tail(),
                    });
                }
                () = sleep_until(silent_at) => {
                    if lock(&self.shared).last_seen + self.heartbeat_timeout <= Instant::now() {
                        self.kill().await;
                        return Err(WorkerError::Unresponsive);
                    }
                }
            }
        }
    }

    /// Terminates the whole process tree and reaps it.
    pub async fn kill(&mut self) {
        if self.dead {
            return;
        }
        self.dead = true;
        let _ = self.child.start_kill();
        if timeout(Duration::from_secs(10), self.child.wait())
            .await
            .is_err()
        {
            tracing::error!(worker = %self.name, "worker did not exit after being killed");
        }
    }

    pub async fn shutdown(mut self) {
        if !self.dead && self.send(&HostMessage::Shutdown).await.is_ok() {
            let _ = timeout(Duration::from_secs(10), self.child.wait()).await;
        }
        self.kill().await;
    }
}

fn sanitize(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || *c == '\t')
        .take(2_000)
        .collect()
}

/// Reads one line, discarding anything beyond `MAX_LINE_BYTES`. `None` at end of stream.
async fn read_line(reader: &mut (impl AsyncBufRead + Unpin)) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    loop {
        let chunk = reader.fill_buf().await.ok()?;
        if chunk.is_empty() {
            return (!line.is_empty()).then_some(line);
        }
        let (take, done) = match chunk.iter().position(|b| *b == b'\n' || *b == b'\r') {
            Some(end) => (end + 1, true),
            None => (chunk.len(), false),
        };
        let keep = take.min(MAX_LINE_BYTES.saturating_sub(line.len()));
        line.extend_from_slice(&chunk[..keep]);
        reader.consume(take);
        if done {
            return Some(line);
        }
    }
}

async fn read_stdout(
    mut reader: impl AsyncBufRead + Unpin,
    tx: mpsc::Sender<WorkerMessage>,
    shared: Arc<Mutex<Shared>>,
    name: String,
) {
    while let Some(line) = read_line(&mut reader).await {
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        match serde_json::from_slice::<WorkerMessage>(&line) {
            Ok(message) => {
                lock(&shared).last_seen = Instant::now();
                match message {
                    WorkerMessage::Heartbeat { .. } => {}
                    WorkerMessage::Result { .. }
                    | WorkerMessage::Error { .. }
                    | WorkerMessage::Ready { .. } => {
                        if tx.send(message).await.is_err() {
                            break;
                        }
                    }
                    // Advisory messages are dropped rather than stalling the worker.
                    _ => {
                        let _ = tx.try_send(message);
                    }
                }
            }
            Err(error) => {
                tracing::warn!(worker = %name, %error, "ignoring non-protocol output on stdout");
            }
        }
    }
}

async fn read_stderr(
    mut reader: impl AsyncBufRead + Unpin,
    shared: Arc<Mutex<Shared>>,
    name: String,
) {
    while let Some(line) = read_line(&mut reader).await {
        let text = sanitize(String::from_utf8_lossy(&line).trim_end());
        if text.is_empty() {
            continue;
        }
        tracing::debug!(worker = %name, "{text}");
        let mut state = lock(&shared);
        if state.stderr_tail.len() == STDERR_TAIL_LINES {
            state.stderr_tail.pop_front();
        }
        state.stderr_tail.push_back(text);
    }
}
