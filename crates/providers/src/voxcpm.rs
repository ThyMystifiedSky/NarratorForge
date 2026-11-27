//! VoxCPM2 in a Python worker. The official runtime is the authoritative baseline;
//! Nano-vLLM is an alternative engine serving the same methods.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use nf_core::speech::SynthesisRequest;
use nf_workers::{Update, WorkerError, WorkerProcess, WorkerSpec};
use serde_json::{Value, json};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use crate::{
    LoadReport, ProviderCapabilities, ProviderDescriptor, ProviderError, SpeechProvider,
    SynthesisOutcome, SynthesisReport,
};

pub const NATIVE_ID: &str = "voxcpm2-native";
pub const NANOVLLM_ID: &str = "voxcpm2-nanovllm";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Engine {
    Official,
    NanoVllm,
}

impl Engine {
    fn project(self) -> &'static str {
        match self {
            Self::Official => "voxcpm",
            Self::NanoVllm => "nanovllm",
        }
    }

    fn module(self) -> &'static str {
        match self {
            Self::Official => "nf_voxcpm",
            Self::NanoVllm => "nf_nanovllm",
        }
    }
}

struct Loaded {
    worker: WorkerProcess,
    model_dir: PathBuf,
    report: LoadReport,
}

struct Slot {
    loaded: Option<Loaded>,
    last_used: Instant,
}

pub struct VoxCpm2Worker {
    engine: Engine,
    project_dir: PathBuf,
    command: Option<(PathBuf, Vec<OsString>)>,
    slot: Mutex<Slot>,
    resident: AtomicBool,
}

impl VoxCpm2Worker {
    /// The official runtime. `workers_dir` is the repository's `workers` directory.
    pub fn native(workers_dir: &Path) -> Self {
        Self::new(Engine::Official, workers_dir)
    }

    pub fn nanovllm(workers_dir: &Path) -> Self {
        Self::new(Engine::NanoVllm, workers_dir)
    }

    fn new(engine: Engine, workers_dir: &Path) -> Self {
        Self {
            engine,
            project_dir: workers_dir.join(engine.project()),
            command: None,
            slot: Mutex::new(Slot {
                loaded: None,
                last_used: Instant::now(),
            }),
            resident: AtomicBool::new(false),
        }
    }

    /// Replaces the worker command, for tests that stand in a protocol-compatible double.
    pub fn with_command(mut self, program: PathBuf, args: Vec<OsString>) -> Self {
        self.command = Some((program, args));
        self
    }

    fn python(&self) -> PathBuf {
        let relative = if cfg!(windows) {
            ".venv/Scripts/python.exe"
        } else {
            ".venv/bin/python"
        };
        self.project_dir.join(relative)
    }

    fn worker_spec(&self) -> WorkerSpec {
        let (program, args) = self.command.clone().unwrap_or_else(|| {
            // -P keeps the working directory off sys.path.
            // faulthandler prints the Python stack if native code crashes.
            let args = [
                "-u",
                "-P",
                "-X",
                "utf8",
                "-X",
                "faulthandler",
                "-m",
                self.engine.module(),
            ]
            .map(Into::into)
            .to_vec();
            (self.python(), args)
        });
        let mut spec = WorkerSpec::new(self.descriptor().id, program);
        spec.args = args;
        // The model comes from a verified local directory; the worker never needs the network.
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

    async fn drop_loaded(&self, slot: &mut Slot) {
        if let Some(loaded) = slot.loaded.take() {
            loaded.worker.shutdown().await;
        }
        self.resident.store(false, Ordering::SeqCst);
    }

    async fn load(
        &self,
        model_dir: &Path,
        inference_timesteps: u32,
        job_id: uuid::Uuid,
        cancel: &CancellationToken,
        on_update: &mut (dyn FnMut(Update) + Send),
    ) -> Result<Loaded, ProviderError> {
        let mut worker = WorkerProcess::spawn(&self.worker_spec()).await?;
        // Nano-vLLM fixes the step count at start; the official worker ignores it here.
        let params = json!({ "model_dir": model_dir, "inference_timesteps": inference_timesteps });
        let response = worker
            .request("load", params, Some(job_id), cancel, on_update)
            .await?;
        let report: LoadReport = parse(response)?;
        Ok(Loaded {
            worker,
            model_dir: model_dir.into(),
            report,
        })
    }
}

fn parse<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, ProviderError> {
    serde_json::from_value(value).map_err(|e| ProviderError::BadResponse(e.to_string()))
}

#[async_trait]
impl SpeechProvider for VoxCpm2Worker {
    fn descriptor(&self) -> ProviderDescriptor {
        let capabilities = ProviderCapabilities {
            synthesis: true,
            voice_design: true,
            reference_conditioning: true,
            // Not wired up yet, although both engines have them upstream.
            streaming: false,
            lora_inference: false,
            training: false,
        };
        let (id, display_name, estimated_vram_mib) = match self.engine {
            // Upstream quotes about 8 GB; this leaves headroom over that figure.
            Engine::Official => (NATIVE_ID, "VoxCPM2 (official runtime)", 9 * 1024),
            // The worker plans for 12 GiB.
            Engine::NanoVllm => (NANOVLLM_ID, "VoxCPM2 (Nano-vLLM)", 13 * 1024),
        };
        ProviderDescriptor {
            id,
            display_name,
            model_id: "voxcpm2",
            capabilities,
            estimated_vram_mib,
        }
    }

    fn availability(&self) -> Result<(), String> {
        if self.command.is_some() {
            return Ok(());
        }
        if !self.python().is_file() {
            let how = match self.engine {
                Engine::Official => format!("Run `uv sync` in {}", self.project_dir.display()),
                Engine::NanoVllm => "Run scripts/build_nanovllm.ps1".into(),
            };
            return Err(format!("The Python environment is not installed. {how}"));
        }
        let flash_attn = self.project_dir.join(".venv/Lib/site-packages/flash_attn");
        if self.engine == Engine::NanoVllm && cfg!(windows) && !flash_attn.is_dir() {
            return Err("flash-attn is not built. Run scripts/build_nanovllm.ps1".into());
        }
        Ok(())
    }

    fn is_loaded(&self) -> bool {
        self.resident.load(Ordering::SeqCst)
    }

    async fn synthesize(
        &self,
        request: &SynthesisRequest,
        model_dir: &Path,
        output: &Path,
        job_id: uuid::Uuid,
        cancel: &CancellationToken,
        on_update: &mut (dyn FnMut(Update) + Send),
    ) -> Result<SynthesisOutcome, ProviderError> {
        self.availability().map_err(ProviderError::Unavailable)?;
        let mut slot = self.slot.lock().await;

        let reusable = slot
            .loaded
            .as_mut()
            .is_some_and(|l| l.model_dir == model_dir && l.worker.is_alive());
        if !reusable {
            self.drop_loaded(&mut slot).await;
        }
        let cold_start = slot.loaded.is_none();
        let mut loaded = match slot.loaded.take() {
            Some(loaded) => loaded,
            None => {
                let steps = request.inference_timesteps;
                self.load(model_dir, steps, job_id, cancel, on_update)
                    .await?
            }
        };
        self.resident.store(true, Ordering::SeqCst);

        let reference = request.reference.as_ref();
        let params = json!({
            "text": request.text,
            "voice_description": request.voice_description,
            "cfg_value": request.cfg_value,
            "inference_timesteps": request.inference_timesteps,
            "seed": request.seed,
            "reference_path": reference.map(|r| &r.path),
            "prompt_text": reference.and_then(|r| r.transcript.as_ref()),
            "output_path": output,
        });
        let response = loaded
            .worker
            .request("synthesize", params, Some(job_id), cancel, on_update)
            .await;
        slot.last_used = Instant::now();

        // After running out of memory the process may hold fragmented CUDA state: restart it.
        let discard = matches!(&response, Err(WorkerError::Remote { code, .. }) if code == "out_of_memory")
            || !loaded.worker.is_alive();
        let model = loaded.report.clone();
        slot.loaded = Some(loaded);
        if discard {
            self.drop_loaded(&mut slot).await;
        }
        Ok(SynthesisOutcome {
            report: parse::<SynthesisReport>(response?)?,
            model,
            cold_start,
        })
    }

    async fn unload(&self) {
        let mut slot = self.slot.lock().await;
        self.drop_loaded(&mut slot).await;
    }

    async fn unload_if_idle(&self, idle: Duration) -> bool {
        let Ok(mut slot) = self.slot.try_lock() else {
            return false;
        };
        if slot.loaded.is_none() || slot.last_used.elapsed() < idle {
            return false;
        }
        self.drop_loaded(&mut slot).await;
        true
    }
}
