//! Pinned model manifests, cache discovery, verified download.
//!
//! Only data files are listed. Repositories may also ship Python code (VoxCPM2 ships
//! `tokenization_voxcpm2.py`); NarratorForge neither downloads nor executes it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use futures_util::StreamExt;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct ModelFile {
    pub name: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct ModelSpec {
    pub id: &'static str,
    pub display_name: &'static str,
    pub repo: &'static str,
    pub revision: &'static str,
    /// License of the weights as declared on the model card; says nothing about training data.
    pub weights_license: &'static str,
    pub sample_rate: u32,
    pub files: &'static [ModelFile],
}

impl ModelSpec {
    pub fn total_size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

pub const VOXCPM2: ModelSpec = ModelSpec {
    id: "voxcpm2",
    display_name: "VoxCPM2 2B",
    repo: "openbmb/VoxCPM2",
    revision: "7936080b41163874f38610f46f438e2c0757f9fd",
    weights_license: "Apache-2.0",
    sample_rate: 48_000,
    files: &[
        ModelFile {
            name: "config.json",
            size: 4_336,
            sha256: "405f0dcd92f7feba6011ed4eac5c8d4f74cba9712f07fd5cfa3063bbdd95402c",
        },
        ModelFile {
            name: "special_tokens_map.json",
            size: 1_632,
            sha256: "068594063e37662c02b21acf42ebb334ef6a74fb810e68a2368f88f08351de76",
        },
        ModelFile {
            name: "tokenizer.json",
            size: 3_676_772,
            sha256: "f8984687e4a92a3503d521396d454b7d68e9fdaab2a0288eb3536c7c1aa4bc20",
        },
        ModelFile {
            name: "tokenizer_config.json",
            size: 5_059,
            sha256: "e78a3ebb48a0b9437efd1823b6b726c823da89e49dd8bcc90c02419d9baa772b",
        },
        ModelFile {
            name: "audiovae.pth",
            size: 376_951_122,
            sha256: "94b5d51e107e0507d4acc976cfdadb64edd6fd06d1f751dadbf2fd1594274bf1",
        },
        ModelFile {
            name: "model.safetensors",
            size: 4_580_080_592,
            sha256: "f7f964cfa9da23653baec6e6f7750719977ad944ed9f95fe52fe3a620506891d",
        },
    ],
};

/// CTranslate2 conversion of Whisper large-v3, used to check generated speech.
pub const WHISPER_LARGE_V3: ModelSpec = ModelSpec {
    id: "whisper-large-v3",
    display_name: "Whisper large-v3 (transcription)",
    repo: "Systran/faster-whisper-large-v3",
    revision: "edaa852ec7e145841d8ffdb056a99866b5f0a478",
    weights_license: "MIT",
    sample_rate: 16_000,
    files: &[
        ModelFile {
            name: "config.json",
            size: 2_394,
            sha256: "a9306624f5ec14270a014b647e5c316b6e03a662c369758d1b90697a7b0655b9",
        },
        ModelFile {
            name: "preprocessor_config.json",
            size: 340,
            sha256: "7ccc62c6f2765af1f3b46c00c9b5894426835a05021c8b9c01eecb6dfb542711",
        },
        ModelFile {
            name: "tokenizer.json",
            size: 2_480_617,
            sha256: "6d8cbd7cd0d8d5815e478dac67b85a26bbe77c1f5e0c6d76d1ce2abc0e5f21ca",
        },
        ModelFile {
            name: "vocabulary.json",
            size: 1_068_114,
            sha256: "c69260f2ab26d659b7c398f9a2b2b48ed0df16c3b47d7326782fd9cba71690c1",
        },
        ModelFile {
            name: "model.bin",
            size: 3_087_284_237,
            sha256: "69f74147e3334731bc3a76048724833325d2ec74642fb52620eda87352e3d4f1",
        },
    ],
};

pub const CATALOG: &[ModelSpec] = &[VOXCPM2, WHISPER_LARGE_V3];

pub fn find(id: &str) -> Option<&'static ModelSpec> {
    CATALOG.iter().find(|m| m.id == id)
}

#[derive(Debug, thiserror::Error)]
pub enum ModelError {
    #[error("{0} is not installed; download it first")]
    NotInstalled(&'static str),
    #[error("{file} failed verification: {reason}")]
    Corrupt { file: String, reason: String },
    #[error("download of {file} failed: {reason}")]
    Download { file: String, reason: String },
    #[error("cancelled")]
    Cancelled,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelSource {
    /// Downloaded by NarratorForge into its models directory.
    Managed,
    /// Reused from an existing Hugging Face cache; never modified.
    HuggingFaceCache,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelStatus {
    pub spec: ModelSpec,
    pub installed: bool,
    pub verified: bool,
    pub source: Option<ModelSource>,
    pub path: Option<PathBuf>,
}

/// Answers whether a model's worker will run on another machine, with its own copy.
pub type Elsewhere = Arc<dyn Fn(&ModelSpec) -> bool + Send + Sync>;

/// What a worker on a GPU node is given instead of a folder on this computer. The worker
/// protocol's file roles (`nf_workers::roles`) use the same prefix.
pub const MODEL_REF_PREFIX: &str = "nf-model:";

pub fn model_ref(spec: &ModelSpec) -> PathBuf {
    PathBuf::from(format!("{MODEL_REF_PREFIX}{}", spec.id))
}

#[derive(Clone)]
pub struct ModelStore {
    models_dir: PathBuf,
    hf_hub_dir: Option<PathBuf>,
    elsewhere: Option<Elsewhere>,
}

impl std::fmt::Debug for ModelStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModelStore")
            .field("models_dir", &self.models_dir)
            .field("hf_hub_dir", &self.hf_hub_dir)
            .field("elsewhere", &self.elsewhere.is_some())
            .finish()
    }
}

/// The Hugging Face hub cache this machine already uses, if any.
pub fn default_hf_hub_dir() -> Option<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if let Some(dir) = var("HF_HUB_CACHE") {
        return Some(dir);
    }
    if let Some(home) = var("HF_HOME") {
        return Some(home.join("hub"));
    }
    let home = var(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    Some(home.join(".cache").join("huggingface").join("hub"))
}

fn repo_dir_name(spec: &ModelSpec) -> String {
    spec.repo.replace('/', "--")
}

impl ModelStore {
    pub fn new(models_dir: PathBuf, hf_hub_dir: Option<PathBuf>) -> Self {
        Self {
            models_dir,
            hf_hub_dir,
            elsewhere: None,
        }
    }

    /// Lets [`Self::worker_dir`] hand out model references while GPU work runs elsewhere.
    pub fn with_elsewhere(mut self, elsewhere: Elsewhere) -> Self {
        self.elsewhere = Some(elsewhere);
        self
    }

    /// Whether `spec`'s worker would run on a GPU node with its own copy.
    pub fn runs_elsewhere(&self, spec: &ModelSpec) -> bool {
        self.elsewhere.as_ref().is_some_and(|f| f(spec))
    }

    /// What to give a worker that loads `spec`: a verified folder here, or a reference that a
    /// GPU node resolves to its own verified copy.
    pub async fn worker_dir(
        &self,
        spec: &ModelSpec,
        cancel: &CancellationToken,
        progress: impl FnMut(f64, &str),
    ) -> Result<PathBuf, ModelError> {
        if self.runs_elsewhere(spec) {
            return Ok(model_ref(spec));
        }
        self.ensure_verified(spec, cancel, progress).await
    }

    fn managed_dir(&self, spec: &ModelSpec) -> PathBuf {
        self.models_dir
            .join(repo_dir_name(spec))
            .join(spec.revision)
    }

    fn marker_path(&self, spec: &ModelSpec) -> PathBuf {
        self.models_dir
            .join(format!("{}-{}.verified", spec.id, spec.revision))
    }

    /// A directory holding every file of the pinned revision with the right size.
    pub fn locate(&self, spec: &ModelSpec) -> Option<(PathBuf, ModelSource)> {
        let cached = self.hf_hub_dir.as_ref().map(|hub| {
            let dir = hub
                .join(format!("models--{}", repo_dir_name(spec)))
                .join("snapshots")
                .join(spec.revision);
            (dir, ModelSource::HuggingFaceCache)
        });
        std::iter::once((self.managed_dir(spec), ModelSource::Managed))
            .chain(cached)
            .find(|(dir, _)| {
                spec.files.iter().all(|file| {
                    std::fs::metadata(dir.join(file.name))
                        .is_ok_and(|m| m.is_file() && m.len() == file.size)
                })
            })
    }

    /// Identifies the exact files that were hashed, so later edits invalidate verification.
    fn fingerprint(spec: &ModelSpec, dir: &Path) -> std::io::Result<String> {
        let mut text = format!("{}\n", dir.display());
        for file in spec.files {
            let modified = std::fs::metadata(dir.join(file.name))?
                .modified()?
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            text.push_str(&format!("{} {} {modified}\n", file.name, file.sha256));
        }
        Ok(text)
    }

    pub fn is_verified(&self, spec: &ModelSpec, dir: &Path) -> bool {
        let recorded = std::fs::read_to_string(self.marker_path(spec)).ok();
        recorded.is_some() && recorded == Self::fingerprint(spec, dir).ok()
    }

    pub fn status(&self, spec: &ModelSpec) -> ModelStatus {
        let found = self.locate(spec);
        ModelStatus {
            spec: *spec,
            installed: found.is_some(),
            verified: found
                .as_ref()
                .is_some_and(|(dir, _)| self.is_verified(spec, dir)),
            source: found.as_ref().map(|(_, source)| *source),
            path: found.map(|(dir, _)| dir),
        }
    }

    /// Hashes every file. `progress` receives a 0..=1 fraction and the file name.
    pub async fn verify(
        &self,
        spec: &ModelSpec,
        cancel: &CancellationToken,
        mut progress: impl FnMut(f64, &str),
    ) -> Result<PathBuf, ModelError> {
        let (dir, _) = self.locate(spec).ok_or(ModelError::NotInstalled(spec.id))?;
        let total = spec.total_size().max(1) as f64;
        let mut done = 0u64;
        for file in spec.files {
            let digest = hash_file(&dir.join(file.name), cancel, |bytes| {
                progress((done + bytes) as f64 / total, file.name);
            })
            .await?;
            if digest != file.sha256 {
                let _ = tokio::fs::remove_file(self.marker_path(spec)).await;
                return Err(ModelError::Corrupt {
                    file: file.name.into(),
                    reason: format!("expected sha256 {}, got {digest}", file.sha256),
                });
            }
            done += file.size;
        }
        tokio::fs::create_dir_all(&self.models_dir).await?;
        tokio::fs::write(self.marker_path(spec), Self::fingerprint(spec, &dir)?).await?;
        Ok(dir)
    }

    /// Returns a verified directory, hashing only if this has not been done for these files.
    pub async fn ensure_verified(
        &self,
        spec: &ModelSpec,
        cancel: &CancellationToken,
        progress: impl FnMut(f64, &str),
    ) -> Result<PathBuf, ModelError> {
        let (dir, _) = self.locate(spec).ok_or(ModelError::NotInstalled(spec.id))?;
        if self.is_verified(spec, &dir) {
            return Ok(dir);
        }
        self.verify(spec, cancel, progress).await
    }

    /// `Some` when a complete verified copy exists. A bad file in the managed directory is
    /// removed so it can be fetched again; a shared cache is never modified.
    async fn reuse_or_repair(
        &self,
        spec: &ModelSpec,
        cancel: &CancellationToken,
        progress: impl FnMut(f64, &str),
    ) -> Result<Option<PathBuf>, ModelError> {
        let Some((_, source)) = self.locate(spec) else {
            return Ok(None);
        };
        match self.ensure_verified(spec, cancel, progress).await {
            Err(ModelError::Corrupt { file, .. }) => {
                if source == ModelSource::Managed {
                    tokio::fs::remove_file(self.managed_dir(spec).join(file)).await?;
                }
                // The managed download takes precedence over a corrupt shared cache.
                Ok(None)
            }
            other => other.map(Some),
        }
    }

    /// Downloads missing files with resume, then verifies. A complete cache is reused as is.
    pub async fn download(
        &self,
        spec: &ModelSpec,
        cancel: &CancellationToken,
        mut progress: impl FnMut(f64, &str),
    ) -> Result<PathBuf, ModelError> {
        if let Some(dir) = self.reuse_or_repair(spec, cancel, &mut progress).await? {
            return Ok(dir);
        }
        let client = reqwest::Client::builder()
            .user_agent(concat!("narratorforge/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| ModelError::Download {
                file: spec.repo.into(),
                reason: e.to_string(),
            })?;
        let dir = self.managed_dir(spec);
        tokio::fs::create_dir_all(&dir).await?;
        let total = spec.total_size().max(1) as f64;
        let mut done = 0u64;
        for file in spec.files {
            let target = dir.join(file.name);
            let complete = tokio::fs::metadata(&target)
                .await
                .is_ok_and(|m| m.len() == file.size);
            if !complete {
                let url = format!(
                    "https://huggingface.co/{}/resolve/{}/{}",
                    spec.repo, spec.revision, file.name
                );
                download_file(&client, &url, &target, file, cancel, |bytes| {
                    progress(0.9 * (done + bytes) as f64 / total, file.name);
                })
                .await?;
            }
            done += file.size;
        }
        self.verify(spec, cancel, |f, name| progress(0.9 + 0.1 * f, name))
            .await
    }
}

async fn hash_file(
    path: &Path,
    cancel: &CancellationToken,
    mut progress: impl FnMut(u64),
) -> Result<String, ModelError> {
    let mut file = tokio::fs::File::open(path).await?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 4 << 20];
    let mut read = 0u64;
    loop {
        if cancel.is_cancelled() {
            return Err(ModelError::Cancelled);
        }
        let n = file.read(&mut buffer).await?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        read += n as u64;
        progress(read);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

async fn download_file(
    client: &reqwest::Client,
    url: &str,
    target: &Path,
    file: &ModelFile,
    cancel: &CancellationToken,
    mut progress: impl FnMut(u64),
) -> Result<(), ModelError> {
    let failed = |reason: String| ModelError::Download {
        file: file.name.into(),
        reason,
    };
    let partial = target.with_extension(format!(
        "{}.partial",
        target.extension().and_then(|e| e.to_str()).unwrap_or("bin")
    ));
    let mut have = tokio::fs::metadata(&partial).await.map_or(0, |m| m.len());
    if have > file.size {
        tokio::fs::remove_file(&partial).await?;
        have = 0;
    }
    if have < file.size {
        let mut request = client.get(url);
        if have > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={have}-"));
        }
        let response = tokio::select! {
            () = cancel.cancelled() => return Err(ModelError::Cancelled),
            response = request.send() => response.map_err(|e| failed(e.to_string()))?,
        };
        let status = response.status();
        if !status.is_success() {
            return Err(failed(format!("HTTP {status}")));
        }
        // A server that ignores Range sends the whole file again.
        if status != reqwest::StatusCode::PARTIAL_CONTENT {
            have = 0;
        }
        let mut out = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(have > 0)
            .truncate(have == 0)
            .open(&partial)
            .await?;
        let mut body = response.bytes_stream();
        loop {
            let chunk = tokio::select! {
                () = cancel.cancelled() => {
                    out.flush().await?;
                    return Err(ModelError::Cancelled);
                }
                chunk = body.next() => chunk,
            };
            let Some(chunk) = chunk else { break };
            let chunk = chunk.map_err(|e| failed(e.to_string()))?;
            have += chunk.len() as u64;
            if have > file.size {
                return Err(failed("server sent more data than expected".into()));
            }
            out.write_all(&chunk).await?;
            progress(have);
        }
        out.flush().await?;
        out.sync_all().await?;
    }
    let digest = hash_file(&partial, cancel, |_| {}).await?;
    if digest != file.sha256 {
        tokio::fs::remove_file(&partial).await?;
        return Err(ModelError::Corrupt {
            file: file.name.into(),
            reason: "checksum mismatch after download".into(),
        });
    }
    tokio::fs::rename(&partial, target).await?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    // sha256 of "hello"
    const HELLO: ModelFile = ModelFile {
        name: "w.bin",
        size: 5,
        sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824",
    };
    const TINY: ModelSpec = ModelSpec {
        id: "tiny",
        display_name: "Tiny",
        repo: "org/tiny",
        revision: "abc",
        weights_license: "none",
        sample_rate: 1,
        files: &[HELLO],
    };

    fn write(dir: &Path, text: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("w.bin"), text).unwrap();
    }

    #[tokio::test]
    async fn reuses_a_hugging_face_snapshot_and_records_verification() {
        let root = tempfile::tempdir().unwrap();
        let store = ModelStore::new(root.path().join("models"), Some(root.path().join("hub")));
        assert!(!store.status(&TINY).installed);
        let snapshot = root.path().join("hub/models--org--tiny/snapshots/abc");
        write(&snapshot, "hello");
        let status = store.status(&TINY);
        assert_eq!(status.source, Some(ModelSource::HuggingFaceCache));
        assert!(!status.verified);
        // Nothing to download: the existing cache is verified in place.
        store
            .download(&TINY, &CancellationToken::new(), |_, _| {})
            .await
            .unwrap();
        assert!(store.status(&TINY).verified);
        assert!(!store.managed_dir(&TINY).exists());
    }

    #[tokio::test]
    async fn detects_corruption_and_wrong_sizes() {
        let root = tempfile::tempdir().unwrap();
        let store = ModelStore::new(root.path().join("models"), None);
        write(&store.managed_dir(&TINY), "HELLO");
        let result = store
            .verify(&TINY, &CancellationToken::new(), |_, _| {})
            .await;
        assert!(matches!(result, Err(ModelError::Corrupt { .. })));
        write(&store.managed_dir(&TINY), "hello!");
        assert!(!store.status(&TINY).installed);
    }

    #[tokio::test]
    async fn repair_removes_a_corrupt_managed_file_but_never_touches_a_shared_cache() {
        let root = tempfile::tempdir().unwrap();
        let store = ModelStore::new(root.path().join("models"), Some(root.path().join("hub")));
        let cancel = CancellationToken::new();
        let snapshot = root.path().join("hub/models--org--tiny/snapshots/abc");

        write(&snapshot, "HELLO");
        let reused = store
            .reuse_or_repair(&TINY, &cancel, |_, _| {})
            .await
            .unwrap();
        assert!(reused.is_none(), "a download is needed");
        assert!(snapshot.join("w.bin").exists());

        write(&store.managed_dir(&TINY), "HELLO");
        let reused = store
            .reuse_or_repair(&TINY, &cancel, |_, _| {})
            .await
            .unwrap();
        assert!(reused.is_none());
        assert!(!store.managed_dir(&TINY).join("w.bin").exists());
    }

    #[tokio::test]
    async fn verification_honors_cancellation() {
        let root = tempfile::tempdir().unwrap();
        let store = ModelStore::new(root.path().join("models"), None);
        write(&store.managed_dir(&TINY), "hello");
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(matches!(
            store.verify(&TINY, &cancel, |_, _| {}).await,
            Err(ModelError::Cancelled)
        ));
    }

    #[test]
    fn catalog_ids_resolve() {
        assert_eq!(find("voxcpm2").map(|m| m.sample_rate), Some(48_000));
        for file in CATALOG.iter().flat_map(|m| m.files) {
            assert_eq!(file.sha256.len(), 64, "{}", file.name);
        }
        assert!(find("../etc").is_none());
    }
}
