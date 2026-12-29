//! VoxCPM2 in a Python worker. The official runtime is the authoritative baseline;
//! Nano-vLLM is an alternative engine serving the same methods.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use nf_core::speech::SynthesisRequest;
use nf_workers::{Launcher, Placement, Update, WorkerSpec};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::slot::{Call, WorkerSlot, python_worker, venv_python};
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

pub struct VoxCpm2Worker {
    engine: Engine,
    project_dir: PathBuf,
    command: Option<(PathBuf, Vec<OsString>)>,
    slot: WorkerSlot,
    launcher: Arc<dyn Launcher>,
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
            slot: WorkerSlot::new(),
            launcher: nf_workers::local(),
        }
    }

    /// Replaces the worker command, for tests that stand in a protocol-compatible double.
    pub fn with_command(mut self, program: PathBuf, args: Vec<OsString>) -> Self {
        self.command = Some((program, args));
        self
    }

    /// Decides where the worker starts: here, or on a GPU node.
    pub fn with_launcher(mut self, launcher: Arc<dyn Launcher>) -> Self {
        self.launcher = launcher;
        self
    }

    /// How this engine's worker starts on this computer.
    pub fn spec(&self) -> WorkerSpec {
        python_worker(
            self.id(),
            &self.project_dir,
            self.engine.module(),
            self.command.as_ref(),
        )
    }

    fn id(&self) -> &'static str {
        match self.engine {
            Engine::Official => NATIVE_ID,
            Engine::NanoVllm => NANOVLLM_ID,
        }
    }

    /// Whether this engine can run on this computer; `Err` explains what is missing.
    pub fn local_availability(&self) -> Result<(), String> {
        if self.command.is_some() {
            return Ok(());
        }
        if !venv_python(&self.project_dir).is_file() {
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
}

#[async_trait]
impl SpeechProvider for VoxCpm2Worker {
    fn descriptor(&self) -> ProviderDescriptor {
        let capabilities = ProviderCapabilities {
            synthesis: true,
            voice_design: true,
            reference_conditioning: true,
            // Not wired up yet, although both engines have it upstream.
            streaming: false,
            lora_inference: true,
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
        match self.launcher.placement(self.id()) {
            Placement::Here => self.local_availability(),
            Placement::Node { name, ready } => ready.map_err(|why| format!("On {name}: {why}")),
        }
    }

    fn is_loaded(&self) -> bool {
        self.slot.is_loaded()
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
        let spec = self.spec();
        // Nano-vLLM fixes the step count when it starts, so it is part of what is loaded.
        // So is the adapter: changing voices reloads.
        let mut load_params = match self.engine {
            Engine::Official => json!({ "model_dir": model_dir }),
            Engine::NanoVllm => json!({
                "model_dir": model_dir,
                "inference_timesteps": request.inference_timesteps,
            }),
        };
        if let Some(voice) = &request.voice {
            load_params["lora_dir"] = json!(voice.adapter_dir);
        }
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
        let call = Call {
            load_params,
            method: "synthesize",
            params,
            job_id,
            cancel,
            on_update,
        };
        let reply = self
            .slot
            .call::<LoadReport, SynthesisReport>(&spec, &*self.launcher, call)
            .await?;
        Ok(SynthesisOutcome {
            report: reply.response,
            model: reply.model,
            cold_start: reply.cold_start,
        })
    }

    async fn unload(&self) {
        self.slot.unload().await;
    }

    async fn unload_if_idle(&self, idle: Duration) -> bool {
        self.slot.unload_if_idle(idle).await
    }
}
