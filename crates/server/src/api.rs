//! REST API and server-sent events. Documented in `docs/architecture/api.md`.

use std::convert::Infallible;
use std::path::{Component, Path as FsPath};
use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, FromRequest, Path, Query, Request, State};
use axum::http::StatusCode;
use axum::middleware::from_fn_with_state;
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use futures_util::{Stream, StreamExt};
use nf_core::{JobKind, JobStatus, RuntimeSettings};
use nf_database::SampleFilter;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio_stream::wrappers::BroadcastStream;
use tower::ServiceExt;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;
use uuid::Uuid;

use crate::analysis::CharacterChange;
use crate::app::production_settings;
use crate::app::{App, SpeechInput};
use crate::datasets::BuildParams;
use crate::error::ApiError;
use crate::library::{self, ImportParams};
use crate::nodes;
use crate::production;
use crate::security::{Guard, check_origin, create_session, require_auth};

type Shared = State<Arc<App>>;
type ApiResult<T> = Result<Json<T>, ApiError>;

/// `Json` whose rejections use the API's error shape.
pub(crate) struct Body<T>(pub(crate) T);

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
        .route("/jobs/{id}/pause", post(pause_job))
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
        .route(
            "/library/roots",
            get(library_roots)
                .merge(post(add_library_root))
                .merge(delete(remove_library_root)),
        )
        .route("/library/folders", get(library_folders))
        .route("/library/browse", get(library_browse))
        .route("/library/import", post(library_import))
        .route("/library/recordings", get(list_recordings))
        .route(
            "/library/recordings/{id}",
            get(get_recording)
                .merge(delete(delete_recording))
                .merge(patch(update_recording)),
        )
        .route("/library/recordings/{id}/book", put(link_book))
        .route(
            "/library/recordings/{id}/transcribe",
            post(transcribe_recording),
        )
        .route(
            "/productions",
            get(list_productions).post(create_production),
        )
        .route(
            "/productions/{id}",
            get(get_production).merge(delete(delete_production)),
        )
        .route("/productions/{id}/render", post(render_production))
        .route("/productions/{id}/cast-revision", post(revise_cast))
        .route("/productions/{id}/pause", post(pause_production))
        .route("/productions/{id}/voices", post(design_voices))
        .route("/productions/{id}/voices/{key}/redo", post(redo_voice))
        .route("/productions/{id}/voices/{key}/audio", get(voice_audio))
        .route("/productions/{id}/export", post(export_production))
        .route("/productions/{id}/segments", get(list_segments))
        .route("/productions/{id}/segments/{segment}", patch(redo_segment))
        .route(
            "/productions/{id}/segments/{segment}/keep",
            post(keep_segment),
        )
        .route("/productions/{id}/review", get(production_review))
        .route("/productions/{id}/fix", post(fix_flagged))
        .route("/productions/{id}/pronunciations", put(set_pronunciations))
        .route(
            "/productions/{id}/word-checks",
            get(list_word_checks).post(start_word_check),
        )
        .route(
            "/productions/{id}/word-checks/{word}",
            get(get_word_check)
                .put(set_word_accepted)
                .delete(delete_word_check),
        )
        .route(
            "/productions/{id}/word-checks/{word}/passages/{segment}",
            put(set_word_verdict),
        )
        .route("/productions/{id}/narrator-says", get(narrator_says))
        .route(
            "/productions/{id}/segments/{segment}/audio",
            get(segment_audio),
        )
        .route(
            "/productions/{id}/files/{format}/{name}",
            get(production_file),
        )
        .route("/training", get(list_training).post(create_training))
        .route(
            "/training/{id}",
            get(get_training).merge(delete(delete_training)),
        )
        .route(
            "/training/{id}/checks",
            get(crate::listening::list).post(crate::listening::create),
        )
        .route("/listening-checks/{id}/vote", post(crate::listening::vote))
        .route(
            "/training/{id}/guidance/{step}/{steps}",
            get(get_guidance).put(set_guidance),
        )
        .route("/training/{id}/resume", post(resume_training))
        .route("/datasets", get(list_datasets).post(create_dataset))
        .route(
            "/datasets/{id}",
            get(get_dataset).merge(delete(delete_dataset)),
        )
        .route("/datasets/{id}/samples", get(list_samples))
        .route("/datasets/{id}/export", post(export_dataset))
        .route("/samples/{id}", patch(review_sample))
        .route("/samples/{id}/audio", get(sample_audio))
        .route("/samples/{id}/alignment", get(sample_alignment))
        .route("/library/books", get(list_books))
        .route(
            "/library/books/{id}",
            get(get_book).merge(delete(delete_book)),
        )
        .route(
            "/library/books/{id}/chapters/{position}",
            get(get_book_chapter),
        )
        .route("/llm", get(llm_status))
        .route(
            "/narrators",
            get(crate::narrators::list).post(crate::narrators::create),
        )
        .route(
            "/narrators/{id}",
            get(crate::narrators::get)
                .patch(crate::narrators::update)
                .delete(crate::narrators::delete),
        )
        .route("/narrators/{id}/consent", post(crate::narrators::consent))
        .route(
            "/narrators/{id}/consent/withdraw",
            post(crate::narrators::withdraw),
        )
        .route("/series", get(list_series).post(create_series))
        .route("/series/{id}", delete(delete_series))
        .route("/series/{id}/acronyms", put(set_series_acronyms))
        .route(
            "/series/{id}/characters",
            get(list_characters).post(add_character),
        )
        .route(
            "/series/{id}/character-references",
            post(find_character_references),
        )
        .route(
            "/characters/{id}",
            patch(change_character).merge(delete(delete_character)),
        )
        .route("/characters/{id}/merge", post(merge_character))
        .route(
            "/characters/{id}/reference",
            put(set_character_reference).delete(clear_character_reference),
        )
        .route("/library/books/{id}/series", put(set_book_series))
        .route("/library/books/{id}/analyze", post(analyze_book))
        .route("/library/books/{id}/quotes", get(list_quotes))
        .route("/quotes/{id}", patch(correct_quote))
        .route("/nodes", get(nodes::list).post(nodes::create))
        .route("/nodes/{id}", delete(nodes::delete))
        .route_layer(from_fn_with_state(guard.clone(), require_auth))
        .with_state(app.clone());

    // GPU nodes authenticate with their own tokens, and their uploads may be large.
    let node = Router::new()
        .route("/connect", get(nodes::connect))
        .route("/files/{sha256}", get(nodes::fetch_file))
        .route(
            "/sessions/{session}/outputs/{param}",
            put(nodes::upload_output),
        )
        .route(
            "/sessions/{session}/outputs/{param}/{*relative}",
            put(nodes::upload_output_in),
        )
        .layer(DefaultBodyLimit::disable())
        .with_state(app.clone());

    let api = Router::new()
        .route("/health", get(health))
        .nest("/node", node)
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
        "library": app.db.library_stats().await?,
        "job_counts": counts,
        "recent_jobs": app.db.recent_jobs(8).await?,
        "models": model_statuses(&app),
        "providers": app.provider_statuses(),
    })))
}

async fn system(State(app): Shared) -> ApiResult<Value> {
    let data_dir = app.config.data_dir.clone();
    // Cache tool versions while the hardware page continues to poll live host usage.
    let (host, tools) = tokio::try_join!(
        tokio::task::spawn_blocking(move || nf_hardware::host_info(&data_dir)),
        app.tool_versions
            .get_or_try_init(|| tokio::task::spawn_blocking(nf_hardware::tool_report)),
    )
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

async fn pause_job(State(app): Shared, Path(id): Path<Uuid>) -> ApiResult<nf_core::Job> {
    Ok(Json(app.scheduler.pause(id).await?))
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
    app.nodes.set_target(&settings.gpu_target);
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

async fn library_roots(State(app): Shared) -> ApiResult<Value> {
    let configured = app.config.library_roots.len();
    let roots: Vec<String> = app
        .library_roots()
        .await?
        .iter()
        .map(|r| library::display_path(r))
        .collect();
    Ok(Json(json!({
        "removable": roots.get(configured..).unwrap_or_default(),
        "roots": roots,
        "can_edit": app.config.folders_editable(),
        "config_file": app.config.data_dir.join("config.toml"),
    })))
}

/// Choosing folders reveals folder names anywhere on this machine, so it is refused unless
/// only this machine can reach the server.
fn require_local(app: &App) -> Result<(), ApiError> {
    if app.config.folders_editable() {
        Ok(())
    } else {
        Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "forbidden",
            "library folders can only be changed in config.toml while network access is on",
        ))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RootRequest {
    path: String,
}

async fn add_library_root(
    State(app): Shared,
    Body(request): Body<RootRequest>,
) -> ApiResult<Value> {
    require_local(&app)?;
    app.add_library_root(FsPath::new(&request.path)).await?;
    library_roots(State(app)).await
}

#[derive(Deserialize)]
struct FolderQuery {
    #[serde(default)]
    path: String,
}

async fn remove_library_root(
    State(app): Shared,
    Query(query): Query<FolderQuery>,
) -> ApiResult<Value> {
    require_local(&app)?;
    app.remove_library_root(&query.path).await?;
    library_roots(State(app)).await
}

async fn library_folders(State(app): Shared, Query(query): Query<FolderQuery>) -> ApiResult<Value> {
    require_local(&app)?;
    if query.path.is_empty() {
        return Ok(Json(json!({ "folders": library::places() })));
    }
    let directory = std::path::PathBuf::from(query.path);
    if !directory.is_absolute() {
        return Err(ApiError::not_found());
    }
    let folders = tokio::task::spawn_blocking(move || library::folders(&directory))
        .await
        .map_err(|_| ApiError::not_found())?
        .map_err(|_| ApiError::not_found())?;
    Ok(Json(json!({ "folders": folders })))
}

#[derive(Deserialize)]
struct BrowseQuery {
    path: String,
}

async fn library_browse(State(app): Shared, Query(query): Query<BrowseQuery>) -> ApiResult<Value> {
    let not_found = || ApiError::not_found();
    let roots = app.library_roots().await?;
    let directory = library::within(FsPath::new(&query.path), &roots)
        .filter(|p| p.is_dir())
        .ok_or_else(not_found)?;
    let entries = tokio::task::spawn_blocking(move || library::browse(&directory))
        .await
        .map_err(|_| not_found())?
        .map_err(|_| not_found())?;
    let mut entries = entries;
    let known: std::collections::HashSet<String> =
        app.db.library_paths().await?.into_iter().collect();
    for entry in &mut entries {
        entry.imported = known.contains(&entry.path);
    }
    Ok(Json(json!({ "entries": entries })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportRequest {
    /// `audio` or `book`.
    kind: String,
    path: String,
    #[serde(default)]
    copy: bool,
    title: Option<String>,
    narrator: Option<String>,
}

async fn library_import(
    State(app): Shared,
    Body(request): Body<ImportRequest>,
) -> Result<(StatusCode, Json<nf_core::Job>), ApiError> {
    let kind = match request.kind.as_str() {
        "audio" => JobKind::AudioImport,
        "book" => JobKind::BookImport,
        _ => {
            return Err(ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_request",
                "kind must be \"audio\" or \"book\"",
            ));
        }
    };
    let params = ImportParams {
        path: request.path.into(),
        copy: request.copy,
        title: request.title,
        narrator: request.narrator,
        allowed_roots: None,
    };
    let job = app.submit_import(kind, params, true).await?;
    Ok((StatusCode::ACCEPTED, Json(job)))
}

async fn list_recordings(State(app): Shared) -> ApiResult<Value> {
    let transcribed: std::collections::HashMap<Uuid, i64> =
        app.db.transcript_counts().await?.into_iter().collect();
    Ok(Json(json!({
        "recordings": app.db.recordings().await?,
        "transcribed_chapters": transcribed,
        "chapter_counts": app
            .db
            .chapter_counts()
            .await?
            .into_iter()
            .collect::<std::collections::HashMap<_, _>>(),
    })))
}

async fn get_recording(State(app): Shared, Path(id): Path<Uuid>) -> ApiResult<Value> {
    let recording = app
        .db
        .recording(id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(json!({
        "recording": recording,
        "files": app.db.recording_files(id).await?,
        "chapters": app.db.recording_chapters(id).await?,
    })))
}

async fn delete_recording(State(app): Shared, Path(id): Path<Uuid>) -> ApiResult<Value> {
    if !app.db.delete_recording(id).await? {
        return Err(ApiError::not_found());
    }
    app.remove_managed_copy(id).await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Credits {
    narrator: Option<String>,
    author: Option<String>,
}

async fn update_recording(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Body(credits): Body<Credits>,
) -> ApiResult<nf_database::Recording> {
    app.set_credits(id, credits.narrator, credits.author)
        .await?;
    let recording = app.db.recording(id).await?;
    Ok(Json(recording.ok_or_else(ApiError::not_found)?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BookLink {
    book_id: Option<Uuid>,
}

async fn link_book(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Body(link): Body<BookLink>,
) -> ApiResult<Value> {
    if let Some(book) = link.book_id
        && app.db.book(book).await?.is_none()
    {
        return Err(ApiError::not_found());
    }
    if !app.db.link_book(id, link.book_id).await? {
        return Err(ApiError::not_found());
    }
    Ok(Json(json!({ "ok": true })))
}

async fn list_books(State(app): Shared) -> ApiResult<Value> {
    Ok(Json(json!({ "books": app.db.books().await? })))
}

async fn get_book(State(app): Shared, Path(id): Path<Uuid>) -> ApiResult<Value> {
    let book = app.db.book(id).await?.ok_or_else(ApiError::not_found)?;
    Ok(Json(
        json!({ "book": book, "chapters": app.db.book_chapters(id).await? }),
    ))
}

async fn get_book_chapter(
    State(app): Shared,
    Path((id, position)): Path<(Uuid, i64)>,
) -> ApiResult<nf_database::BookChapter> {
    let chapter = app.db.book_chapter(id, position).await?;
    Ok(Json(chapter.ok_or_else(ApiError::not_found)?))
}

async fn delete_book(State(app): Shared, Path(id): Path<Uuid>) -> ApiResult<Value> {
    if !app.db.delete_book(id).await? {
        return Err(ApiError::not_found());
    }
    app.remove_managed_copy(id).await;
    Ok(Json(json!({ "ok": true })))
}

async fn transcribe_recording(
    State(app): Shared,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<nf_core::Job>), ApiError> {
    Ok((
        StatusCode::ACCEPTED,
        Json(app.submit_transcription(id).await?),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DatasetRequest {
    name: String,
    recording_ids: Vec<Uuid>,
    #[serde(default)]
    min_secs: Option<f64>,
    #[serde(default)]
    max_secs: Option<f64>,
    #[serde(default)]
    min_confidence: Option<f64>,
    #[serde(default)]
    text_source: crate::datasets::TextSource,
    #[serde(default)]
    narration_only: bool,
}

async fn create_dataset(
    State(app): Shared,
    Body(request): Body<DatasetRequest>,
) -> Result<(StatusCode, Json<nf_core::Job>), ApiError> {
    let mut options = nf_datasets::SegmentOptions::default();
    options.min_secs = request.min_secs.unwrap_or(options.min_secs);
    options.max_secs = request.max_secs.unwrap_or(options.max_secs);
    options.min_confidence = request.min_confidence.unwrap_or(options.min_confidence);
    let build = BuildParams {
        name: request.name,
        text_source: request.text_source,
        narration_only: request.narration_only,
        recording_ids: request.recording_ids,
        options,
    };
    Ok((StatusCode::ACCEPTED, Json(app.submit_dataset(build).await?)))
}

async fn production_summary(
    app: &App,
    production: nf_database::Production,
) -> Result<Value, ApiError> {
    let job = |id: Option<Uuid>| async move {
        match id {
            Some(id) => app.db.job(id).await.map(Some),
            None => Ok(None),
        }
    };
    let render_job = job(production.render_job).await?;
    let export_job = job(production.export_job).await?;
    let counts = app.db.segment_counts(production.id).await?;
    let folder = app.production_folder(production.id);
    let clips = folder.join("segments");
    let voices: Vec<Value> = production_settings(&production)?
        .designed_voices()
        .iter()
        .map(|d| {
            json!({
                "key": d.key,
                "name": d.voice.name,
                "description": d.voice.description,
                "take": d.voice.take,
                "recorded": d.voice.reference.is_some(),
                "transcript": d.voice.reference.as_ref().and_then(|r| r.transcript.as_deref())
                    .unwrap_or(crate::production::VOICE_SAMPLE),
                "ready": d.clip(&clips).is_file(),
            })
        })
        .collect();
    Ok(json!({
        "voices": voices,
        "voice_preview_text": crate::production::VOICE_SAMPLE,
        "counts": counts,
        "render_job": render_job,
        "export_job": export_job,
        "files": production::exported_files(&folder),
        "folder": library::display_path(&folder),
        "production": production,
    }))
}

async fn list_productions(State(app): Shared) -> ApiResult<Value> {
    let mut found = Vec::new();
    for production in app.db.productions().await? {
        found.push(production_summary(&app, production).await?);
    }
    Ok(Json(json!({ "productions": found })))
}

async fn create_production(
    State(app): Shared,
    Body(input): Body<crate::app::ProductionInput>,
) -> Result<(StatusCode, Json<nf_database::Production>), ApiError> {
    Ok((
        StatusCode::CREATED,
        Json(app.create_production(input).await?),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CastRevisionRequest {
    book_id: Uuid,
    title: Option<String>,
}

async fn revise_cast(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Body(request): Body<CastRevisionRequest>,
) -> Result<(StatusCode, Json<nf_database::Production>), ApiError> {
    Ok((
        StatusCode::CREATED,
        Json(
            app.revise_production_cast(id, request.book_id, request.title)
                .await?,
        ),
    ))
}

async fn get_production(State(app): Shared, Path(id): Path<Uuid>) -> ApiResult<Value> {
    let production = app
        .db
        .production(id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(production_summary(&app, production).await?))
}

async fn delete_production(State(app): Shared, Path(id): Path<Uuid>) -> ApiResult<Value> {
    if !app.delete_production(id).await? {
        return Err(ApiError::not_found());
    }
    Ok(Json(json!({ "ok": true })))
}

async fn render_production(
    State(app): Shared,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<nf_core::Job>), ApiError> {
    Ok((StatusCode::ACCEPTED, Json(app.render_production(id).await?)))
}

async fn pause_production(
    State(app): Shared,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<nf_core::Job>), ApiError> {
    Ok((StatusCode::ACCEPTED, Json(app.pause_production(id).await?)))
}

async fn design_voices(
    State(app): Shared,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<nf_core::Job>), ApiError> {
    let job = app.design_production_voices(id).await?;
    Ok((StatusCode::ACCEPTED, Json(job)))
}

async fn redo_voice(State(app): Shared, Path((id, key)): Path<(Uuid, String)>) -> ApiResult<Value> {
    app.redo_voice(id, &key)
        .await?
        .ok_or_else(ApiError::not_found)?;
    get_production(State(app), Path(id)).await
}

async fn voice_audio(
    State(app): Shared,
    Path((id, key)): Path<(Uuid, String)>,
    request: Request,
) -> Result<Response, ApiError> {
    let production = app
        .db
        .production(id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let clips = app.production_folder(id).join("segments");
    // The key only selects a voice; the file name comes from the stored settings.
    let path = production_settings(&production)?
        .designed_voices()
        .iter()
        .find(|d| d.key == key)
        .map(|d| d.clip(&clips))
        .ok_or_else(ApiError::not_found)?;
    serve_file(path, request).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExportRequest {
    format: String,
}

async fn export_production(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Body(request): Body<ExportRequest>,
) -> Result<(StatusCode, Json<nf_core::Job>), ApiError> {
    let job = app.export_production(id, &request.format).await?;
    Ok((StatusCode::ACCEPTED, Json(job)))
}

#[derive(Deserialize)]
struct SegmentQuery {
    status: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
}

async fn list_segments(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Query(query): Query<SegmentQuery>,
) -> ApiResult<Value> {
    let segments = app
        .db
        .segments(
            id,
            query.status.as_deref(),
            query.offset.unwrap_or(0),
            query.limit.unwrap_or(50).min(200),
        )
        .await?;
    Ok(Json(json!({ "segments": segments })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SegmentChange {
    text: Option<String>,
}

async fn redo_segment(
    State(app): Shared,
    Path((id, segment)): Path<(Uuid, Uuid)>,
    Body(change): Body<SegmentChange>,
) -> ApiResult<nf_database::Segment> {
    let updated = app.redo_segment(id, segment, change.text).await?;
    Ok(Json(updated.ok_or_else(ApiError::not_found)?))
}

async fn keep_segment(
    State(app): Shared,
    Path((id, segment)): Path<(Uuid, Uuid)>,
) -> ApiResult<nf_database::Segment> {
    let kept = app.keep_segment(id, segment).await?;
    Ok(Json(kept.ok_or_else(ApiError::not_found)?))
}

async fn production_review(
    State(app): Shared,
    Path(id): Path<Uuid>,
) -> ApiResult<crate::review::Review> {
    Ok(Json(app.review(id).await?))
}

#[derive(Deserialize)]
struct WordQuery {
    word: String,
}

async fn narrator_says(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Query(query): Query<WordQuery>,
) -> ApiResult<Vec<crate::narrator_says::NarratorReading>> {
    Ok(Json(app.narrator_says(id, &query.word).await?))
}

async fn list_word_checks(
    State(app): Shared,
    Path(id): Path<Uuid>,
) -> ApiResult<Vec<crate::word_check::WordCheckSummary>> {
    Ok(Json(app.word_checks(id).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WordCheckStart {
    word: String,
    #[serde(default)]
    retake_rounds: u32,
}

async fn start_word_check(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Body(start): Body<WordCheckStart>,
) -> Result<(StatusCode, Json<nf_core::Job>), ApiError> {
    let job = app
        .start_word_check(id, &start.word, start.retake_rounds)
        .await?;
    Ok((StatusCode::ACCEPTED, Json(job)))
}

async fn get_word_check(
    State(app): Shared,
    Path((id, word)): Path<(Uuid, String)>,
) -> ApiResult<crate::word_check::WordCheckDetail> {
    Ok(Json(app.word_check(id, &word).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AcceptedReadings {
    accepted: Vec<String>,
}

async fn set_word_accepted(
    State(app): Shared,
    Path((id, word)): Path<(Uuid, String)>,
    Body(body): Body<AcceptedReadings>,
) -> ApiResult<crate::word_check::WordCheckDetail> {
    Ok(Json(app.set_word_accepted(id, &word, body.accepted).await?))
}

async fn delete_word_check(
    State(app): Shared,
    Path((id, word)): Path<(Uuid, String)>,
) -> Result<StatusCode, ApiError> {
    if app.delete_word_check(id, &word).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WordVerdict {
    takes_asked: i64,
    verdict: Option<String>,
}

async fn set_word_verdict(
    State(app): Shared,
    Path((id, word, segment)): Path<(Uuid, String, Uuid)>,
    Body(body): Body<WordVerdict>,
) -> Result<StatusCode, ApiError> {
    app.set_word_verdict(
        id,
        &word,
        segment,
        body.takes_asked,
        body.verdict.as_deref(),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct FixOptions {
    #[serde(default)]
    include_outdated: bool,
}

async fn fix_flagged(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Query(options): Query<FixOptions>,
) -> Result<(StatusCode, Json<nf_core::Job>), ApiError> {
    Ok((
        StatusCode::ACCEPTED,
        Json(app.fix_flagged(id, options.include_outdated).await?),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pronunciations {
    pronunciations: Vec<nf_core::narration::Pronunciation>,
}

async fn set_pronunciations(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Body(input): Body<Pronunciations>,
) -> ApiResult<Value> {
    let redone = app.set_pronunciations(id, input.pronunciations).await?;
    Ok(Json(json!({ "redone": redone })))
}

async fn serve_file(path: std::path::PathBuf, request: Request) -> Result<Response, ApiError> {
    match ServeFile::new(path).oneshot(request).await {
        Ok(response) => Ok(response.into_response()),
        Err(never) => match never {},
    }
}

async fn segment_audio(
    State(app): Shared,
    Path((id, segment)): Path<(Uuid, Uuid)>,
    request: Request,
) -> Result<Response, ApiError> {
    let segment = app
        .db
        .segment(segment)
        .await?
        .filter(|s| s.production_id == id)
        .ok_or_else(ApiError::not_found)?;
    // The name was written by NarratorForge, never by a client.
    let audio = segment.audio.ok_or_else(ApiError::not_found)?;
    serve_file(
        app.production_folder(id).join("segments").join(audio),
        request,
    )
    .await
}

async fn production_file(
    State(app): Shared,
    Path((id, format, name)): Path<(Uuid, String, String)>,
    request: Request,
) -> Result<Response, ApiError> {
    app.db
        .production(id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let folder = app.production_folder(id);
    // Only a file that is in the listing can be named.
    let listed = production::exported_files(&folder)
        .into_iter()
        .find(|f| f.format == format && f.name == name)
        .ok_or_else(ApiError::not_found)?;
    let path = folder
        .join("exports")
        .join(&listed.format)
        .join(&listed.name);
    let mut response = serve_file(path, request).await?;
    response.headers_mut().insert(
        axum::http::header::CONTENT_DISPOSITION,
        axum::http::HeaderValue::from_static("attachment"),
    );
    Ok(response)
}

async fn training_summary(app: &App, run: nf_database::TrainingRun) -> Result<Value, ApiError> {
    let job = match run.job_id {
        Some(id) => Some(app.db.job(id).await?),
        None => None,
    };
    let checkpoints = app.training_checkpoints(&run);
    let folder = library::display_path(&app.training_run_dir(&run));
    Ok(json!({ "run": run, "job": job, "checkpoints": checkpoints, "folder": folder }))
}

async fn list_training(State(app): Shared) -> ApiResult<Value> {
    let mut runs = Vec::new();
    for run in app.db.training_runs().await? {
        runs.push(training_summary(&app, run).await?);
    }
    let unavailable = app.training_ready().err();
    Ok(Json(json!({
        "runs": runs,
        "available": unavailable.is_none(),
        "unavailable_reason": unavailable,
        "defaults": nf_core::training::TrainingConfig::default(),
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TrainingRequest {
    dataset_id: Uuid,
    name: String,
    #[serde(default)]
    config: nf_core::training::TrainingConfig,
}

async fn create_training(
    State(app): Shared,
    Body(request): Body<TrainingRequest>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let (run, job) = app
        .submit_training(request.dataset_id, &request.name, request.config)
        .await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({ "run": run, "job": job })),
    ))
}

async fn get_training(State(app): Shared, Path(id): Path<Uuid>) -> ApiResult<Value> {
    let run = app
        .db
        .training_run(id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let mut summary = training_summary(&app, run).await?;
    summary["losses"] = json!(app.db.training_losses(id).await?);
    Ok(Json(summary))
}

async fn get_guidance(
    State(app): Shared,
    Path((run, step, steps)): Path<(Uuid, u32, u32)>,
) -> ApiResult<Value> {
    Ok(Json(
        json!({"guidance":app.db.checkpoint_guidance(run,step,steps).await?}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Guidance {
    guidance: Option<f64>,
}

async fn set_guidance(
    State(app): Shared,
    Path((run, step, steps)): Path<(Uuid, u32, u32)>,
    Body(input): Body<Guidance>,
) -> ApiResult<Value> {
    let training = app
        .db
        .training_run(run)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if !(4..=50).contains(&steps) || input.guidance.is_some_and(|v| !(1.0..=5.0).contains(&v)) {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_request",
            "Use 4 to 50 generation steps and guidance between 1 and 5.",
        ));
    }
    if !app
        .training_checkpoints(&training)
        .iter()
        .any(|c| c.step == step)
    {
        return Err(ApiError::not_found());
    }
    app.db
        .set_checkpoint_guidance(run, step, steps, input.guidance)
        .await?;
    Ok(Json(json!({"guidance":input.guidance})))
}

async fn resume_training(
    State(app): Shared,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<nf_core::Job>), ApiError> {
    Ok((StatusCode::ACCEPTED, Json(app.resume_training(id).await?)))
}

async fn delete_training(State(app): Shared, Path(id): Path<Uuid>) -> ApiResult<Value> {
    if !app.delete_training(id).await? {
        return Err(ApiError::not_found());
    }
    Ok(Json(json!({ "ok": true })))
}

async fn list_datasets(State(app): Shared) -> ApiResult<Value> {
    Ok(Json(json!({ "datasets": app.db.datasets().await? })))
}

async fn get_dataset(State(app): Shared, Path(id): Path<Uuid>) -> ApiResult<nf_database::Dataset> {
    Ok(Json(
        app.db.dataset(id).await?.ok_or_else(ApiError::not_found)?,
    ))
}

async fn delete_dataset(State(app): Shared, Path(id): Path<Uuid>) -> ApiResult<Value> {
    if !app.delete_dataset(id).await? {
        return Err(ApiError::not_found());
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct SampleQuery {
    filter: Option<String>,
    /// `confidence` lists the least confidently aligned samples first.
    order: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
}

async fn list_samples(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Query(query): Query<SampleQuery>,
) -> ApiResult<Value> {
    let filter = match query.filter.as_deref() {
        Some("included") => SampleFilter::Included,
        Some("excluded") => SampleFilter::Excluded,
        Some("validation") => SampleFilter::Validation,
        Some("train") => SampleFilter::Training,
        _ => SampleFilter::All,
    };
    let limit = query.limit.unwrap_or(50).clamp(1, 500);
    let samples = app
        .db
        .samples(
            id,
            filter,
            query.order.as_deref() == Some("confidence"),
            query.offset.unwrap_or(0),
            limit,
        )
        .await?;
    Ok(Json(json!({ "samples": samples })))
}

async fn export_dataset(
    State(app): Shared,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<nf_core::Job>), ApiError> {
    Ok((StatusCode::ACCEPTED, Json(app.submit_export(id).await?)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Review {
    included: Option<bool>,
    /// Replacement text; an empty string removes an earlier correction.
    corrected: Option<String>,
    /// A new cut, in seconds within the recording file; both or neither.
    start_secs: Option<f64>,
    end_secs: Option<f64>,
}

async fn review_sample(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Body(review): Body<Review>,
) -> ApiResult<nf_database::SampleRow> {
    if review
        .corrected
        .as_ref()
        .is_some_and(|t| t.chars().count() > 2_000)
    {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_request",
            "the corrected text is too long",
        ));
    }
    match (review.start_secs, review.end_secs) {
        (Some(start), Some(end)) => {
            app.recut_sample(id, start, end).await?;
        }
        (None, None) => {}
        _ => {
            return Err(ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_request",
                "give both the start and the end of the cut",
            ));
        }
    }
    let corrected = review.corrected.as_deref().map(str::trim);
    if !app.db.review_sample(id, review.included, corrected).await? {
        return Err(ApiError::not_found());
    }
    Ok(Json(
        app.db.sample(id).await?.ok_or_else(ApiError::not_found)?,
    ))
}

#[derive(Deserialize)]
struct Window {
    /// Seconds of recording either side of the cut.
    pad: Option<f64>,
}

async fn sample_alignment(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Query(window): Query<Window>,
) -> ApiResult<crate::alignment::Alignment> {
    Ok(Json(
        app.sample_alignment(id, window.pad.unwrap_or(2.0)).await?,
    ))
}

/// The sample's audio, cut from its source on demand for listening. With `pad`, the
/// recording either side of the cut is included, as the alignment editor shows it.
async fn sample_audio(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Query(window): Query<Window>,
    request: Request,
) -> Result<Response, ApiError> {
    let sample = app.db.sample(id).await?.ok_or_else(ApiError::not_found)?;
    let files = app.db.recording_files(sample.recording_id).await?;
    let file = files
        .iter()
        .find(|f| f.position == sample.file_position)
        .ok_or_else(ApiError::not_found)?;
    let gone = |_| ApiError::not_found();
    let pad = window.pad.filter(|p| p.is_finite()).unwrap_or(0.0);
    let tools = nf_audio::Ffmpeg::locate().map_err(gone)?;
    let temp = app.config.temp_dir();
    tokio::fs::create_dir_all(&temp)
        .await
        .map_err(|_| ApiError::not_found())?;
    let clip = temp.join(format!("listen-{}.flac", Uuid::now_v7()));
    tools
        .extract_clip(
            FsPath::new(&file.path),
            crate::alignment::window_start(sample.start_secs, pad),
            sample.end_secs + pad.clamp(0.0, crate::alignment::MAX_PAD_SECS),
            &clip,
            &app.stop_token(),
        )
        .await
        .map_err(gone)?;
    let bytes = tokio::fs::read(&clip).await;
    let _ = tokio::fs::remove_file(&clip).await;
    let bytes = bytes.map_err(|_| ApiError::not_found())?;
    drop(request);
    Ok(([(axum::http::header::CONTENT_TYPE, "audio/flac")], bytes).into_response())
}

async fn llm_status(State(app): Shared) -> ApiResult<Value> {
    Ok(Json(app.llm_status().await?))
}

async fn list_series(State(app): Shared) -> ApiResult<Value> {
    Ok(Json(json!({ "series": app.db.all_series().await? })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    name: String,
}

async fn create_series(
    State(app): Shared,
    Body(request): Body<Named>,
) -> Result<(StatusCode, Json<nf_database::Series>), ApiError> {
    Ok((
        StatusCode::CREATED,
        Json(app.create_series(&request.name).await?),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SeriesAcronyms {
    acronyms: Vec<nf_core::narration::Pronunciation>,
}

async fn set_series_acronyms(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Body(input): Body<SeriesAcronyms>,
) -> ApiResult<Value> {
    let rules = app
        .set_series_acronyms(id, input.acronyms)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(json!({"acronyms":rules})))
}

async fn delete_series(State(app): Shared, Path(id): Path<Uuid>) -> ApiResult<Value> {
    if !app.delete_series(id).await? {
        return Err(ApiError::not_found());
    }
    Ok(Json(json!({ "ok": true })))
}

async fn list_characters(State(app): Shared, Path(id): Path<Uuid>) -> ApiResult<Value> {
    app.db.series(id).await?.ok_or_else(ApiError::not_found)?;
    Ok(Json(json!({ "characters": app.db.characters(id).await? })))
}

async fn find_character_references(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Body(request): Body<crate::reference_search::ReferenceSearch>,
) -> ApiResult<crate::reference_search::ReferenceSearchResult> {
    Ok(Json(app.find_character_references(id, request).await?))
}

async fn add_character(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Body(request): Body<Named>,
) -> Result<(StatusCode, Json<nf_database::Character>), ApiError> {
    Ok((
        StatusCode::CREATED,
        Json(app.add_character(id, &request.name).await?),
    ))
}

async fn change_character(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Body(change): Body<CharacterChange>,
) -> ApiResult<nf_database::Character> {
    let changed = app.change_character(id, change).await?;
    Ok(Json(changed.ok_or_else(ApiError::not_found)?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CharacterReferenceRequest {
    sample_id: Uuid,
    #[serde(default)]
    consent: bool,
}

async fn set_character_reference(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Body(request): Body<CharacterReferenceRequest>,
) -> ApiResult<nf_database::Character> {
    let character = app
        .set_character_reference(id, Some(request.sample_id), request.consent)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(character))
}

async fn clear_character_reference(
    State(app): Shared,
    Path(id): Path<Uuid>,
) -> ApiResult<nf_database::Character> {
    let character = app
        .set_character_reference(id, None, false)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(character))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MergeRequest {
    into: Uuid,
}

async fn merge_character(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Body(request): Body<MergeRequest>,
) -> ApiResult<nf_database::Character> {
    Ok(Json(app.merge_characters(id, request.into).await?))
}

async fn delete_character(State(app): Shared, Path(id): Path<Uuid>) -> ApiResult<Value> {
    if !app.delete_character(id).await? {
        return Err(ApiError::not_found());
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SeriesPlace {
    series_id: Option<Uuid>,
    number: Option<f64>,
}

async fn set_book_series(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Body(place): Body<SeriesPlace>,
) -> ApiResult<Value> {
    if !app
        .set_book_series(id, place.series_id, place.number)
        .await?
    {
        return Err(ApiError::not_found());
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnalyzeRequest {
    /// Read the selected chapters again.
    #[serde(default)]
    restart: bool,
    chapters: Option<Vec<i64>>,
}

async fn analyze_book(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Body(request): Body<AnalyzeRequest>,
) -> Result<(StatusCode, Json<nf_core::Job>), ApiError> {
    Ok((
        StatusCode::ACCEPTED,
        Json(
            app.submit_analysis_for_chapters(id, request.restart, request.chapters)
                .await?,
        ),
    ))
}

#[derive(Deserialize)]
struct QuoteQuery {
    chapter: Option<i64>,
    #[serde(default)]
    unknown: bool,
    offset: Option<u32>,
    limit: Option<u32>,
}

/// Characters of narration shown on each side of a quote.
const CONTEXT_CHARS: usize = 160;

async fn list_quotes(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Query(query): Query<QuoteQuery>,
) -> ApiResult<Value> {
    app.db.book(id).await?.ok_or_else(ApiError::not_found)?;
    let quotes = app
        .db
        .quotes(
            id,
            query.chapter,
            query.unknown,
            query.offset.unwrap_or(0),
            query.limit.unwrap_or(50).clamp(1, 200),
        )
        .await?;
    let mut texts = std::collections::HashMap::new();
    let mut shown = Vec::with_capacity(quotes.len());
    for quote in quotes {
        if let std::collections::hash_map::Entry::Vacant(slot) = texts.entry(quote.chapter) {
            let chapter = app.db.book_chapter(id, quote.chapter).await?;
            slot.insert(chapter.and_then(|c| c.text).unwrap_or_default());
        }
        let text = &texts[&quote.chapter];
        let before: Vec<char> = text
            .get(..quote.start_byte as usize)
            .unwrap_or_default()
            .chars()
            .rev()
            .take(CONTEXT_CHARS)
            .collect();
        let after: String = text
            .get(quote.end_byte as usize..)
            .unwrap_or_default()
            .chars()
            .take(CONTEXT_CHARS)
            .collect();
        let mut row = json!(quote);
        row["before"] = before.into_iter().rev().collect::<String>().into();
        row["after"] = after.into();
        shown.push(row);
    }
    Ok(Json(json!({
        "quotes": shown,
        "counts": app.db.quote_counts(id).await?,
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Speaker {
    /// `null` records that nobody knows.
    character_id: Option<Uuid>,
}

async fn correct_quote(
    State(app): Shared,
    Path(id): Path<Uuid>,
    Body(speaker): Body<Speaker>,
) -> ApiResult<nf_database::QuoteRow> {
    let updated = app.correct_quote(id, speaker.character_id).await?;
    Ok(Json(updated.ok_or_else(ApiError::not_found)?))
}
