//! The lifecycle every model-holding worker shares: load once, reuse, discard when unhealthy,
//! unload when idle. Stopping the process is how CUDA memory is released.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use nf_workers::{Launcher, Update, Worker, WorkerError, WorkerSpec};
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::ProviderError;

struct Loaded {
    worker: Box<dyn Worker>,
    /// The parameters it was loaded with; different parameters mean a reload.
    key: Value,
    report: Value,
}

struct Slot {
    loaded: Option<Loaded>,
    last_used: Instant,
}

/// One response plus what is known about the loaded model.
pub(crate) struct Reply<L, R> {
    pub response: R,
    pub model: L,
    pub cold_start: bool,
}

pub(crate) struct WorkerSlot {
    slot: Mutex<Slot>,
    resident: AtomicBool,
}

pub(crate) struct Call<'a> {
    pub load_params: Value,
    pub method: &'a str,
    pub params: Value,
    pub job_id: Uuid,
    pub cancel: &'a CancellationToken,
    pub on_update: &'a mut (dyn FnMut(Update) + Send),
}

pub(crate) fn parse<T: DeserializeOwned>(value: Value) -> Result<T, ProviderError> {
    serde_json::from_value(value).map_err(|e| ProviderError::BadResponse(e.to_string()))
}

impl WorkerSlot {
    pub fn new() -> Self {
        Self {
            slot: Mutex::new(Slot {
                loaded: None,
                last_used: Instant::now(),
            }),
            resident: AtomicBool::new(false),
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.resident.load(Ordering::SeqCst)
    }

    async fn discard(&self, slot: &mut Slot) {
        if let Some(loaded) = slot.loaded.take() {
            loaded.worker.shutdown().await;
        }
        self.resident.store(false, Ordering::SeqCst);
    }

    /// Runs one request, starting and loading the worker first when necessary.
    pub async fn call<L: DeserializeOwned, R: DeserializeOwned>(
        &self,
        spec: &WorkerSpec,
        launcher: &dyn Launcher,
        call: Call<'_>,
    ) -> Result<Reply<L, R>, ProviderError> {
        let mut slot = self.slot.lock().await;
        let reusable = slot
            .loaded
            .as_mut()
            .is_some_and(|l| l.key == call.load_params && l.worker.is_alive());
        if !reusable {
            self.discard(&mut slot).await;
        }
        let cold_start = slot.loaded.is_none();
        let mut loaded = match slot.loaded.take() {
            Some(loaded) => loaded,
            None => {
                // If loading fails, dropping the worker kills its process tree.
                let mut worker = launcher.launch(spec).await?;
                let report = worker
                    .request(
                        "load",
                        call.load_params.clone(),
                        Some(call.job_id),
                        call.cancel,
                        &mut *call.on_update,
                    )
                    .await?;
                Loaded {
                    worker,
                    key: call.load_params,
                    report,
                }
            }
        };
        self.resident.store(true, Ordering::SeqCst);

        let response = loaded
            .worker
            .request(
                call.method,
                call.params,
                Some(call.job_id),
                call.cancel,
                &mut *call.on_update,
            )
            .await;
        slot.last_used = Instant::now();

        // After running out of memory the process may hold fragmented CUDA state.
        let unhealthy = matches!(&response, Err(WorkerError::Remote { code, .. }) if code == "out_of_memory")
            || !loaded.worker.is_alive();
        let report = loaded.report.clone();
        slot.loaded = Some(loaded);
        if unhealthy {
            self.discard(&mut slot).await;
        }
        Ok(Reply {
            response: parse(response?)?,
            model: parse(report)?,
            cold_start,
        })
    }

    pub async fn unload(&self) {
        let mut slot = self.slot.lock().await;
        self.discard(&mut slot).await;
    }

    /// Never waits for a busy worker.
    pub async fn unload_if_idle(&self, idle: Duration) -> bool {
        let Ok(mut slot) = self.slot.try_lock() else {
            return false;
        };
        if slot.loaded.is_none() || slot.last_used.elapsed() < idle {
            return false;
        }
        self.discard(&mut slot).await;
        true
    }
}

/// A worker started from a uv environment under `workers/<project>`.
pub(crate) fn python_worker(
    name: &str,
    project_dir: &std::path::Path,
    module: &str,
    command: Option<&(std::path::PathBuf, Vec<std::ffi::OsString>)>,
) -> WorkerSpec {
    let (program, args) = command.cloned().unwrap_or_else(|| {
        // -P keeps the working directory off sys.path; faulthandler prints the Python stack
        // if native code crashes.
        let args = ["-u", "-P", "-X", "utf8", "-X", "faulthandler", "-m", module]
            .map(Into::into)
            .to_vec();
        (venv_python(project_dir), args)
    });
    let mut spec = WorkerSpec::new(name, program);
    spec.args = args;
    // Models come from verified local directories; workers never need the network.
    spec.env = [
        ("HF_HUB_OFFLINE", "1"),
        ("TRANSFORMERS_OFFLINE", "1"),
        ("CUDA_DEVICE_ORDER", "PCI_BUS_ID"),
    ]
    .map(|(k, v)| (k.to_string(), v.into()))
    .to_vec();
    spec.env_remove = [
        "NARRATORFORGE_API_TOKEN",
        "HF_TOKEN",
        "HUGGING_FACE_HUB_TOKEN",
    ]
    .map(String::from)
    .to_vec();
    spec.heartbeat_timeout = Duration::from_secs(180);
    spec
}

pub(crate) fn venv_python(project_dir: &std::path::Path) -> std::path::PathBuf {
    project_dir.join(if cfg!(windows) {
        ".venv/Scripts/python.exe"
    } else {
        ".venv/bin/python"
    })
}
