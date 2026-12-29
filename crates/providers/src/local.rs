//! How a GPU node starts, on itself, the workers a hub asks for.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use nf_workers::WorkerSpec;
use nf_workers::roles::{TRAINING, TRANSCRIPTION};

use crate::{LoraTrainer, NANOVLLM_ID, NATIVE_ID, VoxCpm2Worker, WhisperWorker};

/// Every worker kind a node may offer.
pub const KINDS: [&str; 4] = [NATIVE_ID, NANOVLLM_ID, TRANSCRIPTION, TRAINING];

/// The pinned model a kind loads (`nf_models` ids).
pub fn model_for(kind: &str) -> Option<&'static str> {
    match kind {
        NATIVE_ID | NANOVLLM_ID | TRAINING => Some("voxcpm2"),
        TRANSCRIPTION => Some("whisper-large-v3"),
        _ => None,
    }
}

/// The worker of `kind` on this computer, or why it cannot start. `command` stands in a
/// protocol-compatible double, for tests.
pub fn local_worker(
    kind: &str,
    workers_dir: &Path,
    command: Option<(PathBuf, Vec<OsString>)>,
) -> Result<WorkerSpec, String> {
    let speech = |worker: VoxCpm2Worker| {
        let worker = match &command {
            Some((program, args)) => worker.with_command(program.clone(), args.clone()),
            None => worker,
        };
        worker.local_availability().map(|()| worker.spec())
    };
    match kind {
        NATIVE_ID => speech(VoxCpm2Worker::native(workers_dir)),
        NANOVLLM_ID => speech(VoxCpm2Worker::nanovllm(workers_dir)),
        TRANSCRIPTION => {
            let mut worker = WhisperWorker::new(workers_dir);
            if let Some((program, args)) = command {
                worker = worker.with_command(program, args);
            }
            worker.local_availability().map(|()| worker.spec())
        }
        TRAINING => {
            let mut trainer = LoraTrainer::new(workers_dir);
            if let Some((program, args)) = command {
                trainer = trainer.with_command(program, args);
            }
            trainer.local_availability().map(|()| trainer.spec())
        }
        other => Err(format!("unknown worker kind {other}")),
    }
}

/// The training script a node passes to its own trainer.
pub fn trainer_script(workers_dir: &Path) -> PathBuf {
    LoraTrainer::new(workers_dir).script()
}
