use axum::{
extract::rejection::{PathRejection, QueryRejection},
    http::{header, HeaderName, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Serialize;
use serde_json::json;

/// Response header used to correlate requests with structured logs.
pub const REQUEST_ID_HEADER: &str = "x-request-id";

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
    /// Seconds to wait before retrying; equals the `Retry-After` header.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_after_seconds: Option<u64>,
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
    /// The caller exceeded the request rate and may retry after the delay.
    RateLimited { retry_after_seconds: u64 },
    /// Internal server error.
    Internal(String),
}

impl ApiError {
    /// Every code here must be listed in `docs/error-codes.json`.
    fn status_and_code(&self) -> (StatusCode, &'static str) {
        match self {
            ApiError::MalformedRequest(_) => (StatusCode::BAD_REQUEST, "INVALID_REQUEST"),
            ApiError::BadRequest(_) => (StatusCode::BAD_REQUEST, "INVALID_REQUEST"),
            ApiError::Validation(_) => (StatusCode::BAD_REQUEST, "INVALID_REQUEST"),
            ApiError::NotFound(_) => (StatusCode::NOT_FOUND, "NOT_FOUND"),
            ApiError::RateLimited { .. } => (StatusCode::TOO_MANY_REQUESTS, "RATE_LIMITED"),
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
            ApiError::RateLimited {
                retry_after_seconds,
            } => format!("Too many requests. Retry after {retry_after_seconds} seconds."),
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

    fn retry_after_seconds(&self) -> Option<u64> {
        match self {
            ApiError::RateLimited {
                retry_after_seconds,
            } => Some(*retry_after_seconds),
            _ => None,
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, code) = self.status_and_code();
        let retry_after_seconds = self.retry_after_seconds();
        let body = ErrorBody {
            error: ErrorDetail {
                code: code.to_string(),
                message: self.message(),
                fields: self.fields(),
                retry_after_seconds,
            },
        };
        let mut response = (status, Json(body)).into_response();
        if let Some(seconds) = retry_after_seconds {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
        }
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

impl From<PathRejection> for ApiError {
    fn from(rejection: PathRejection) -> Self {
        ApiError::BadRequest(rejection.body_text())
    }
}

impl From<QueryRejection> for ApiError {
    fn from(rejection: QueryRejection) -> Self {
        ApiError::BadRequest(rejection.body_text())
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

/// Router fallback: answers requests that match no route with the same JSON
/// envelope as every other error, instead of a body clients cannot parse.
pub async fn route_not_found() -> ApiError {
    ApiError::NotFound("The requested route does not exist".to_string())
}

/// Helper to build a JSON error response directly.
pub fn error_response(status: StatusCode, code: &str, message: &str) -> Response {
    let body = json!({
        "error": {
            "code": code,
            "message": message,
        }
    });
    (status, Json(body)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::to_bytes, http::HeaderMap};
    use serde_json::Value;

    async fn render(error: ApiError) -> (StatusCode, HeaderMap, Value) {
        let (parts, body) = error.into_response().into_parts();
        let bytes = to_bytes(body, usize::MAX).await.unwrap();
        let body = serde_json::from_slice(&bytes).unwrap();
        (parts.status, parts.headers, body)
    }

    fn catalogue_lists(code: &str, status: StatusCode) -> bool {
        let entries: Vec<Value> =
            serde_json::from_str(include_str!("../../../docs/error-codes.json")).unwrap();
        let status = Value::from(status.as_u16());
        entries.iter().any(|entry| {
            let listed = &entry["http_status"];
            entry["code"] == code
                && (*listed == status || listed.as_array().is_some_and(|s| s.contains(&status)))
        })
    }

    #[tokio::test]
    async fn every_variant_has_a_catalogued_code() {
        let validation = ApiError::Validation(vec![FieldError {
            field: "amount".into(),
            reason: "is required".into(),
        }]);
        let rate_limited = ApiError::RateLimited {
            retry_after_seconds: 1,
        };
        for (error, status, code) in [
            (
                ApiError::MalformedRequest("m".into()),
                400,
                "INVALID_REQUEST",
            ),
            (ApiError::BadRequest("m".into()), 400, "INVALID_REQUEST"),
            (validation, 400, "INVALID_REQUEST"),
            (ApiError::NotFound("m".into()), 404, "NOT_FOUND"),
            (rate_limited, 429, "RATE_LIMITED"),
            (ApiError::Internal("m".into()), 500, "INTERNAL_ERROR"),
        ] {
            let (actual, _, body) = render(error).await;
            assert_eq!(actual.as_u16(), status);
            assert_eq!(body["error"]["code"], code);
            assert!(
                catalogue_lists(code, actual),
                "{code} ({status}) is not in docs/error-codes.json"
            );
        }
    }

    #[tokio::test]
    async fn rate_limit_header_and_body_agree() {
        let (status, headers, body) = render(ApiError::RateLimited {
            retry_after_seconds: 42,
        })
        .await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(headers[header::RETRY_AFTER], "42");
        assert_eq!(body["error"]["retry_after_seconds"], 42);
    }

    #[tokio::test]
    async fn other_errors_carry_no_retry_hint() {
        let (_, headers, body) = render(ApiError::NotFound("m".into())).await;
        assert!(!headers.contains_key(header::RETRY_AFTER));
        assert!(body["error"].get("retry_after_seconds").is_none());
    }
}

/// Ensure every response carries an `X-Request-Id` header, echoing the
/// incoming value when present or generating a new one otherwise.
pub fn attach_request_id(response: &mut Response, request_id: &str) {
    if let Ok(name) = HeaderName::from_bytes(REQUEST_ID_HEADER.as_bytes()) {
        if let Ok(value) = HeaderValue::from_str(request_id) {
            response.headers_mut().insert(name, value);
