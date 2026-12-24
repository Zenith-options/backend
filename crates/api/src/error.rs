use axum::{
http::{header::HeaderName, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Serialize;
use serde_json::json;
use std::error::Error as StdError;
use std::fmt;

/// API version header name and value promised by `docs/api-versioning-policy.md`.
pub const API_VERSION_HEADER: &str = "x-api-version";
pub const API_VERSION: &str = "v1";

/// API version header name and value promised by `docs/api-versioning-policy.md`.
pub const API_VERSION_HEADER: &str = "x-api-version";
pub const API_VERSION: &str = "v1";

/// Attach the API version header to a response.
pub fn with_api_version(mut response: Response) -> Response {
    response.headers_mut().insert(
        HeaderName::from_static(API_VERSION_HEADER),
        HeaderValue::from_static(API_VERSION),
    );
    response
}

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
    /// Request failed validation (e.g. out-of-range pagination limit).
    Validation(String),
    /// Resource not found.
    NotFound(String),
/// Statement period has no settlement activity.
    StatementEmpty(String),
    /// Internal server error, optionally carrying the underlying cause.
    Internal(String, Option<Box<dyn StdError + Send + Sync>>),
}

impl ApiError {
    fn status_and_code(&self) -> (StatusCode, &'static str) {
        match self {
            ApiError::MalformedRequest(_) => (StatusCode::BAD_REQUEST, "MALFORMED_REQUEST"),
            ApiError::BadRequest(_) => (StatusCode::BAD_REQUEST, "BAD_REQUEST"),
            ApiError::Validation(_) => (StatusCode::BAD_REQUEST, "VALIDATION_ERROR"),
            ApiError::NotFound(_) => (StatusCode::NOT_FOUND, "NOT_FOUND"),
ApiError::StatementEmpty(_) => (StatusCode::NOT_FOUND, "STATEMENT_EMPTY"),
            ApiError::Internal(_, _) => (StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR"),
        }
    }

    fn message(&self) -> String {
        match self {
            ApiError::MalformedRequest(m)
            | ApiError::BadRequest(m)
            | ApiError::Validation(m)
            | ApiError::NotFound(m)
| ApiError::StatementEmpty(m)
            | ApiError::Internal(m, _) => m.clone(),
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

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl StdError for ApiError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match self {
            ApiError::Internal(_, Some(source)) => Some(source.as_ref()),
            _ => None,
        }
    }
}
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
with_api_version((status, Json(body)).into_response())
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
        ApiError::Internal(err.to_string(), Some(err.into()))
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(err: sqlx::Error) -> Self {
        ApiError::Internal("internal error".to_string(), Some(Box::new(err)))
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
with_api_version((status, Json(body)).into_response())
}

/// Validate a payoff series request before any series computation.
///
/// Rejects an empty `legs` list and a zero `steps` count with a 4xx
/// validation error naming the offending field, so the handler never
/// panics or returns a malformed/empty series.
pub fn validate_payoff_request(legs_len: usize, steps: usize) -> Result<(), ApiError> {
    if legs_len == 0 {
        return Err(ApiError::Validation(
            "field `legs` must contain at least one leg".to_string(),
        ));
    }
    if steps == 0 {
        return Err(ApiError::Validation(
            "field `steps` must be greater than zero".to_string(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn internal_error_preserves_source_but_hides_it_from_body() {
        let db_err = sqlx::Error::RowNotFound;
        let err = ApiError::from(db_err);

        // Source chain carries the database error.
        let source = StdError::source(&err).expect("source should be present");
        assert!(source.to_string().contains("no rows"));

        // Public response body stays generic and unchanged.
        let (status, code) = err.status_and_code();
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(code, "INTERNAL_ERROR");
        assert_eq!(err.message(), "internal error");
    }
}
