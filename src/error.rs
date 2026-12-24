use axum::body::{Body, Bytes};
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{FromRequest, FromRequestParts, Query, Request};
use axum::http::request::Parts;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use serde::de::DeserializeOwned;
use serde_json::json;

/// A JSON-bodied error instead of the empty-body `StatusCode` rejections
/// every handler was returning — a client currently has to infer "why"
/// from the status code alone (was that 400 a bad option_type or a
/// non-positive strike?). Existing handlers keep working unchanged since
/// this converts `From<StatusCode>`; converting them to attach a real
/// message is a per-module follow-up, not required to introduce the type.
#[derive(Debug)]
pub struct AppError {
    pub status: StatusCode,
    pub message: String,
    /// Stable, machine-readable error code (e.g. `"series_expired"`,
    /// `"budget_exceeded"`). `None` for generic errors that predate the
    /// simulation preflight; the preflight always sets it so integrators
    /// can branch on the code instead of parsing the human message.
    pub code: Option<String>,
    /// Optional remediation hint explaining how to fix the failure before
    /// re-submitting (e.g. "restore the archived ledger entry").
    pub hint: Option<String>,
    /// Optional structured error detail, e.g. `{"fields": [{field, message}]}`
    /// for validation failures. Serialized verbatim under `details`.
    pub details: Option<serde_json::Value>,
}

impl AppError {
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
            code: None,
            hint: None,
            details: None,
        }
    }

    /// 400 with the given message. Convenience constructor used by handlers
    /// that only need a status and a human-readable reason.
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }

    /// 500 with the given message. The message must not leak internal
    /// details (SQL fragments, file paths); handlers pass a fixed context
    /// string instead.
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, message)
    }

    /// Alias for [`AppError::bad_request`].
    #[allow(non_snake_case)]
    pub fn BadRequest(message: impl Into<String>) -> Self {
        Self::bad_request(message)
    }

    /// Alias for [`AppError::internal`].
    #[allow(non_snake_case)]
    pub fn Internal(message: impl Into<String>) -> Self {
        Self::internal(message)
    }

    /// Builds an error carrying a stable API error code and an optional
    /// remediation hint, used by the transaction simulation preflight to
    /// translate opaque host/contract errors into actionable responses.
    pub fn coded(
        status: StatusCode,
        code: impl Into<String>,
        message: impl Into<String>,
        hint: Option<String>,
    ) -> Self {
        Self {
            status,
            message: message.into(),
            code: Some(code.into()),
            hint,
            details: None,
        }
    }

    /// Constructor carrying a stable machine-readable code with a generic
    /// message and no hint.
    pub fn coded_bad_request(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::coded(StatusCode::BAD_REQUEST, code, message, None)
    }

    /// 422 `validation_failed` error for a single invalid field, shaped as
    /// `{"error": ..., "code": "validation_failed", "details": {"fields":
    /// [{"field": <field>, "message": <message>}]}}`.
    pub fn validation(field: impl Into<String>, message: impl Into<String>) -> Self {
        let field = field.into();
        let message = message.into();
        Self {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            message: format!("{field}: {message}"),
            code: Some("validation_failed".to_string()),
            hint: None,
            details: Some(json!({
                "fields": [{ "field": field, "message": message }]
            })),
        }
    }
}

/// Alias for [`AppError`] used by the modules that predate the rename.
/// Kept so `crate::error::ApiError` imports keep compiling.
pub type ApiError = AppError;

/// Router fallback for paths no route matches, so clients get the usual JSON
/// error body instead of axum's empty 404.
pub async fn route_not_found() -> AppError {
    AppError::coded(
        StatusCode::NOT_FOUND,
        "NOT_FOUND",
        "the requested route does not exist",
        None,
    )
}

/// Router fallback for a known path called with an unsupported method. axum
/// still adds the `Allow` header.
pub async fn method_not_allowed() -> AppError {
    AppError::coded(
        StatusCode::METHOD_NOT_ALLOWED,
        "METHOD_NOT_ALLOWED",
        "the method is not allowed for this route",
        None,
    )
}

impl From<StatusCode> for AppError {
    fn from(status: StatusCode) -> Self {
        let message = status.canonical_reason().unwrap_or("error").to_string();
        Self {
            status,
            message,
            code: None,
            hint: None,
            details: None,
        }
    }
}

/// Typed failure modes for the implied-volatility solver. Each variant maps
/// to a distinct 422 message so `/api/v1/iv` can tell a client *why* a solve
/// failed instead of collapsing every failure into one opaque error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IvError {
    /// The supplied price is at or below the option's intrinsic value, so no
    /// positive implied volatility can reproduce it (IV = 0 limit).
    BelowIntrinsic,
    /// The supplied price exceeds the no-arbitrage upper bound for the given
    /// forward/strike/expiry, so no finite volatility can reproduce it.
    AboveUpperBound,
    /// The price is inside the no-arbitrage bounds but the solver failed to
    /// reach the target tolerance within its iteration budget.
    NoConvergence,
    /// A structurally invalid input: non-finite price/strike/expiry, T <= 0,
    /// or a non-positive strike.
    InvalidInput,
}

impl IvError {
    /// The client-facing message for this failure mode. Kept distinct per
    /// variant so the 422 body is actionable.
    pub fn message(&self) -> &'static str {
        match self {
            IvError::BelowIntrinsic => {
                "price is at or below intrinsic value; implied volatility is undefined"
            }
            IvError::AboveUpperBound => {
                "price exceeds the no-arbitrage upper bound for these parameters"
            }
            IvError::NoConvergence => {
                "implied volatility solver failed to converge for this price"
            }
            IvError::InvalidInput => {
                "invalid input: price, strike and expiry must be finite and positive"
            }
        }
    }
}

impl std::fmt::Display for IvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for IvError {}

impl From<IvError> for AppError {
    fn from(err: IvError) -> Self {
        AppError::new(StatusCode::UNPROCESSABLE_ENTITY, err.message())
    }
}

/// Failure modes of the Black-Scholes pricer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PricingError {
    /// Time to expiry is negative (the option is already past expiry) or not
    /// a finite number.
    InvalidTimeToExpiry,
}

impl std::fmt::Display for PricingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PricingError::InvalidTimeToExpiry => {
                f.write_str("time to expiry must be finite and not negative")
            }
        }
    }
}

impl std::error::Error for PricingError {}

impl From<PricingError> for AppError {
    fn from(err: PricingError) -> Self {
        match err {
            // Every request type expresses time to expiry as `expiry_days`.
            PricingError::InvalidTimeToExpiry => {
                AppError::validation("expiry_days", "must be finite and not negative")
            }
        }
    }
}

/// Rejects the first non-finite (`NaN`, `Infinity`, `-Infinity`) value with
/// the standard validation error.
///
/// JSON bodies cannot carry such values past [`AppJson`], but the request
/// types are also built directly in Rust, and `NaN` slips through ordinary
/// `value <= 0.0` range checks because every comparison with it is false.
pub fn require_finite<'a>(
    fields: impl IntoIterator<Item = (&'a str, f64)>,
) -> Result<(), AppError> {
    match fields.into_iter().find(|(_, value)| !value.is_finite()) {
        Some((field, _)) => Err(AppError::validation(field, NOT_FINITE)),
        None => Ok(()),
    }
}

/// Turns an unexpected sqlx::Error into a 500 whose client-facing message
/// names WHICH operation failed ("failed to load alerts") without leaking
/// the raw database error (table/column names, SQL fragments) into the
/// response body — the raw error still goes to the logs via tracing, for
/// whoever's actually debugging it.
pub fn db_error(context: &str, e: sqlx::Error) -> AppError {
    tracing::error!(error = %e, context, "database operation failed");
    AppError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        format!("failed to {context}"),
    )
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let mut body = json!({ "error": self.message });
        if let Some(code) = self.code {
            body["code"] = json!(code);
        }
        if let Some(hint) = self.hint {
            body["hint"] = json!(hint);
        }
        if let Some(details) = self.details {
            body["details"] = details;
        }
        (self.status, Json(body)).into_response()
    }
}

impl From<QueryRejection> for AppError {
    fn from(rejection: QueryRejection) -> Self {
        AppError::new(rejection.status(), rejection.body_text())
    }
}

/// Drop-in replacement for `axum::extract::Query<T>` whose rejection is a
/// JSON `{"error": "..."}` body via AppError, instead of axum's default
/// plain-text rejection — the only place in this API a malformed request
/// broke the JSON-error-body contract every other handler upholds. Every
/// `Query<T>` extractor in the app should use this instead.
pub struct AppQuery<T>(pub T);

#[axum::async_trait]
impl<S, T> FromRequestParts<S> for AppQuery<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let Query(value) = Query::<T>::from_request_parts(parts, state).await?;
        Ok(AppQuery(value))
    }
}

impl From<JsonRejection> for AppError {
    fn from(rejection: JsonRejection) -> Self {
        // A body that parses as JSON but does not match the request type
        // (unknown/misspelled field, wrong type, missing field) is a client
        // error in the request itself: surface it as 400 in the standard
        // JSON envelope rather than axum's default 422.
        let status = match rejection {
            JsonRejection::JsonDataError(_) => StatusCode::BAD_REQUEST,
            _ => rejection.status(),
        };
        AppError::new(status, rejection.body_text())
    }
}

const NOT_FINITE: &str = "must be a finite number";

/// Deserializes a JSON body, reporting a non-finite number (`NaN`,
/// `Infinity`, `-Infinity`, or a literal such as `1e999` that overflows f64)
/// as a validation error on the offending field. serde_json already refuses
/// these, but as a generic syntax error; every other rejection is unchanged.
async fn parse_json<T, S>(req: Request, state: &S) -> Result<T, AppError>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    let (parts, body) = req.into_parts();
    let bytes = Bytes::from_request(Request::from_parts(parts.clone(), body), state)
        .await
        .map_err(JsonRejection::from)?;
    let req = Request::from_parts(parts, Body::from(bytes.clone()));
    match Json::<T>::from_request(req, state).await {
        Ok(Json(value)) => Ok(value),
        Err(rejection) => Err(match non_finite_field(&rejection, &bytes) {
            Some(field) => AppError::validation(field, NOT_FINITE),
            None => rejection.into(),
        }),
    }
}

/// The path of the field whose value made `rejection` fail, if that value
/// was a non-finite number.
fn non_finite_field(rejection: &JsonRejection, body: &[u8]) -> Option<String> {
    let mut source = std::error::Error::source(rejection);
    let err = loop {
        let current = source?;
        if let Some(err) =
            current.downcast_ref::<serde_path_to_error::Error<serde_json::Error>>()
        {
            break err;
        }
        source = current.source();
    };
    let json_err = err.inner();
    // Only syntax errors: a quoted "NaN" is an ordinary type mismatch.
    let non_finite = json_err.is_syntax()
        && (json_err.to_string().starts_with("number out of range")
            || matches!(
                token_at(body, json_err.line(), json_err.column()),
                b"NaN" | b"Infinity" | b"-Infinity"
            ));
    non_finite.then(|| err.path().to_string())
}

/// The bare (unquoted) token covering a 1-based serde_json error position.
fn token_at(body: &[u8], line: usize, column: usize) -> &[u8] {
    let is_token = |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'+' | b'.');
    let Some(line) = body.split(|b| *b == b'\n').nth(line.saturating_sub(1)) else {
        return &[];
    };
    let at = column.saturating_sub(1).min(line.len());
    let start = at - line[..at].iter().rev().take_while(|b| is_token(b)).count();
    let end = at + line[at..].iter().take_while(|b| is_token(b)).count();
    &line[start..end]
}

/// Drop-in replacement for `axum::extract::Json<T>` whose rejection is a
/// JSON `{"error": "..."}` body via AppError, instead of axum's default
/// plain-text rejection (e.g. "Failed to deserialize the JSON body into
/// the target type: ..."). Every `Json<T>` request-body extractor in the
/// app should use this instead.
pub struct AppJson<T>(pub T);

#[axum::async_trait]
impl<S, T> FromRequest<S> for AppJson<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        parse_json(req, state).await.map(AppJson)
    }
}

/// A JSON request body that is validated via the `validator` crate before
/// the handler ever sees it. On failure it returns a 422 JSON error naming
/// the offending field(s), matching the API's JSON-error-body contract.
pub struct ValidatedJson<T>(pub T);

#[axum::async_trait]
impl<S, T> FromRequest<S> for ValidatedJson<T>
where
    T: DeserializeOwned + validator::Validate,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let value: T = parse_json(req, state).await?;
        value.validate().map_err(|e| {
            let fields: Vec<serde_json::Value> = e
                .field_errors()
                .iter()
                .map(|(field, errors)| {
                    let message = errors
                        .iter()
                        .map(|err| {
                            err.message
                                .as_ref()
                                .map(|m| m.to_string())
                                .unwrap_or_else(|| err.code.to_string())
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    json!({ "field": field, "message": message })
                })
                .collect();
            let detail = fields
                .iter()
                .map(|f| {
                    format!(
                        "{}: {}",
                        f["field"].as_str().unwrap_or(""),
                        f["message"].as_str().unwrap_or("")
                    )
                })
                .collect::<Vec<_>>()
                .join("; ");
            AppError {
                status: StatusCode::UNPROCESSABLE_ENTITY,
                message: if detail.is_empty() {
                    "request validation failed".to_string()
                } else {
                    detail
                },
                code: Some("validation_failed".to_string()),
                hint: None,
                details: Some(json!({ "fields": fields })),
            }
        })?;
        Ok(ValidatedJson(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_error_names_the_operation_without_leaking_the_raw_sqlx_error() {
        let raw = sqlx::Error::RowNotFound;
        let app_err = db_error("load account", raw);

        assert_eq!(app_err.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(app_err.message, "failed to load account");
        // The whole point: the client-facing message must not be a
        // passthrough of sqlx's own Display text ("no rows returned").
        assert!(!app_err.message.contains("row"));
    }

    #[test]
    fn app_error_from_status_code_uses_the_canonical_reason() {
        let app_err: AppError = StatusCode::NOT_FOUND.into();
        assert_eq!(app_err.message, "Not Found");
        assert!(app_err.code.is_none());
        assert!(app_err.hint.is_none());
    }

    #[test]
    fn coded_error_carries_code_and_hint() {
        let app_err = AppError::coded(
            StatusCode::BAD_REQUEST,
            "series_expired",
            "series has expired",
            Some("choose an active series".to_string()),
        );
        assert_eq!(app_err.code.as_deref(), Some("series_expired"));
        assert_eq!(app_err.hint.as_deref(), Some("choose an active series"));
    }

    #[test]
    fn iv_error_maps_to_422_with_distinct_messages() {
        let cases = [
            IvError::BelowIntrinsic,
            IvError::AboveUpperBound,
            IvError::NoConvergence,
            IvError::InvalidInput,
        ];

        let mut messages = std::collections::HashSet::new();
        for err in cases {
            let app_err: AppError = err.into();
            assert_eq!(app_err.status, StatusCode::UNPROCESSABLE_ENTITY);
            assert!(messages.insert(app_err.message), "messages must be distinct");
        }
    }

    async fn rejection<T: DeserializeOwned>(body: &str) -> AppError {
        let req = Request::builder()
            .header("content-type", "application/json")
            .body(Body::from(body.to_owned()))
            .unwrap();
        match AppJson::<T>::from_request(req, &()).await {
            Ok(_) => panic!("accepted {body}"),
            Err(err) => err,
        }
    }

    fn assert_validation_error(err: &AppError, field: &str) {
        assert_eq!(err.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(err.code.as_deref(), Some("validation_failed"));
        let details = err.details.as_ref().unwrap();
        assert_eq!(details["fields"][0]["field"], field);
    }

    const NON_FINITE: [&str; 5] = ["NaN", "Infinity", "-Infinity", "1e999", "-1e999"];

    #[tokio::test]
    async fn non_finite_open_position_fields_are_validation_errors() {
        for value in NON_FINITE {
            for field in ["strike", "expiry_days", "contracts"] {
                let body = r#"{"underlying":"BTC","strike":1.5,"expiry_days":2.5,
                    "option_type":"call","position_type":"long","contracts":3.5}"#;
                let valid = match field {
                    "strike" => "1.5",
                    "expiry_days" => "2.5",
                    _ => "3.5",
                };
                let body = body.replace(valid, value);
                let err = rejection::<crate::positions::OpenPositionRequest>(&body).await;
                assert_validation_error(&err, field);
            }
        }
    }

    #[tokio::test]
    async fn non_finite_payoff_fields_are_validation_errors() {
        for value in NON_FINITE {
            let leg = |strike: &str| {
                format!(
                    r#"{{"option_type":"call","position_type":"long","strike":{strike},"contracts":1,"premium":5}}"#
                )
            };
            let body = format!(r#"{{"legs":[{}],"lo_spot":80,"hi_spot":{value}}}"#, leg("1"));
            let err = rejection::<crate::payoff::PayoffRequest>(&body).await;
            assert_validation_error(&err, "hi_spot");

            let body = format!(r#"{{"legs":[{}],"lo_spot":80,"hi_spot":120}}"#, leg(value));
            let err = rejection::<crate::payoff::PayoffRequest>(&body).await;
            assert_validation_error(&err, "legs[0].strike");
        }
    }

    #[tokio::test]
    async fn non_finite_alert_price_is_a_validation_error() {
        for value in NON_FINITE {
            let body =
                format!(r#"{{"underlying":"XLM","condition":"above","target_price":{value}}}"#);
            let err = rejection::<crate::alerts::CreateAlertRequest>(&body).await;
            assert_validation_error(&err, "target_price");
        }
    }

    #[tokio::test]
    async fn other_json_rejections_are_unchanged() {
        type Alert = crate::alerts::CreateAlertRequest;
        for (body, status) in [
            ("not json at all", StatusCode::BAD_REQUEST),
            (r#"{"underlying":"XLM","target_price":"#, StatusCode::BAD_REQUEST),
            ("{}", StatusCode::UNPROCESSABLE_ENTITY),
            (
                r#"{"underlying":"XLM","condition":"above","target_price":"NaN"}"#,
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
        ] {
            let err = rejection::<Alert>(body).await;
            assert_eq!(err.status, status, "{body}");
            assert!(err.code.is_none(), "{body}");
        }

        let req = Request::builder().body(Body::from("{}")).unwrap();
        let err = AppJson::<Alert>::from_request(req, &()).await.err().unwrap();
        assert_eq!(err.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }

    #[tokio::test]
    async fn finite_bodies_still_parse() {
        let req = Request::builder()
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"underlying":"NaN","condition":"above","target_price":0.15}"#,
            ))
            .unwrap();
        let AppJson(alert) = AppJson::<crate::alerts::CreateAlertRequest>::from_request(req, &())
            .await
            .unwrap();
        assert_eq!(alert.target_price, 0.15);
        assert_eq!(alert.underlying, "NaN");
    }

    #[test]
    fn require_finite_names_the_offending_field() {
        assert!(require_finite([("a", 1.0), ("b", -2.0)]).is_ok());
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let err = require_finite([("a", 1.0), ("b", value)]).unwrap_err();
            assert_validation_error(&err, "b");
        }
    }

    #[test]
    fn invalid_time_to_expiry_is_a_validation_error() {
        assert_validation_error(&PricingError::InvalidTimeToExpiry.into(), "expiry_days");
    }
}
