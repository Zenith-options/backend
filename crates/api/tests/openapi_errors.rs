//! Keeps the error responses in `openapi.json` in step with `ErrorBody`.

use std::collections::BTreeSet;

use api::error::{ErrorBody, ErrorDetail, FieldError};
use serde_json::Value;

const ERROR_REF: &str = "#/components/schemas/Error";

fn spec() -> Value {
    serde_json::from_str(include_str!("../../../openapi.json")).unwrap()
}

fn keys(value: &Value) -> BTreeSet<&str> {
    value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect()
}

#[test]
fn every_operation_uses_the_shared_error_schema() {
    let spec = spec();
    for (path, item) in spec["paths"].as_object().unwrap() {
        for (method, operation) in item.as_object().unwrap() {
            let responses = operation["responses"].as_object().unwrap();
            for required in ["400", "500"] {
                assert!(
                    responses.contains_key(required),
                    "{method} {path}: {required}"
                );
            }
            for (status, response) in responses {
                if status.starts_with('4') || status.starts_with('5') {
                    assert_eq!(
                        response["content"]["application/json"]["schema"]["$ref"], ERROR_REF,
                        "{method} {path}: {status}"
                    );
                }
            }
        }
    }
}

#[test]
fn error_schema_matches_the_serialized_envelope() {
    let body = serde_json::to_value(ErrorBody {
        error: ErrorDetail {
            code: "VALIDATION_ERROR".into(),
            message: "Validation failed".into(),
            fields: vec![FieldError {
                field: "limit".into(),
                reason: "too large".into(),
            }],
        },
    })
    .unwrap();

    let spec = spec();
    let schema = &spec["components"]["schemas"]["Error"]["properties"];
    assert_eq!(keys(schema), keys(&body));
    let detail = &schema["error"]["properties"];
    assert_eq!(keys(detail), keys(&body["error"]));
    let field = &detail["fields"]["items"]["properties"];
    assert_eq!(keys(field), keys(&body["error"]["fields"][0]));
}
