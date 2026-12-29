//! `narratorforge`: headless server and command line.

mod bench;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, bail};
use clap::{Args, Parser, Subcommand};
use nf_core::speech::ReferenceAudio;
use nf_core::{AppConfig, ConfigOverrides, Job, JobId, JobKind, JobStatus};
use nf_server::{App, SpeechInput};

#[derive(Parser)]
#[command(
    name = "narratorforge",
    version,
    about = "Local-first AI audiobook studio"
)]
struct Cli {
    #[command(flatten)]
    paths: Paths,
    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
struct Paths {
    /// Database, artifacts and managed models.
    #[arg(long, global = true, env = "NARRATORFORGE_DATA_DIR")]
    data_dir: Option<PathBuf>,
    #[arg(long, global = true, env = "NARRATORFORGE_MODELS_DIR")]
    models_dir: Option<PathBuf>,
    #[arg(long, global = true, env = "NARRATORFORGE_WORKERS_DIR")]
    workers_dir: Option<PathBuf>,
    #[arg(long, global = true, env = "NARRATORFORGE_WEB_DIR")]
    web_dir: Option<PathBuf>,
    /// A folder the web UI may import from. Repeatable; adds to `library_roots` in config.toml.
    #[arg(long = "library-root", global = true)]
    library_roots: Vec<PathBuf>,
}

#[derive(Subcommand)]
enum Command {
    /// Run the API and web UI.
    Serve {
        /// Default 127.0.0.1:7878. Any other address requires NARRATORFORGE_API_TOKEN.
        #[arg(long, env = "NARRATORFORGE_BIND")]
        bind: Option<SocketAddr>,
        /// Open the web UI in the browser once it is listening.
        #[arg(long)]
        open: bool,
    },
    /// Lend this computer's GPU to a NarratorForge server elsewhere. Add the node in the
    /// server's Settings first and set NARRATORFORGE_NODE_TOKEN to the token it shows.
    Node {
        /// The server's address, such as http://tower.local:7878.
        #[arg(long, env = "NARRATORFORGE_HUB")]
        hub: String,
        /// How this computer introduces itself in the server's log.
        #[arg(long)]
        name: Option<String>,
    },
    /// Report GPU, tools, storage, model and worker status. Changes nothing.
    Doctor,
    /// Manage pinned models.
    #[command(subcommand)]
    Models(ModelsCommand),
    /// Add an audiobook (a file or a folder of tracks) or an ebook to the library.
    #[command(subcommand)]
    Import(ImportCommand),
    /// List the library, or correct a recording's details.
    #[command(subcommand)]
    Library(LibraryCommand),
    /// Transcribe a library recording (resumes where it stopped).
    Transcribe { recording: uuid::Uuid },
    /// Build and export training datasets.
    #[command(subcommand)]
    Dataset(DatasetCommand),
    /// Train a LoRA voice on an exported dataset. Uses the whole GPU.
    Train {
        dataset: uuid::Uuid,
        #[arg(long)]
        name: String,
        #[arg(long, default_value_t = 1000)]
        steps: u32,
        /// Steps between checkpoints.
        #[arg(long, default_value_t = 250)]
        save_interval: u32,
    },
    /// Continue a stopped training run from its last checkpoint.
    TrainResume { run: uuid::Uuid },
    /// Find who speaks each quote in an ebook, using the language model from Settings.
    Analyze {
        book: uuid::Uuid,
        /// Read the selected chapters again; corrections are kept.
        #[arg(long)]
        restart: bool,
        /// Chapter position, starting at zero. Repeat to select multiple chapters.
        #[arg(long = "chapter")]
        chapters: Vec<i64>,
        /// Choose the model first; saved to Settings.
        #[arg(long)]
        model: Option<String>,
    },
    /// Generate speech with VoxCPM2.
    Synth(SynthArgs),
    /// Measure load time, memory and generation speed.
    Bench(bench::BenchArgs),
}

#[derive(Subcommand)]
enum ImportCommand {
    Audio(ImportArgs),
    Book(ImportArgs),
}

#[derive(Args)]
struct ImportArgs {
    path: PathBuf,
    /// Copy into the NarratorForge library rather than referencing the original.
    #[arg(long)]
    copy: bool,
    #[arg(long)]
    title: Option<String>,
    /// Audiobooks only: used instead of whatever the tags say.
    #[arg(long)]
    narrator: Option<String>,
}

#[derive(Subcommand)]
enum LibraryCommand {
    /// Recordings and ebooks with their ids.
    List,
    /// Change a recording's narrator, author or linked ebook.
    Set {
        recording: uuid::Uuid,
        #[arg(long)]
        narrator: Option<String>,
        #[arg(long)]
        author: Option<String>,
        /// Id of the ebook this recording narrates.
        #[arg(long)]
        book: Option<uuid::Uuid>,
    },
}

#[derive(Subcommand)]
enum DatasetCommand {
    /// Cut samples from recordings of one narrator.
    Build {
        #[arg(long)]
        name: String,
        /// Take the text from the transcript instead of a linked ebook. Less accurate: use it
        /// only when the ebook is not available.
        #[arg(long)]
        from_transcript: bool,
        /// Exclude clips that overlap ebook quotes from the training split.
        #[arg(long, conflicts_with = "from_transcript")]
        narration_only: bool,
        /// Recording ids; see `library list`.
        #[arg(required = true)]
        recordings: Vec<uuid::Uuid>,
    },
    /// Write the included samples as FLAC clips with training manifests.
    Export { dataset: uuid::Uuid },
}

#[derive(Subcommand)]
enum ModelsCommand {
    Status,
    /// Download a pinned model unless a complete copy exists.
    Download {
        /// voxcpm2 (about 5 GB) or whisper-large-v3 (about 3 GB, checks generated speech).
        #[arg(default_value = "voxcpm2")]
        model: String,
    },
    /// Re-hash every file of a model.
    Verify {
        #[arg(default_value = "voxcpm2")]
        model: String,
    },
}

#[derive(Args)]
struct SynthArgs {
    #[arg(long)]
    text: String,
    /// Voice design, e.g. "an older man, warm and unhurried".
    #[arg(long)]
    voice: Option<String>,
    #[arg(long)]
    cfg: Option<f64>,
    #[arg(long)]
    steps: Option<u32>,
    #[arg(long)]
    seed: Option<u32>,
    /// voxcpm2-native (default) or voxcpm2-nanovllm.
    #[arg(long)]
    provider: Option<String>,
    /// Id of a training run whose voice to use.
    #[arg(long)]
    trained: Option<uuid::Uuid>,
    /// Which checkpoint of that run; the latest by default.
    #[arg(long, requires = "trained")]
    trained_step: Option<u32>,
    /// Do not transcribe the result to check its words.
    #[arg(long)]
    no_verify: bool,
    /// Reference recording whose voice to condition on.
    #[arg(long, requires = "i_have_consent")]
    reference: Option<PathBuf>,
    /// Exact words spoken in the reference recording.
    #[arg(long, requires = "reference")]
    transcript: Option<String>,
    /// Confirms you have the rights to the recording and the speaker's consent.
    #[arg(long)]
    i_have_consent: bool,
    /// Also copy the result here.
    #[arg(long)]
    out: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("NARRATORFORGE_LOG")
                .unwrap_or_else(|_| "info,sqlx=warn,tower_http=warn".into()),
        )
        .with_writer(std::io::stderr)
        .init();

    let overrides = |bind| ConfigOverrides {
        data_dir: cli.paths.data_dir.clone(),
        models_dir: cli.paths.models_dir.clone(),
        workers_dir: cli.paths.workers_dir.clone(),
        web_dir: cli.paths.web_dir.clone(),
        library_roots: cli.paths.library_roots.clone(),
        bind,
        // Environment only: command lines are visible to other processes.
        api_token: std::env::var("NARRATORFORGE_API_TOKEN").ok(),
    };

    match cli.command {
        Command::Serve { bind, open } => serve(AppConfig::load(overrides(bind))?, open).await,
        Command::Node { hub, name } => node(AppConfig::load(overrides(None))?, hub, name).await,
        Command::Doctor => doctor(AppConfig::load(overrides(None))?).await,
        Command::Models(command) => models(AppConfig::load(overrides(None))?, command).await,
        Command::Import(command) => import(AppConfig::load(overrides(None))?, command).await,
        Command::Transcribe { recording } => {
            let config = AppConfig::load(overrides(None))?;
            run_job(config, |app| async move {
                app.submit_transcription(recording).await
            })
            .await
        }
        Command::Library(command) => library(AppConfig::load(overrides(None))?, command).await,
        Command::Dataset(DatasetCommand::Build {
            name,
            from_transcript,
            narration_only,
            recordings,
        }) => {
            let config = AppConfig::load(overrides(None))?;
            let build = nf_server::BuildParams {
                name,
                recording_ids: recordings,
                options: Default::default(),
                narration_only,
                text_source: if from_transcript {
                    nf_server::TextSource::Transcript
                } else {
                    nf_server::TextSource::Ebook
                },
            };
            run_job(config, |app| async move { app.submit_dataset(build).await }).await
        }
        Command::Dataset(DatasetCommand::Export { dataset }) => {
            let config = AppConfig::load(overrides(None))?;
            run_job(
                config,
                |app| async move { app.submit_export(dataset).await },
            )
            .await
        }
        Command::Train {
            dataset,
            name,
            steps,
            save_interval,
        } => {
            let config = AppConfig::load(overrides(None))?;
            let training = nf_core::training::TrainingConfig {
                steps,
                save_interval,
                valid_interval: (steps / 4).clamp(10, 250),
                ..Default::default()
            };
            run_job(config, |app| async move {
                let (run, job) = app.submit_training(dataset, &name, training).await?;
                eprintln!("training run {}", run.id);
                Ok(job)
            })
            .await
        }
        Command::TrainResume { run } => {
            let config = AppConfig::load(overrides(None))?;
            run_job(config, |app| async move { app.resume_training(run).await }).await
        }
        Command::Analyze {
            book,
            restart,
            chapters,
            model,
        } => {
            let config = AppConfig::load(overrides(None))?;
            run_job(config, |app| async move {
                if let Some(model) = model {
                    let mut settings = app.db.runtime_settings().await?;
                    settings.llm_model = model;
                    app.db.save_runtime_settings(&settings).await?;
                }
                if chapters.is_empty() {
                    app.submit_analysis(book, restart).await
                } else {
                    app.submit_analysis_for_chapters(book, restart, Some(chapters))
                        .await
                }
            })
            .await
        }
        Command::Synth(args) => synth(AppConfig::load(overrides(None))?, args).await,
        Command::Bench(args) => bench::run(AppConfig::load(overrides(None))?, args).await,
    }
}

async fn start(config: AppConfig) -> anyhow::Result<Arc<App>> {
    App::start(config).await.context(
        "could not start NarratorForge (if a server is already running, use its web UI or stop it)",
    )
}

/// Asks the operating system to show `url`. The address is built here, never taken as input.
fn open_browser(url: &str) {
    let mut command = if cfg!(windows) {
        let mut command = std::process::Command::new("cmd");
        command.args(["/C", "start", "", url]);
        command
    } else {
        let opener = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        let mut command = std::process::Command::new(opener);
        command.arg(url);
        command
    };
    if let Err(error) = command.spawn() {
        tracing::warn!(%error, "could not open the browser; visit {url}");
    }
}

async fn serve(config: AppConfig, open: bool) -> anyhow::Result<()> {
    let bind = config.bind;
    let token = config.api_token.is_some();
    let listener = tokio::net::TcpListener::bind(bind)
        .await
        .with_context(|| format!("could not listen on {bind}"))?;
    let app = start(config).await?;
    tracing::info!("data directory: {}", app.config.data_dir.display());
    tracing::info!("listening on http://{}", listener.local_addr()?);
    if !bind.ip().is_loopback() {
        tracing::warn!("network access enabled; use a TLS reverse proxy outside a trusted LAN");
    }
    if token {
        tracing::info!("API token authentication is enabled");
    }
    if open {
        // The socket is already bound, so the browser's first request waits rather than fails.
        let port = listener.local_addr()?.port();
        open_browser(&format!("http://127.0.0.1:{port}"));
    }
    nf_server::serve(app, listener, async {
        stop_requested().await;
        tracing::info!("shutting down");
    })
    .await?;
    Ok(())
}

/// Ctrl+C, or SIGTERM where there is one: `docker stop` sends it, and should stop the server
/// as cleanly as Ctrl+C does.
async fn stop_requested() {
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(error) => {
                tracing::error!(%error, "cannot listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        result = tokio::signal::ctrl_c() => {
            if let Err(error) = result {
                tracing::error!(%error, "cannot listen for Ctrl+C");
                std::future::pending::<()>().await;
            }
        }
        () = terminate => {}
    }
}

/// Follows a job to completion, printing changes. Ctrl+C cancels the job.
async fn wait_for_job(app: &App, id: JobId) -> anyhow::Result<Job> {
    let mut last = String::new();
    let mut cancelling = false;
    loop {
        let job = app.db.job(id).await?;
        let line = format!(
            "{} {:>3.0}% {}",
            job.status,
            job.progress * 100.0,
            job.message.as_deref().unwrap_or("")
        );
        if line != last {
            eprintln!("{line}");
            last = line;
        }
        if job.status.is_terminal() {
            return Ok(job);
        }
        tokio::select! {
            () = tokio::time::sleep(Duration::from_millis(250)) => {}
            _ = tokio::signal::ctrl_c(), if !cancelling => {
                cancelling = true;
                eprintln!("cancelling...");
                app.scheduler.cancel(id).await?;
            }
        }
    }
}

fn require_success(job: Job) -> anyhow::Result<Job> {
    if job.status == JobStatus::Succeeded {
        Ok(job)
    } else {
        bail!(
            "job {}: {}",
            job.status,
            job.error.as_deref().unwrap_or("no details")
        )
    }
}

async fn doctor(config: AppConfig) -> anyhow::Result<()> {
    // Deliberately does not open the database, so it works while a server is running.
    let models =
        nf_models::ModelStore::new(config.models_dir.clone(), nf_models::default_hf_hub_dir());
    let python = config.workers_dir.join(if cfg!(windows) {
        "voxcpm/.venv/Scripts/python.exe"
    } else {
        "voxcpm/.venv/bin/python"
    });
    let data_dir = config.data_dir.clone();
    // The data directory may not exist yet; its volume is what matters.
    let volume = data_dir
        .ancestors()
        .find(|p| p.exists())
        .unwrap_or(&data_dir)
        .to_path_buf();
    let report = serde_json::json!({
        "gpu": nf_hardware::GpuMonitor::new().snapshot(),
        "host": nf_hardware::host_info(&volume),
        "tools": nf_hardware::tool_report(),
        "ffmpeg": nf_server::ffmpeg_location(),
        "library_roots": config.library_roots,
        "data_dir": data_dir,
        "workers_dir": config.workers_dir,
        "voxcpm_environment_installed": python.is_file(),
        "nanovllm_ready": nf_server::nanovllm_ready(&config.workers_dir),
        "web_ui_built": config.web_dir.join("index.html").is_file(),
        "transcription_environment_installed": config
            .workers_dir
            .join(if cfg!(windows) {
                "transcription/.venv/Scripts/python.exe"
            } else {
                "transcription/.venv/bin/python"
            })
            .is_file(),
        "models": nf_models::CATALOG.iter().map(|m| models.status(m)).collect::<Vec<_>>(),
    });
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

async fn models(config: AppConfig, command: ModelsCommand) -> anyhow::Result<()> {
    let (kind, model) = match command {
        ModelsCommand::Status => {
            let store =
                nf_models::ModelStore::new(config.models_dir, nf_models::default_hf_hub_dir());
            let statuses: Vec<_> = nf_models::CATALOG.iter().map(|m| store.status(m)).collect();
            println!("{}", serde_json::to_string_pretty(&statuses)?);
            return Ok(());
        }
        ModelsCommand::Download { model } => (JobKind::ModelDownload, model),
        ModelsCommand::Verify { model } => (JobKind::ModelVerify, model),
    };
    let app = start(config).await?;
    let outcome = async {
        let job = app.submit_model_job(kind, &model).await?;
        require_success(wait_for_job(&app, job.id).await?)
    }
    .await;
    app.shutdown().await;
    println!("{}", serde_json::to_string_pretty(&outcome?.result)?);
    Ok(())
}

async fn import(config: AppConfig, command: ImportCommand) -> anyhow::Result<()> {
    let (kind, args) = match command {
        ImportCommand::Audio(args) => (JobKind::AudioImport, args),
        ImportCommand::Book(args) => (JobKind::BookImport, args),
    };
    let params = nf_server::ImportParams {
        path: args.path,
        copy: args.copy,
        title: args.title,
        narrator: args.narrator,
        allowed_roots: None,
    };
    let app = start(config).await?;
    let outcome = async {
        let job = app.submit_import(kind, params, false).await?;
        require_success(wait_for_job(&app, job.id).await?)
    }
    .await;
    app.shutdown().await;
    println!("{}", serde_json::to_string_pretty(&outcome?.result)?);
    Ok(())
}

async fn library(config: AppConfig, command: LibraryCommand) -> anyhow::Result<()> {
    let app = start(config).await?;
    let outcome = async {
        match command {
            LibraryCommand::List => Ok(serde_json::json!({
                "recordings": app.db.recordings().await?,
                "books": app.db.books().await?,
                "datasets": app.db.datasets().await?,
            })),
            LibraryCommand::Set {
                recording,
                narrator,
                author,
                book,
            } => {
                if let Some(book) = book {
                    app.db.book(book).await?.context("no such ebook")?;
                    app.db.link_book(recording, Some(book)).await?;
                }
                app.set_credits(recording, narrator, author).await?;
                let found = app.db.recording(recording).await?;
                anyhow::Ok(serde_json::to_value(found.context("no such recording")?)?)
            }
        }
    }
    .await;
    app.shutdown().await;
    println!("{}", serde_json::to_string_pretty(&outcome?)?);
    Ok(())
}

/// Submits one job, follows it, and prints its result.
async fn node(config: AppConfig, hub: String, name: Option<String>) -> anyhow::Result<()> {
    // Environment only: command lines are visible to other processes.
    let token = std::env::var("NARRATORFORGE_NODE_TOKEN").context(
        "set NARRATORFORGE_NODE_TOKEN to the token the server showed when this node was added",
    )?;
    let name = name
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .or_else(|| std::env::var("HOSTNAME").ok())
        .unwrap_or_else(|| "GPU node".into());
    let options = nf_node::NodeOptions {
        hub,
        token,
        name,
        workers_dir: config.workers_dir.clone(),
        models_dir: config.models_dir.clone(),
        hf_hub_dir: nf_models::default_hf_hub_dir(),
        work_dir: config.data_dir.join("node"),
        command: None,
        model_dir: None,
        ignore_gpu: false,
    };
    let stop = tokio_util::sync::CancellationToken::new();
    let stopping = stop.clone();
    tokio::spawn(async move {
        stop_requested().await;
        stopping.cancel();
    });
    let (sender, mut status) = tokio::sync::watch::channel(nf_node::NodeStatus::Connecting);
    tokio::spawn(async move {
        while status.changed().await.is_ok() {
            let now = status.borrow_and_update().clone();
            match now {
                nf_node::NodeStatus::Connected { name } => {
                    eprintln!("Lending this GPU to the server as {name}. Ctrl+C stops.");
                }
                nf_node::NodeStatus::Retrying { error } => {
                    eprintln!("Not connected ({error}); trying again.");
                }
                _ => {}
            }
        }
    });
    nf_node::run(options, stop, sender).await
}

async fn run_job<F, Fut>(config: AppConfig, submit: F) -> anyhow::Result<()>
where
    F: FnOnce(Arc<App>) -> Fut,
    Fut: Future<Output = Result<Job, nf_server::AppError>>,
{
    let app = start(config).await?;
    let outcome = async {
        let job = submit(app.clone()).await?;
        require_success(wait_for_job(&app, job.id).await?)
    }
    .await;
    app.shutdown().await;
    println!("{}", serde_json::to_string_pretty(&outcome?.result)?);
    Ok(())
}

async fn synth(config: AppConfig, args: SynthArgs) -> anyhow::Result<()> {
    let reference = match args.reference {
        Some(path) => Some(ReferenceAudio {
            path: std::path::absolute(&path)?,
            transcript: args.transcript,
            consent_confirmed: args.i_have_consent,
        }),
        None => None,
    };
    let input = SpeechInput {
        text: args.text,
        voice_description: args.voice,
        cfg_value: args.cfg,
        inference_timesteps: args.steps,
        seed: args.seed,
        provider: args.provider,
        voice_run: args.trained,
        voice_step: args.trained_step,
        verify: args.no_verify.then_some(false),
    };
    let app = start(config).await?;
    let outcome = async {
        let job = app.submit_speech(input, reference).await?;
        let job = require_success(wait_for_job(&app, job.id).await?)?;
        let id = job
            .result
            .as_ref()
            .and_then(|r| r["generation_id"].as_str())
            .and_then(|id| id.parse().ok())
            .context("the job did not report a generation")?;
        let generation = app
            .db
            .generation(id)
            .await?
            .context("generation record is missing")?;
        let path = app.config.artifacts_dir().join(&generation.audio_path);
        if let Some(out) = &args.out {
            std::fs::copy(&path, out).with_context(|| format!("copying to {}", out.display()))?;
        }
        anyhow::Ok((path, generation))
    }
    .await;
    app.shutdown().await;
    let (path, generation) = outcome?;
    println!("{}", serde_json::to_string_pretty(&generation)?);
    if let Some(verification) = &generation.verification {
        let status = verification["status"].as_str().unwrap_or("unknown");
        println!("words: {status}");
    }
    println!("audio: {}", path.display());
    Ok(())
}
