use axum::{
    http::{header::HeaderName, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Serialize;
use serde_json::json;

/// API version header name and value promised by `docs/api-versioning-policy.md`.
pub const API_VERSION_HEADER: &str = "x-api-version";
pub const API_VERSION: &str = "v1";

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
    /// Statement period has no settlement activity.
    StatementEmpty(String),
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
            ApiError::StatementEmpty(_) => (StatusCode::NOT_FOUND, "STATEMENT_EMPTY"),
            ApiError::Internal(_) => (StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR"),
        }
    }

    fn message(&self) -> String {
        match self {
            ApiError::MalformedRequest(m)
            | ApiError::BadRequest(m)
            | ApiError::NotFound(m)
| ApiError::StatementEmpty(m)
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
        let body = ErrorBody {
            error: ErrorDetail {
                code: code.to_string(),
                message: self.message(),
                fields: self.fields(),
            },
        };
        let mut response = (status, Json(body)).into_response();
        response.headers_mut().insert(
            HeaderName::from_static(API_VERSION_HEADER),
            HeaderValue::from_static(API_VERSION),
        );
        response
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
    let body = json!({
        "error": {
            "code": code,
            "message": message,
        }
    });
    let mut response = (status, Json(body)).into_response();
    response.headers_mut().insert(
        HeaderName::from_static(API_VERSION_HEADER),
        HeaderValue::from_static(API_VERSION),
    );
    response
}
