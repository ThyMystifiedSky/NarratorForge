//! The application core plus its HTTP API. The CLI and any desktop shell embed this crate;
//! nothing here depends on a UI framework.

pub mod alignment;
mod analysis;
mod api;
mod app;
mod cast_revision;
mod datasets;
mod error;
mod handlers;
mod library;
mod listening;
mod narrator_says;
pub mod narrators;
pub mod nodes;
mod production;
mod quality;
mod reference_search;
pub mod review;
mod security;
mod training;
pub mod word_check;

use std::sync::Arc;

use tokio::net::TcpListener;

pub use analysis::CharacterChange;
pub use app::{App, AppError, AppOptions, ProductionInput, ProviderStatus, SpeechInput};
pub use datasets::{BuildParams, TextSource};
pub use library::ImportParams;
pub use training::Checkpoint;

/// Serves the API and web UI until `shutdown` resolves, then stops background work.
pub async fn serve(
    app: Arc<App>,
    listener: TcpListener,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    let router = api::router(app.clone());
    let stopping = app.stop_token();
    let result = axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            shutdown.await;
            // Ends open event streams so connections can drain.
            stopping.cancel();
        })
        .await;
    app.shutdown().await;
    result
}

/// Where FFmpeg was found, including installs not yet on this process's `PATH`.
pub fn ffmpeg_location() -> Option<std::path::PathBuf> {
    nf_audio::Ffmpeg::locate()
        .ok()
        .map(|f| f.ffmpeg_path().to_path_buf())
}

/// Whether the Nano-vLLM environment, including its compiled extension, is installed.
pub fn nanovllm_ready(workers_dir: &std::path::Path) -> bool {
    use nf_providers::SpeechProvider;
    nf_providers::VoxCpm2Worker::nanovllm(workers_dir)
        .availability()
        .is_ok()
}

/// The router without a listener, for tests and embedding.
pub fn router(app: Arc<App>) -> axum::Router {
    api::router(app)
}
