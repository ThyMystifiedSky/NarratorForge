//! GPU (NVML), host and tool discovery. Everything here is read-only.

use std::path::Path;
use std::process::Command;

use nvml_wrapper::Nvml;
use nvml_wrapper::enum_wrappers::device::TemperatureSensor;
use serde::Serialize;

const MIB: u64 = 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct GpuInfo {
    pub index: u32,
    pub name: String,
    pub compute_capability: Option<String>,
    pub memory_total_mib: u64,
    pub memory_used_mib: u64,
    pub memory_free_mib: u64,
    pub gpu_utilization_percent: Option<u32>,
    pub temperature_c: Option<u32>,
    pub power_watts: Option<f64>,
    pub power_limit_watts: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GpuSnapshot {
    pub available: bool,
    /// Why no GPU information is available.
    pub error: Option<String>,
    pub driver_version: Option<String>,
    pub cuda_driver_version: Option<String>,
    pub gpus: Vec<GpuInfo>,
}

pub struct GpuMonitor {
    nvml: Result<Nvml, String>,
}

impl Default for GpuMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl GpuMonitor {
    pub fn new() -> Self {
        let nvml = Nvml::init().map_err(|e| {
            tracing::info!(error = %e, "NVML unavailable; GPU monitoring disabled");
            e.to_string()
        });
        Self { nvml }
    }

    pub fn snapshot(&self) -> GpuSnapshot {
        let nvml = match &self.nvml {
            Ok(nvml) => nvml,
            Err(error) => {
                return GpuSnapshot {
                    available: false,
                    error: Some(error.clone()),
                    driver_version: None,
                    cuda_driver_version: None,
                    gpus: Vec::new(),
                };
            }
        };
        let count = nvml.device_count().unwrap_or(0);
        let gpus = (0..count)
            .filter_map(|index| read_gpu(nvml, index))
            .collect::<Vec<_>>();
        GpuSnapshot {
            available: !gpus.is_empty(),
            error: None,
            driver_version: nvml.sys_driver_version().ok(),
            cuda_driver_version: nvml
                .sys_cuda_driver_version()
                .ok()
                .map(|v| format!("{}.{}", v / 1000, (v % 1000) / 10)),
            gpus,
        }
    }

    /// GPU 0, the one workers use today (they set `CUDA_DEVICE_ORDER=PCI_BUS_ID`).
    pub fn primary(&self) -> Option<GpuInfo> {
        read_gpu(self.nvml.as_ref().ok()?, 0)
    }
}

fn read_gpu(nvml: &Nvml, index: u32) -> Option<GpuInfo> {
    let device = nvml.device_by_index(index).ok()?;
    let memory = device.memory_info().ok()?;
    Some(GpuInfo {
        index,
        name: device.name().ok()?,
        compute_capability: device
            .cuda_compute_capability()
            .ok()
            .map(|c| format!("{}.{}", c.major, c.minor)),
        memory_total_mib: memory.total / MIB,
        memory_used_mib: memory.used / MIB,
        memory_free_mib: memory.free / MIB,
        gpu_utilization_percent: device.utilization_rates().ok().map(|u| u.gpu),
        temperature_c: device.temperature(TemperatureSensor::Gpu).ok(),
        power_watts: device.power_usage().ok().map(|mw| f64::from(mw) / 1000.0),
        power_limit_watts: device
            .enforced_power_limit()
            .ok()
            .map(|mw| f64::from(mw) / 1000.0),
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct HostInfo {
    pub os: String,
    pub cpu: String,
    pub logical_cpus: usize,
    pub memory_total_mib: u64,
    pub memory_used_mib: u64,
    /// The volume holding the data directory.
    pub disk_total_mib: Option<u64>,
    pub disk_free_mib: Option<u64>,
}

pub fn host_info(data_dir: &Path) -> HostInfo {
    let mut info = HostInfo {
        os: sysinfo::System::long_os_version().unwrap_or_else(|_| std::env::consts::OS.into()),
        cpu: String::new(),
        logical_cpus: 0,
        memory_total_mib: 0,
        memory_used_mib: 0,
        disk_total_mib: None,
        disk_free_mib: None,
    };
    // A platform sysinfo cannot read leaves zeros rather than failing the request.
    if let Ok(mut system) = sysinfo::System::new() {
        system.refresh_memory();
        system.refresh_cpu_all();
        info.cpu = system
            .cpus()
            .first()
            .map(|c| c.brand().trim().to_string())
            .unwrap_or_default();
        info.logical_cpus = system.cpus().len();
        info.memory_total_mib = system.total_memory() / MIB;
        info.memory_used_mib = system.used_memory() / MIB;
    }
    if let Ok(disks) = sysinfo::Disks::new_with_refreshed_list()
        && let Some(disk) = disks
            .iter()
            .filter(|d| data_dir.starts_with(d.mount_point()))
            .max_by_key(|d| d.mount_point().as_os_str().len())
    {
        info.disk_total_mib = Some(disk.total_space() / MIB);
        info.disk_free_mib = Some(disk.available_space() / MIB);
    }
    info
}

#[derive(Debug, Clone, Serialize)]
pub struct ToolInfo {
    pub name: &'static str,
    pub path: Option<String>,
    pub version: Option<String>,
}

const TOOLS: &[(&str, &str)] = &[
    ("git", "--version"),
    ("cargo", "--version"),
    ("node", "--version"),
    ("uv", "--version"),
    ("python", "--version"),
    ("ffmpeg", "-version"),
    ("ffprobe", "-version"),
    ("nvidia-smi", "--version"),
    ("wsl", "--version"),
];

/// Runs each tool's version flag. Only fixed program names and arguments are used.
pub fn tool_report() -> Vec<ToolInfo> {
    TOOLS
        .iter()
        .map(|&(name, flag)| {
            let path = which::which(name).ok();
            let version = path.as_ref().and_then(|path| {
                let mut command = Command::new(path);
                command.arg(flag);
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;

                    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                    command.creation_flags(CREATE_NO_WINDOW);
                }
                let output = command.output().ok()?;
                output
                    .status
                    .success()
                    .then(|| first_line(&output.stdout))
                    .flatten()
            });
            ToolInfo {
                name,
                path: path.map(|p| p.display().to_string()),
                version,
            }
        })
        .collect()
}

/// `wsl.exe` writes UTF-16, so NULs are stripped before reading the line.
fn first_line(bytes: &[u8]) -> Option<String> {
    let cleaned: Vec<u8> = bytes.iter().copied().filter(|b| *b != 0).collect();
    String::from_utf8_lossy(&cleaned)
        .lines()
        .map(|l| l.trim_matches(|c: char| c.is_whitespace() || c == '\u{fffd}'))
        .find(|l| !l.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_never_panics_without_a_gpu() {
        let snapshot = GpuMonitor::new().snapshot();
        assert_eq!(snapshot.available, !snapshot.gpus.is_empty());
    }

    #[test]
    fn host_info_reports_memory() {
        assert!(host_info(Path::new(".")).memory_total_mib > 0);
    }

    #[test]
    fn first_line_handles_utf16_noise() {
        assert_eq!(
            first_line(b"\xff\xfeW\0S\0L\0\r\0\n\0").as_deref(),
            Some("WSL")
        );
        assert_eq!(first_line(b"\n"), None);
    }
}
