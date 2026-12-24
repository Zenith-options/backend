use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::Serialize;
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};

/// Structured error body returned for all error responses.
#[derive(Debug, Serialize)]
pub struct ErrorBody {
    pub error: ErrorDetail,
}

#[derive(Debug, Serialize)]
pub struct ErrorDetail {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<FieldError>,
}

/// A single failing request field, keyed by its exact request field name.
#[derive(Debug, Serialize)]
pub struct FieldError {
    pub field: String,
    pub reason: String,
}

/// Application-level API error.
#[derive(Debug)]
pub enum ApiError {
    /// Malformed request (e.g. invalid JSON body).
    MalformedRequest(String),
    /// Generic bad request.
    BadRequest(String),
    /// Request validation failed for one or more fields.
    Validation(Vec<FieldError>),
    /// Resource not found.
    NotFound(String),
    /// Internal server error.
    Internal(String),
}

impl ApiError {
    fn status_and_code(&self) -> (StatusCode, &'static str) {
        match self {
            ApiError::MalformedRequest(_) => (StatusCode::BAD_REQUEST, "MALFORMED_REQUEST"),
            ApiError::BadRequest(_) => (StatusCode::BAD_REQUEST, "BAD_REQUEST"),
            ApiError::Validation(_) => (StatusCode::BAD_REQUEST, "VALIDATION_ERROR"),
            ApiError::NotFound(_) => (StatusCode::NOT_FOUND, "NOT_FOUND"),
            ApiError::Internal(_) => (StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR"),
        }
    }

    fn message(&self) -> String {
        match self {
            ApiError::MalformedRequest(m)
            | ApiError::BadRequest(m)
            | ApiError::NotFound(m)
            | ApiError::Internal(m) => m.clone(),
            ApiError::Validation(fields) => {
                let names: Vec<&str> = fields.iter().map(|f| f.field.as_str()).collect();
                format!("Validation failed for fields: {}", names.join(", "))
            }
        }
    }

    fn fields(&self) -> Vec<FieldError> {
        match self {
            ApiError::Validation(fields) => fields
                .iter()
                .map(|f| FieldError {
                    field: f.field.clone(),
                    reason: f.reason.clone(),
                })
                .collect(),
            _ => Vec::new(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, code) = self.status_and_code();
        let correlation_id = current_correlation_id();
        tracing::error!(
            correlation_id = %correlation_id,
            status = status.as_u16(),
            code = code,
            message = %self.message(),
            "api error response"
        );
        let body = ErrorBody {
            error: ErrorDetail {
                code: code.to_string(),
                message: self.message(),
                fields: self.fields(),
            },
        };
        (status, Json(body)).into_response()
    }
}

/// Map axum extractor rejections (notably JSON deserialization failures)
/// into structured API errors so malformed bodies return 400, not 500.
impl From<axum::extract::rejection::JsonRejection> for ApiError {
    fn from(rejection: axum::extract::rejection::JsonRejection) -> Self {
        ApiError::MalformedRequest(rejection.body_text())
    }
}

impl From<serde_json::Error> for ApiError {
    fn from(err: serde_json::Error) -> Self {
        ApiError::MalformedRequest(err.to_string())
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(err: anyhow::Error) -> Self {
        ApiError::Internal(err.to_string())
    }
}

/// Helper to build a JSON error response directly.
pub fn error_response(status: StatusCode, code: &str, message: &str) -> Response {
    let correlation_id = current_correlation_id();
    tracing::error!(
        correlation_id = %correlation_id,
        status = status.as_u16(),
        code = code,
        message = message,
        "api error response"
    );
    let body = json!({
        "error": {
            "code": code,
            "message": message,
        }
    });
    (status, Json(body)).into_response()
}

static CORRELATION_COUNTER: AtomicU64 = AtomicU64::new(1);

tokio::task_local! {
    static CORRELATION_ID: String;
}

/// Generate a new correlation identifier for an API request or worker job.
pub fn new_correlation_id() -> String {
    let seq = CORRELATION_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("corr-{}-{}", std::process::id(), seq)
}

/// Run a future with the given correlation identifier bound to the current task.
pub async fn with_correlation_id<F, T>(correlation_id: String, fut: F) -> T
where
    F: std::future::Future<Output = T>,
{
    CORRELATION_ID.scope(correlation_id, fut).await
}

/// Return the correlation identifier bound to the current task, if any.
pub fn current_correlation_id() -> String {
    CORRELATION_ID
        .try_with(|id| id.clone())
        .unwrap_or_else(|_| "unknown".to_string())
}
