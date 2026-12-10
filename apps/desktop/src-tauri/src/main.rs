// No console window behind the app in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! NarratorForge desktop: one window onto NarratorForge, either running inside this process
//! or on a server elsewhere. The application itself is `nf_server`, unchanged; this shell
//! adds a window, a notification-area icon, native folder picking and notifications. It can
//! also lend this computer's GPU to a server elsewhere, as a GPU node (`nf_node`).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use nf_core::{AppConfig, ConfigOverrides, Event, Job, JobKind, JobStatus};
use nf_node::{NodeOptions, NodeStatus};
use nf_server::App;
use serde::{Deserialize, Serialize};
use tauri::async_runtime::JoinHandle;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, RunEvent, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_window_state::{StateFlags, WindowExt};
use tokio::sync::{oneshot, watch};
use tokio_util::sync::CancellationToken;

const MAIN: &str = "main";
const CHOOSER: &str = "chooser";

/// Kept in the app's configuration folder.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Settings {
    /// The server to open; `None` runs NarratorForge on this computer.
    server: Option<String>,
    /// A server this computer lends its GPU to.
    #[serde(default)]
    lend: Option<Lending>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Lending {
    hub: String,
    /// The node token the server showed when this computer was added.
    token: String,
}

/// This computer working as a GPU node.
struct Lender {
    hub: String,
    stop: CancellationToken,
    status: watch::Receiver<NodeStatus>,
}

#[derive(Debug, Clone, Serialize)]
struct LendingView {
    hub: String,
    status: NodeStatus,
}

/// What the start page shows while the window has nothing else to show.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Status {
    Starting {
        message: String,
    },
    Ready {
        url: String,
    },
    Failed {
        message: String,
        server: Option<String>,
    },
}

/// NarratorForge running inside this process.
struct Embedded {
    app: Arc<App>,
    stop: oneshot::Sender<()>,
    server: JoinHandle<()>,
}

struct Shell {
    status: Mutex<Status>,
    embedded: Mutex<Option<Embedded>>,
    /// Set once the embedded server has shut down, so the process may end.
    stopped: AtomicBool,
    told_about_tray: AtomicBool,
    lender: Mutex<Option<Lender>>,
}

impl Shell {
    fn set(&self, status: Status) {
        *self.status.lock().unwrap_or_else(PoisonError::into_inner) = status;
    }

    fn app(&self) -> Option<Arc<App>> {
        self.embedded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|e| e.app.clone())
    }

    fn lending(&self) -> bool {
        self.lender
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    /// Starts lending this GPU, replacing any earlier link.
    fn lend(&self, lending: &Lending) -> Result<(), String> {
        let config = AppConfig::load(overrides()?).map_err(|e| e.to_string())?;
        let options = NodeOptions {
            hub: lending.hub.clone(),
            token: lending.token.clone(),
            name: std::env::var("COMPUTERNAME")
                .or_else(|_| std::env::var("HOSTNAME"))
                .unwrap_or_else(|_| "NarratorForge desktop".into()),
            workers_dir: config.workers_dir.clone(),
            models_dir: config.models_dir.clone(),
            hf_hub_dir: nf_models::default_hf_hub_dir(),
            work_dir: config.data_dir.join("node"),
            command: None,
            model_dir: None,
            ignore_gpu: false,
        };
        let stop = CancellationToken::new();
        let (sender, status) = watch::channel(NodeStatus::Connecting);
        let running = stop.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(error) = nf_node::run(options, running, sender).await {
                tracing::warn!(%error, "stopped lending this GPU");
            }
        });
        let previous = self
            .lender
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(Lender {
                hub: lending.hub.clone(),
                stop,
                status,
            });
        if let Some(previous) = previous {
            previous.stop.cancel();
        }
        Ok(())
    }

    fn stop_lending(&self) {
        let lender = self
            .lender
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(lender) = lender {
            lender.stop.cancel();
        }
    }

    /// Stops the embedded server the way Ctrl+C stops `narratorforge serve`: running work is
    /// recorded as interrupted and can be resumed.
    async fn stop_embedded(&self) {
        let embedded = self
            .embedded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(embedded) = embedded {
            let _ = embedded.stop.send(());
            if let Err(error) = embedded.server.await {
                tracing::error!(%error, "the server task ended abnormally");
            }
        }
        self.stopped.store(true, Ordering::SeqCst);
    }
}

fn settings_path(handle: &AppHandle) -> Option<PathBuf> {
    handle
        .path()
        .app_config_dir()
        .ok()
        .map(|dir| dir.join("desktop.json"))
}

fn load_settings(handle: &AppHandle) -> Settings {
    settings_path(handle)
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save_settings(handle: &AppHandle, settings: &Settings) -> Result<(), String> {
    let path = settings_path(handle).ok_or("no configuration folder")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| e.to_string())
}

/// Accepts `host:port` or a full `http(s)://` address and returns it without a trailing slash.
fn server_address(input: &str) -> Result<String, String> {
    let trimmed = input.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("enter the server's address".into());
    }
    let full = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let url: tauri::Url = full
        .parse()
        .map_err(|_| format!("{trimmed} is not an address"))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err("use an http:// or https:// address".into());
    }
    Ok(full)
}

/// Whether a NarratorForge server answers at `base`.
async fn answers(base: &str) -> bool {
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
    else {
        return false;
    };
    let Ok(response) = client.get(format!("{base}/api/health")).send().await else {
        return false;
    };
    let Ok(body) = response.json::<serde_json::Value>().await else {
        return false;
    };
    body["status"] == "ok" && body["version"].is_string()
}

/// The same environment variables `narratorforge serve` reads.
fn overrides() -> Result<ConfigOverrides, String> {
    let path = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let bind = match std::env::var("NARRATORFORGE_BIND") {
        Ok(text) if !text.is_empty() => Some(
            text.parse()
                .map_err(|_| format!("NARRATORFORGE_BIND is not an address: {text}"))?,
        ),
        _ => None,
    };
    Ok(ConfigOverrides {
        data_dir: path("NARRATORFORGE_DATA_DIR"),
        models_dir: path("NARRATORFORGE_MODELS_DIR"),
        workers_dir: path("NARRATORFORGE_WORKERS_DIR"),
        web_dir: path("NARRATORFORGE_WEB_DIR"),
        bind,
        api_token: std::env::var("NARRATORFORGE_API_TOKEN").ok(),
        library_roots: Vec::new(),
    })
}

/// Opens NarratorForge on this computer: the one already running if there is one (started
/// with `Start NarratorForge.cmd`, which owns the data folder), otherwise one in this process.
async fn run_here(handle: &AppHandle, shell: &Shell) -> Result<String, String> {
    let config = AppConfig::load(overrides()?).map_err(|e| e.to_string())?;
    let url = format!("http://127.0.0.1:{}", config.bind.port());
    if answers(&url).await {
        tracing::info!("using the NarratorForge already running at {url}");
        return Ok(url);
    }
    shell.set(Status::Starting {
        message: "Starting NarratorForge".into(),
    });
    let bind = config.bind;
    let listener = tokio::net::TcpListener::bind(bind)
        .await
        .map_err(|e| format!("could not listen on {bind}: {e}"))?;
    let app = App::start(config).await.map_err(|e| e.to_string())?;
    tracing::info!(data = %app.config.data_dir.display(), "started on {url}");
    let (stop, stopped) = oneshot::channel();
    let serving = app.clone();
    let server = tauri::async_runtime::spawn(async move {
        let shutdown = async {
            let _ = stopped.await;
        };
        if let Err(error) = nf_server::serve(serving, listener, shutdown).await {
            tracing::error!(%error, "the server stopped with an error");
        }
    });
    announce_jobs(handle.clone(), &app);
    *shell
        .embedded
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = Some(Embedded { app, stop, server });
    Ok(url)
}

async fn open(handle: AppHandle) {
    let shell = handle.state::<Shell>();
    let status = match load_settings(&handle).server {
        Some(server) => {
            shell.set(Status::Starting {
                message: format!("Connecting to {server}"),
            });
            if answers(&server).await {
                Status::Ready { url: server }
            } else {
                Status::Failed {
                    message: format!("NarratorForge did not answer at {server}."),
                    server: Some(server),
                }
            }
        }
        None => match run_here(&handle, &shell).await {
            Ok(url) => Status::Ready { url },
            Err(message) => Status::Failed {
                message,
                server: None,
            },
        },
    };
    shell.set(status);
}

/// Long work that ends while nobody is looking deserves a notification.
fn announcement(job: &Job) -> Option<(String, String)> {
    let what = match job.kind {
        JobKind::ProductionRender => "Audiobook generation",
        JobKind::ProductionExport => "Audiobook export",
        JobKind::LoraTraining => "Voice training",
        JobKind::DatasetBuild => "Dataset build",
        JobKind::DatasetExport => "Dataset export",
        JobKind::RecordingTranscribe => "Transcription",
        _ => return None,
    };
    match job.status {
        JobStatus::Succeeded => Some((format!("{what} finished"), String::new())),
        JobStatus::Failed => Some((
            format!("{what} failed"),
            job.error.clone().unwrap_or_default(),
        )),
        _ => None,
    }
}

fn announce_jobs(handle: AppHandle, app: &App) {
    let mut events = app.events.subscribe();
    tauri::async_runtime::spawn(async move {
        loop {
            match events.recv().await {
                Ok(Event::Job { job }) => {
                    if let Some((title, body)) = announcement(&job) {
                        notify(&handle, &title, &body);
                    }
                }
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
}

fn notify(handle: &AppHandle, title: &str, body: &str) {
    let mut notification = handle.notification().builder().title(title);
    if !body.is_empty() {
        notification = notification.body(body);
    }
    if let Err(error) = notification.show() {
        tracing::warn!(%error, "could not show a notification");
    }
}

/// Jobs queued or running in the embedded server; a server elsewhere keeps its own.
fn busy(shell: &Shell) -> i64 {
    let Some(app) = shell.app() else { return 0 };
    tauri::async_runtime::block_on(async move {
        let mut total = 0;
        for status in [JobStatus::Queued, JobStatus::Running] {
            total += app.db.count_jobs(status).await.unwrap_or(0);
        }
        total
    })
}

fn show_main(handle: &AppHandle) {
    if let Some(window) = handle.get_webview_window(MAIN) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn open_chooser(handle: &AppHandle) {
    if let Some(window) = handle.get_webview_window(CHOOSER) {
        let _ = window.set_focus();
        return;
    }
    let built =
        WebviewWindowBuilder::new(handle, CHOOSER, WebviewUrl::App("index.html?choose".into()))
            .title("Choose where NarratorForge runs")
            .inner_size(540.0, 760.0)
            .resizable(false)
            .build();
    if let Err(error) = built {
        tracing::error!(%error, "could not open the server chooser");
    }
}

fn quit(handle: &AppHandle) {
    let jobs = busy(&handle.state::<Shell>());
    if jobs == 0 {
        handle.exit(0);
        return;
    }
    let exit = handle.clone();
    handle
        .dialog()
        .message(format!(
            "{jobs} job(s) are queued or running. Quitting stops them: audiobook generation and \
             training can be resumed later from where they stopped."
        ))
        .title("Quit NarratorForge?")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Quit".into(),
            "Keep working".into(),
        ))
        .show(move |confirmed| {
            if confirmed {
                exit.exit(0);
            }
        });
}

/// Saves the choice and starts again with it, after stopping NarratorForge cleanly.
async fn switch(handle: AppHandle, server: Option<String>) -> Result<(), String> {
    let mut settings = load_settings(&handle);
    settings.server = server;
    save_settings(&handle, &settings)?;
    handle.state::<Shell>().stop_embedded().await;
    handle.restart();
}

#[tauri::command]
fn status(shell: State<'_, Shell>) -> Status {
    shell
        .status
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

#[tauri::command]
async fn connect(handle: AppHandle, server: String) -> Result<(), String> {
    let server = server_address(&server)?;
    if !answers(&server).await {
        return Err(format!(
            "NarratorForge did not answer at {server}. Check the address and that the server is running."
        ));
    }
    switch(handle, Some(server)).await
}

#[tauri::command]
async fn use_this_computer(handle: AppHandle) -> Result<(), String> {
    switch(handle, None).await
}

#[tauri::command]
fn lending(shell: State<'_, Shell>) -> Option<LendingView> {
    let lender = shell.lender.lock().unwrap_or_else(PoisonError::into_inner);
    lender.as_ref().map(|l| LendingView {
        hub: l.hub.clone(),
        status: l.status.borrow().clone(),
    })
}

#[tauri::command]
async fn lend(handle: AppHandle, hub: String, token: String) -> Result<(), String> {
    let hub = server_address(&hub)?;
    let token = token.trim().to_string();
    if !token.starts_with("nfn_") {
        return Err(
            "paste the node token the server showed when you added this computer under GPU nodes"
                .into(),
        );
    }
    if !answers(&hub).await {
        return Err(format!("NarratorForge did not answer at {hub}."));
    }
    let lending = Lending { hub, token };
    handle.state::<Shell>().lend(&lending)?;
    let mut settings = load_settings(&handle);
    settings.lend = Some(lending);
    save_settings(&handle, &settings)
}

#[tauri::command]
fn stop_lending(handle: AppHandle) -> Result<(), String> {
    handle.state::<Shell>().stop_lending();
    let mut settings = load_settings(&handle);
    settings.lend = None;
    save_settings(&handle, &settings)
}

/// A native folder dialog, for adding library folders on this computer.
#[tauri::command]
async fn pick_folder(handle: AppHandle) -> Option<String> {
    let (sender, receiver) = oneshot::channel();
    handle.dialog().file().pick_folder(move |folder| {
        let _ = sender.send(folder);
    });
    let folder = receiver.await.ok().flatten()?;
    folder.into_path().ok().map(|p| p.display().to_string())
}

fn start_logging(handle: &AppHandle) {
    let Ok(dir) = handle.path().app_log_dir() else {
        return;
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let Ok(file) = std::fs::File::create(dir.join("desktop.log")) else {
        return;
    };
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .with_ansi(false)
        .with_writer(Mutex::new(file))
        .try_init();
}

fn tray(app: &tauri::App) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open NarratorForge", true, None::<&str>)?;
    let choose = MenuItem::with_id(
        app,
        "choose",
        "Choose where it runs or lend this GPU…",
        true,
        None::<&str>,
    )?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &choose, &separator, &quit_item])?;
    let mut builder = TrayIconBuilder::with_id("tray")
        .tooltip("NarratorForge")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|handle, event| match event.id().as_ref() {
            "open" => show_main(handle),
            "choose" => open_chooser(handle),
            "quit" => quit(handle),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|handle, _, _| show_main(handle)))
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .manage(Shell {
            status: Mutex::new(Status::Starting {
                message: "Starting".into(),
            }),
            embedded: Mutex::new(None),
            stopped: AtomicBool::new(false),
            told_about_tray: AtomicBool::new(false),
            lender: Mutex::new(None),
        })
        .invoke_handler(tauri::generate_handler![
            status,
            connect,
            use_this_computer,
            pick_folder,
            lending,
            lend,
            stop_lending
        ])
        .setup(|app| {
            start_logging(app.handle());
            tray(app)?;
            if let Some(lending) = load_settings(app.handle()).lend {
                let shell = app.state::<Shell>();
                if let Err(error) = shell.lend(&lending) {
                    tracing::warn!(%error, "could not resume lending this GPU");
                }
            }
            let window = WebviewWindowBuilder::new(app, MAIN, WebviewUrl::App("index.html".into()))
                .title("NarratorForge")
                .inner_size(1280.0, 860.0)
                .min_inner_size(720.0, 480.0)
                .build()?;
            let _ = window.restore_state(StateFlags::all());
            tauri::async_runtime::spawn(open(app.handle().clone()));
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != MAIN {
                return;
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                let handle = window.app_handle();
                let shell = handle.state::<Shell>();
                // Work in progress, and lending, keep going; the window comes back from the
                // tray icon.
                if shell.lending() || busy(&shell) > 0 {
                    api.prevent_close();
                    let _ = window.hide();
                    if !shell.told_about_tray.swap(true, Ordering::SeqCst) {
                        notify(
                            handle,
                            "NarratorForge is still working",
                            "It keeps going from the notification area. Quit from its icon when you are done.",
                        );
                    }
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("NarratorForge could not open its window");

    app.run(|handle, event| {
        if let RunEvent::ExitRequested { api, .. } = event {
            let shell = handle.state::<Shell>();
            if shell.stopped.load(Ordering::SeqCst) || shell.app().is_none() {
                return;
            }
            // Stop the server cleanly first, then exit for real.
            api.prevent_exit();
            let handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                handle.state::<Shell>().stop_embedded().await;
                handle.exit(0);
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_get_a_scheme_and_lose_trailing_slashes() {
        assert_eq!(
            server_address(" tower.local:7878/ ").as_deref(),
            Ok("http://tower.local:7878")
        );
        assert_eq!(
            server_address("https://nf.example").as_deref(),
            Ok("https://nf.example")
        );
        assert!(server_address("").is_err());
        assert!(server_address("ftp://tower.local").is_err());
    }

    #[test]
    fn only_long_work_is_announced() {
        let mut job: Job = serde_json::from_value(serde_json::json!({
            "id": "01a25656-ee0d-7006-b9f5-5b893e58cbe1",
            "kind": "production_export",
            "status": "succeeded",
            "priority": 0,
            "params": {},
            "result": null,
            "error": null,
            "progress": 1.0,
            "message": null,
            "attempts": 1,
            "max_attempts": 1,
            "cancel_requested": false,
            "created_at": 0,
            "started_at": null,
            "finished_at": null
        }))
        .expect("a valid job");
        assert_eq!(
            announcement(&job).map(|(title, _)| title).as_deref(),
            Some("Audiobook export finished")
        );
        job.status = JobStatus::Running;
        assert!(announcement(&job).is_none());
        job.kind = JobKind::SpeechSynthesis;
        job.status = JobStatus::Failed;
        assert!(announcement(&job).is_none());
    }
}
