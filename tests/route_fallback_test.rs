mod common;

use axum::http::StatusCode;
use common::TestApp;

#[tokio::test]
async fn unknown_routes_return_the_json_error_envelope() {
    let app = TestApp::spawn().await;
    // The second path is inside a nested service, which has its own router.
    for path in ["/api/v1/nope", "/api/v1/admin/tx-forensics/a/b"] {
        let (status, headers, body) = app.get_raw(path, None, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(headers["content-type"], "application/json");
        assert_eq!(body["code"], "NOT_FOUND");
        assert!(body["error"].is_string());
    }
}

#[tokio::test]
async fn wrong_method_returns_the_json_error_envelope() {
    let app = TestApp::spawn().await;

    let (status, body) = app.post("/api/v1/stats", serde_json::json!({})).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(body["code"], "METHOD_NOT_ALLOWED");
    assert!(body["error"].is_string());

    // Behind the rate-limit layer.
    let (status, headers, body) = app.get_raw("/api/v1/positions/open", None, None).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(headers["content-type"], "application/json");
    assert_eq!(headers["allow"], "POST");
    assert_eq!(body["code"], "METHOD_NOT_ALLOWED");
}
