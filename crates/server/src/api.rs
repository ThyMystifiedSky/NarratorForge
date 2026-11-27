//! REST API and server-sent events. Documented in `docs/architecture/api.md`.

use std::convert::Infallible;
use std::path::{Component, Path as FsPath};
use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, FromRequest, Path, Query, Request, State};
use axum::http::StatusCode;
use axum::middleware::from_fn_with_state;
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::{Stream, StreamExt};
use nf_core::{JobKind, JobStatus, RuntimeSettings};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio_stream::wrappers::BroadcastStream;
use tower::ServiceExt;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;
use uuid::Uuid;

use crate::app::{App, SpeechInput};
use crate::error::ApiError;
use crate::security::{Guard, check_origin, create_session, require_auth};

type Shared = State<Arc<App>>;
type ApiResult<T> = Result<Json<T>, ApiError>;

/// `Json` whose rejections use the API's error shape.
struct Body<T>(T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for Body<T> {
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Json::<T>::from_request(request, state).await {
            Ok(Json(value)) => Ok(Body(value)),
            Err(rejection) => Err(ApiError::new(
                rejection.status(),
                "invalid_request",
                rejection.body_text(),
            )),
        }
    }
}

pub fn router(app: Arc<App>) -> Router {
    let guard = Guard::new(&app.config);
    let protected = Router::new()
        .route("/dashboard", get(dashboard))
        .route("/system", get(system))
        .route("/gpus", get(gpus))
        .route("/jobs", get(list_jobs))
        .route("/jobs/{id}", get(get_job))
        .route("/jobs/{id}/cancel", post(cancel_job))
        .route("/jobs/{id}/retry", post(retry_job))
        .route("/models", get(list_models))
        .route("/models/{id}/download", post(download_model))
        .route("/models/{id}/verify", post(verify_model))
        .route("/providers", get(list_providers))
        .route("/providers/unload", post(unload_providers))
        .route("/speech", post(create_speech))
        .route("/generations", get(list_generations))
        .route("/generations/{id}/audio", get(generation_audio))
        .route("/settings", get(get_settings).put(put_settings))
        .route("/events", get(events))
        .route_layer(from_fn_with_state(guard.clone(), require_auth))
        .with_state(app.clone());

    let api = Router::new()
        .route("/health", get(health))
        .route("/session", post(create_session).with_state(guard.clone()))
        .merge(protected)
        .fallback(|| async { ApiError::not_found() });

    let web = &app.config.web_dir;
    let router = Router::new().nest("/api", api);
    let router = if web.join("index.html").is_file() {
        router.fallback_service(ServeDir::new(web).fallback(ServeFile::new(web.join("index.html"))))
    } else {
        router.fallback(|| async {
            (
                StatusCode::NOT_FOUND,
                "The web UI is not built. Run `npm ci && npm run build` in apps/web.",
            )
        })
    };
    router
        .layer(DefaultBodyLimit::max(64 * 1024))
        .layer(from_fn_with_state(guard, check_origin))
        .layer(TraceLayer::new_for_http())
}

async fn health() -> Json<Value> {
    Json(json!({ "status": "ok", "version": env!("CARGO_PKG_VERSION") }))
}

async fn dashboard(State(app): Shared) -> ApiResult<Value> {
    let mut counts = serde_json::Map::new();
    for status in JobStatus::ALL {
        counts.insert(status.to_string(), app.db.count_jobs(*status).await?.into());
    }
    Ok(Json(json!({
        "generations": app.db.generation_stats().await?,
        "job_counts": counts,
        "recent_jobs": app.db.recent_jobs(8).await?,
        "models": model_statuses(&app),
        "providers": app.provider_statuses(),
    })))
}

async fn system(State(app): Shared) -> ApiResult<Value> {
    let data_dir = app.config.data_dir.clone();
    // Runs external tools, so it must not block the async workers.
    let (host, tools) = tokio::task::spawn_blocking(move || {
        (
            nf_hardware::host_info(&data_dir),
            nf_hardware::tool_report(),
        )
    })
    .await
    .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", e.to_string()))?;
    Ok(Json(json!({
        "host": host,
        "tools": tools,
        "data_dir": app.config.data_dir,
        "models_dir": app.config.models_dir,
    })))
}

async fn gpus(State(app): Shared) -> Json<nf_hardware::GpuSnapshot> {
    Json(app.hardware.snapshot())
}

#[derive(Deserialize)]
struct Page {
    limit: Option<u32>,
}

impl Page {
    fn limit(&self) -> u32 {
        self.limit.unwrap_or(50).clamp(1, 500)
    }
}

async fn list_jobs(State(app): Shared, Query(page): Query<Page>) -> ApiResult<Value> {
    Ok(Json(
        json!({ "jobs": app.db.recent_jobs(page.limit()).await? }),
    ))
}

async fn get_job(State(app): Shared, Path(id): Path<Uuid>) -> ApiResult<Value> {
    Ok(Json(json!({
        "job": app.db.job(id).await?,
        "history": app.db.job_history(id).await?,
    })))
}

async fn cancel_job(State(app): Shared, Path(id): Path<Uuid>) -> ApiResult<nf_core::Job> {
    Ok(Json(app.scheduler.cancel(id).await?))
}

async fn retry_job(State(app): Shared, Path(id): Path<Uuid>) -> ApiResult<nf_core::Job> {
    Ok(Json(app.scheduler.retry(id).await?))
}

fn model_statuses(app: &App) -> Vec<nf_models::ModelStatus> {
    app.model_specs()
        .iter()
        .map(|spec| app.models.status(spec))
        .collect()
}

async fn list_models(State(app): Shared) -> Json<Value> {
    Json(json!({ "models": model_statuses(&app) }))
}

async fn model_job(
    app: Arc<App>,
    kind: JobKind,
    id: &str,
) -> Result<(StatusCode, Json<nf_core::Job>), ApiError> {
    Ok((
        StatusCode::ACCEPTED,
        Json(app.submit_model_job(kind, id).await?),
    ))
}

async fn download_model(State(app): Shared, Path(id): Path<String>) -> impl IntoResponse {
    model_job(app, JobKind::ModelDownload, &id).await
}

async fn verify_model(State(app): Shared, Path(id): Path<String>) -> impl IntoResponse {
    model_job(app, JobKind::ModelVerify, &id).await
}

async fn list_providers(State(app): Shared) -> Json<Value> {
    Json(json!({
        "providers": app.provider_statuses(),
        "transcriber": app.transcriber_status(),
    }))
}

async fn unload_providers(State(app): Shared) -> Result<Json<Value>, ApiError> {
    if app.scheduler.is_gpu_busy() {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "busy",
            "a GPU job is running; cancel it or wait for it to finish",
        ));
    }
    app.unload_providers().await;
    Ok(Json(json!({ "ok": true })))
}

async fn create_speech(
    State(app): Shared,
    Body(input): Body<SpeechInput>,
) -> Result<(StatusCode, Json<nf_core::Job>), ApiError> {
    // Reference audio is not accepted over HTTP until there is a validated upload path.
    Ok((
        StatusCode::ACCEPTED,
        Json(app.submit_speech(input, None).await?),
    ))
}

async fn list_generations(State(app): Shared, Query(page): Query<Page>) -> ApiResult<Value> {
    Ok(Json(
        json!({ "generations": app.db.recent_generations(page.limit()).await? }),
    ))
}

async fn generation_audio(
    State(app): Shared,
    Path(id): Path<Uuid>,
    request: Request,
) -> Result<Response, ApiError> {
    let generation = app
        .db
        .generation(id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let relative = FsPath::new(&generation.audio_path);
    if !relative
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(ApiError::not_found());
    }
    let path = app.config.artifacts_dir().join(relative);
    // ServeFile handles Range requests, which audio seeking relies on.
    match ServeFile::new(path).oneshot(request).await {
        Ok(response) => Ok(response.into_response()),
        Err(never) => match never {},
    }
}

async fn get_settings(State(app): Shared) -> ApiResult<RuntimeSettings> {
    Ok(Json(app.db.runtime_settings().await?))
}

async fn put_settings(
    State(app): Shared,
    Body(settings): Body<RuntimeSettings>,
) -> ApiResult<RuntimeSettings> {
    settings.validate().map_err(|message| {
        ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request", message)
    })?;
    app.db.save_runtime_settings(&settings).await?;
    Ok(Json(settings))
}

async fn events(State(app): Shared) -> Sse<impl Stream<Item = Result<SseEvent, Infallible>>> {
    let stream = BroadcastStream::new(app.events.subscribe())
        .map(|event| {
            Ok(match event {
                Ok(event) => SseEvent::default()
                    .json_data(&event)
                    .unwrap_or_else(|_| SseEvent::default().event("resync").data("{}")),
                // The client fell behind and should reload its data.
                Err(_) => SseEvent::default().event("resync").data("{}"),
            })
        })
        .take_until(app.stop_token().cancelled_owned());
    Sse::new(stream).keep_alive(KeepAlive::default())
}
