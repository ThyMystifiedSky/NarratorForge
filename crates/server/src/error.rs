use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use nf_database::DbError;
use nf_scheduler::SchedulerError;
use serde_json::json;

use crate::app::AppError;

/// Every API failure is `{"error": {"code", "message"}}`.
#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
}

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
        }
    }

    pub fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", "not found")
    }

    pub(crate) fn internal(error: impl std::fmt::Display) -> Self {
        // Details go to the log, not to the client.
        tracing::error!(%error, "request failed");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "internal error; see the log",
        )
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = json!({ "error": { "code": self.code, "message": self.message } });
        (self.status, Json(body)).into_response()
    }
}

impl From<DbError> for ApiError {
    fn from(error: DbError) -> Self {
        match error {
            DbError::NotFound(_) => Self::not_found(),
            other => Self::internal(other),
        }
    }
}

impl From<SchedulerError> for ApiError {
    fn from(error: SchedulerError) -> Self {
        match error {
            SchedulerError::Db(error) => error.into(),
            other => Self::new(StatusCode::CONFLICT, "invalid_state", other.to_string()),
        }
    }
}

impl From<AppError> for ApiError {
    fn from(error: AppError) -> Self {
        match error {
            AppError::Invalid(message) => {
                Self::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request", message)
            }
            AppError::UnknownModel(_) => Self::not_found(),
            AppError::Db(error) => error.into(),
            AppError::Scheduler(error) => error.into(),
            other => Self::internal(other),
        }
    }
}
