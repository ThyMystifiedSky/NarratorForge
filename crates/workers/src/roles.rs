//! Which request parameters name files, by worker kind and method. A GPU node runs only the
//! methods listed here and treats only these parameters as paths: it never opens a path the
//! hub sends as-is. See `contracts/worker-protocol.md`, "Paths on GPU nodes".

/// Model ids are passed instead of paths when the model lives on another machine.
pub const MODEL_REF_PREFIX: &str = "nf-model:";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// A pinned model, found in the node's own verified store.
    Model,
    /// A file the hub has; the node fetches it by content hash.
    InputFile,
    /// A folder the hub has; the node fetches each file by content hash.
    InputDir,
    /// A file the worker writes; the node uploads it afterwards.
    OutputFile,
    /// A folder the worker writes into and may read back from (training checkpoints): the hub's
    /// current contents go to the node first, and changed files come back.
    WorkDir,
    /// Space the worker may fill and the hub never sees.
    Scratch,
    /// The training script, which the node has fetched and verified itself.
    Trainer,
}

/// Worker kinds as named by their specs.
pub const SPEECH_KINDS: [&str; 2] = ["voxcpm2-native", "voxcpm2-nanovllm"];
pub const TRANSCRIPTION: &str = "transcription";
pub const TRAINING: &str = "voxcpm-training";

/// `None`: the method may not run on a node.
pub fn roles(kind: &str, method: &str) -> Option<&'static [(&'static str, Role)]> {
    use Role::*;
    let speech = SPEECH_KINDS.contains(&kind);
    Some(match (method, kind) {
        ("load", _) if speech => &[("model_dir", Model), ("lora_dir", InputDir)],
        ("synthesize", _) if speech => {
            &[("reference_path", InputFile), ("output_path", OutputFile)]
        }
        ("load", TRANSCRIPTION) => &[("model_dir", Model)],
        ("transcribe", TRANSCRIPTION) => &[("audio_path", InputFile)],
        ("train", TRAINING) => &[
            ("trainer", Trainer),
            ("model_dir", Model),
            ("dataset_dir", InputDir),
            ("output_dir", WorkDir),
            ("cache_dir", Scratch),
        ],
        _ => return None,
    })
}

/// The model id in a parameter, whether passed as a reference or as a path to a pinned
/// revision (the last path component is the revision).
pub fn model_ref(value: &str) -> Option<&str> {
    value.strip_prefix(MODEL_REF_PREFIX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listed_methods_may_run_remotely() {
        assert!(roles("voxcpm2-native", "synthesize").is_some());
        assert!(roles("voxcpm2-nanovllm", "load").is_some());
        assert!(roles("transcription", "synthesize").is_none());
        assert!(roles("voxcpm-training", "load").is_none());
        assert!(roles("unknown", "load").is_none());
        let train = roles(TRAINING, "train").unwrap_or_default();
        assert!(train.contains(&("output_dir", Role::WorkDir)));
    }

    #[test]
    fn model_references_name_a_model() {
        assert_eq!(model_ref("nf-model:voxcpm2"), Some("voxcpm2"));
        assert_eq!(model_ref("C:/models/voxcpm2"), None);
    }
}
