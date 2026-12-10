//! Startup configuration (file + environment + flags) and UI-editable runtime settings.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const DEFAULT_PORT: u16 = 7878;
pub const MIN_TOKEN_LEN: usize = 24;
pub const MAX_REGENERATIONS: u32 = 5;
/// Where Ollama listens by default.
pub const DEFAULT_LLM_URL: &str = "http://127.0.0.1:11434/v1";

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("could not read {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("invalid configuration in {path}: {source}")]
    Parse {
        path: PathBuf,
        source: Box<toml::de::Error>,
    },
    #[error("could not determine a data directory; pass --data-dir")]
    NoDataDir,
    #[error(
        "binding to {0} requires NARRATORFORGE_API_TOKEN of at least {MIN_TOKEN_LEN} characters \
         (a token is mandatory for any non-loopback address and a short token is never accepted)"
    )]
    TokenRequired(SocketAddr),
}

/// Contents of `<data_dir>/config.toml`. Every field is optional.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigFile {
    bind: Option<SocketAddr>,
    models_dir: Option<PathBuf>,
    workers_dir: Option<PathBuf>,
    web_dir: Option<PathBuf>,
    #[serde(default)]
    allowed_hosts: Vec<String>,
    #[serde(default)]
    library_roots: Vec<PathBuf>,
}

#[derive(Debug, Default, Clone)]
pub struct ConfigOverrides {
    pub data_dir: Option<PathBuf>,
    pub bind: Option<SocketAddr>,
    pub models_dir: Option<PathBuf>,
    pub workers_dir: Option<PathBuf>,
    pub web_dir: Option<PathBuf>,
    pub api_token: Option<String>,
    pub library_roots: Vec<PathBuf>,
}

#[derive(Clone)]
pub struct AppConfig {
    pub data_dir: PathBuf,
    pub models_dir: PathBuf,
    pub workers_dir: PathBuf,
    pub web_dir: PathBuf,
    pub bind: SocketAddr,
    /// Extra `Host` header names accepted besides loopback names and the bind address.
    pub allowed_hosts: Vec<String>,
    /// Folders from `config.toml` and flags that the HTTP API may browse and import from.
    /// More can be added in the app when `folders_editable` allows it.
    pub library_roots: Vec<PathBuf>,
    /// Never serialized or logged.
    pub api_token: Option<String>,
}

impl std::fmt::Debug for AppConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppConfig")
            .field("data_dir", &self.data_dir)
            .field("models_dir", &self.models_dir)
            .field("workers_dir", &self.workers_dir)
            .field("web_dir", &self.web_dir)
            .field("bind", &self.bind)
            .field("allowed_hosts", &self.allowed_hosts)
            .field("library_roots", &self.library_roots)
            .field("api_token", &self.api_token.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

impl AppConfig {
    /// Precedence: overrides (flags/env), then `config.toml`, then defaults.
    pub fn load(overrides: ConfigOverrides) -> Result<Self, ConfigError> {
        let data_dir = match overrides.data_dir {
            Some(dir) => dir,
            None => directories::ProjectDirs::from("", "", "NarratorForge")
                .map(|d| d.data_local_dir().to_path_buf())
                .ok_or(ConfigError::NoDataDir)?,
        };
        let data_dir = std::path::absolute(&data_dir).map_err(|source| ConfigError::Read {
            path: data_dir.clone(),
            source,
        })?;
        let file = read_file(&data_dir.join("config.toml"))?;

        let config = AppConfig {
            models_dir: overrides
                .models_dir
                .or(file.models_dir)
                .unwrap_or_else(|| data_dir.join("models")),
            workers_dir: overrides
                .workers_dir
                .or(file.workers_dir)
                .unwrap_or_else(|| find_dir("workers")),
            web_dir: overrides
                .web_dir
                .or(file.web_dir)
                .unwrap_or_else(|| find_dir("apps/web/dist")),
            bind: overrides
                .bind
                .or(file.bind)
                .unwrap_or_else(|| SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), DEFAULT_PORT)),
            allowed_hosts: file.allowed_hosts,
            library_roots: file
                .library_roots
                .into_iter()
                .chain(overrides.library_roots)
                .collect(),
            api_token: overrides.api_token.filter(|t| !t.is_empty()),
            data_dir,
        };
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        let acceptable = match &self.api_token {
            Some(token) => token.len() >= MIN_TOKEN_LEN,
            None => self.bind.ip().is_loopback(),
        };
        if acceptable {
            Ok(())
        } else {
            Err(ConfigError::TokenRequired(self.bind))
        }
    }

    /// Whether the app may add library folders over HTTP: only when nothing but this machine
    /// can be expected to reach the server. A proxy or network address turns it off.
    pub fn folders_editable(&self) -> bool {
        self.bind.ip().is_loopback() && self.allowed_hosts.is_empty()
    }

    pub fn database_path(&self) -> PathBuf {
        self.data_dir.join("narratorforge.db")
    }

    /// Trained voices: one folder per narrator, one per training run inside it.
    pub fn voices_dir(&self) -> PathBuf {
        self.data_dir.join("voices")
    }

    /// Generated audiobooks: passages and exports, one folder per production.
    pub fn productions_dir(&self) -> PathBuf {
        self.data_dir.join("productions")
    }

    /// Caches made while training. They hold copies of dataset text, so they stay here.
    pub fn training_cache_dir(&self) -> PathBuf {
        self.data_dir.join("training-cache")
    }

    /// Exported training datasets.
    pub fn datasets_dir(&self) -> PathBuf {
        self.data_dir.join("datasets")
    }

    /// Scratch space, emptied at startup.
    pub fn temp_dir(&self) -> PathBuf {
        self.data_dir.join("tmp")
    }

    /// Managed copies of imported files.
    pub fn library_dir(&self) -> PathBuf {
        self.data_dir.join("library")
    }

    pub fn artifacts_dir(&self) -> PathBuf {
        self.data_dir.join("artifacts")
    }
}

fn read_file(path: &Path) -> Result<ConfigFile, ConfigError> {
    match std::fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text).map_err(|e| ConfigError::Parse {
            path: path.into(),
            source: Box::new(e),
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(ConfigFile::default()),
        Err(source) => Err(ConfigError::Read {
            path: path.into(),
            source,
        }),
    }
}

/// Looks for a repository directory above the executable. The working directory is deliberately
/// not searched: it would let a planted `workers` folder decide which program gets run.
fn find_dir(relative: &str) -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    let found = exe
        .ancestors()
        .skip(1)
        .map(|root| root.join(relative))
        .find(|candidate| candidate.is_dir());
    // The fallback stays next to the executable, never relative to the working directory.
    found.unwrap_or_else(|| exe.parent().unwrap_or(Path::new("")).join(relative))
}

/// `RuntimeSettings::gpu_target` values that are not node names.
pub const GPU_AUTO: &str = "auto";
pub const GPU_LOCAL: &str = "local";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RuntimeSettings {
    /// Idle time before a loaded model worker is stopped; 0 keeps it loaded.
    pub idle_unload_seconds: u64,
    /// Extra free VRAM required on top of a job's estimate.
    pub vram_safety_margin_mib: u64,
    pub default_cfg_value: f64,
    pub default_inference_timesteps: u32,
    /// Transcribe generated speech and regenerate it when words were added or lost.
    pub verify_speech: bool,
    /// Extra takes allowed before a clip is flagged for review.
    pub max_regenerations: u32,
    /// OpenAI-compatible server for literary analysis.
    pub llm_url: String,
    /// Which of its models; empty until one is chosen.
    pub llm_model: String,
    /// Permits sending book text to a server that is not this computer.
    pub llm_allow_remote: bool,
    /// Where GPU work runs: `auto` (a connected GPU node if there is one, otherwise here),
    /// `local`, or a GPU node's name.
    pub gpu_target: String,
}

impl Default for RuntimeSettings {
    fn default() -> Self {
        Self {
            idle_unload_seconds: 300,
            vram_safety_margin_mib: 1024,
            default_cfg_value: 2.0,
            default_inference_timesteps: 10,
            verify_speech: true,
            max_regenerations: 2,
            llm_url: DEFAULT_LLM_URL.into(),
            llm_model: String::new(),
            llm_allow_remote: false,
            gpu_target: GPU_AUTO.into(),
        }
    }
}

impl RuntimeSettings {
    pub fn validate(&self) -> Result<(), String> {
        if self.idle_unload_seconds > 86_400 {
            return Err("idle_unload_seconds must be at most 86400".into());
        }
        if self.vram_safety_margin_mib > 16_384 {
            return Err("vram_safety_margin_mib must be at most 16384".into());
        }
        if self.max_regenerations > MAX_REGENERATIONS {
            return Err(format!(
                "max_regenerations must be at most {MAX_REGENERATIONS}"
            ));
        }
        if !(1.0..=5.0).contains(&self.default_cfg_value) {
            return Err("default_cfg_value must be between 1.0 and 5.0".into());
        }
        if !(4..=50).contains(&self.default_inference_timesteps) {
            return Err("default_inference_timesteps must be between 4 and 50".into());
        }
        if self.llm_url.len() > 500 || self.llm_model.len() > 200 {
            return Err("the language model address or name is too long".into());
        }
        if self.gpu_target.trim().is_empty() || self.gpu_target.len() > 100 {
            return Err("gpu_target must be auto, local or a GPU node's name".into());
        }
        if !(self.llm_url.starts_with("http://") || self.llm_url.starts_with("https://")) {
            return Err("llm_url must start with http:// or https://".into());
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn overrides(dir: &Path) -> ConfigOverrides {
        ConfigOverrides {
            data_dir: Some(dir.into()),
            ..Default::default()
        }
    }

    #[test]
    fn defaults_to_loopback_without_token() {
        let dir = tempfile::tempdir().unwrap();
        let config = AppConfig::load(overrides(dir.path())).unwrap();
        assert!(config.bind.ip().is_loopback());
        assert!(config.api_token.is_none());
    }

    #[test]
    fn network_bind_requires_a_long_token() {
        let dir = tempfile::tempdir().unwrap();
        let mut o = overrides(dir.path());
        o.bind = Some("0.0.0.0:7878".parse().unwrap());
        assert!(matches!(
            AppConfig::load(o.clone()),
            Err(ConfigError::TokenRequired(_))
        ));
        o.api_token = Some("short".into());
        assert!(AppConfig::load(o.clone()).is_err());
        o.api_token = Some("x".repeat(32));
        let config = AppConfig::load(o).unwrap();
        assert!(!format!("{config:?}").contains("xxxx"));
    }

    #[test]
    fn default_directories_never_depend_on_the_working_directory() {
        let dir = tempfile::tempdir().unwrap();
        let config = AppConfig::load(overrides(dir.path())).unwrap();
        assert!(config.workers_dir.is_absolute(), "{:?}", config.workers_dir);
        assert!(config.web_dir.is_absolute(), "{:?}", config.web_dir);
    }

    #[test]
    fn rejects_unknown_keys_in_config_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("config.toml"), "bnid = \"127.0.0.1:1\"").unwrap();
        assert!(matches!(
            AppConfig::load(overrides(dir.path())),
            Err(ConfigError::Parse { .. })
        ));
    }
}
