mod common;

use axum::http::StatusCode;
use common::TestApp;

#[tokio::test]
async fn full_login_round_trip_then_me() {
    let app = TestApp::spawn().await;
    let token = app.login().await;

    let (status, body) = app.get_with("/api/v1/auth/me", Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["wallet_address"].as_str().unwrap().starts_with('G'));
}

#[tokio::test]
async fn me_without_token_is_unauthorized() {
    let app = TestApp::spawn().await;
    let (status, body) = app.get("/api/v1/auth/me").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body["error"].as_str().is_some());
}

#[tokio::test]
async fn me_with_garbage_token_is_unauthorized() {
    let app = TestApp::spawn().await;
    let (status, _) = app
        .get_with("/api/v1/auth/me", Some("not-a-real-token"))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn nonce_rejects_malformed_wallet_address() {
    let app = TestApp::spawn().await;
    let (status, _) = app
        .post(
            "/api/v1/auth/nonce",
            serde_json::json!({ "wallet_address": "not-real" }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn padded_wallet_address_signs_in_as_the_clean_address() {
    use data_encoding::BASE64;
    use ed25519_dalek::{Signer, SigningKey};
    use rand::RngCore;

    let app = TestApp::spawn().await;
    let mut seed = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut seed);
    let signing_key = SigningKey::from_bytes(&seed);
    let address =
        zenith_backend::strkey::encode_stellar_public_key(signing_key.verifying_key().as_bytes());

    // Pad differently on each call: both must resolve to the clean address.
    let (status, nonce_resp) = app
        .post(
            "/api/v1/auth/nonce",
            serde_json::json!({ "wallet_address": format!("  {address}") }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let message = nonce_resp["message"].as_str().unwrap();
    let signature = BASE64.encode(&signing_key.sign(message.as_bytes()).to_bytes());

    let (status, body) = app
        .post(
            "/api/v1/auth/verify",
            serde_json::json!({
                "wallet_address": format!("{address}\n"), "message": message, "signature": signature
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["wallet_address"], address);
}

#[tokio::test]
async fn verify_rejects_a_replayed_nonce() {
    use data_encoding::BASE64;
    use ed25519_dalek::{Signer, SigningKey};
    use rand::RngCore;

    let app = TestApp::spawn().await;

    let mut seed = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut seed);
    let signing_key = SigningKey::from_bytes(&seed);
    let address =
        zenith_backend::strkey::encode_stellar_public_key(signing_key.verifying_key().as_bytes());

    let (_, nonce_resp) = app
        .post(
            "/api/v1/auth/nonce",
            serde_json::json!({ "wallet_address": address }),
        )
        .await;
    let message = nonce_resp["message"].as_str().unwrap().to_string();
    let signature = signing_key.sign(message.as_bytes());
    let sig_b64 = BASE64.encode(&signature.to_bytes());

    let verify_body =
        serde_json::json!({ "wallet_address": address, "message": message, "signature": sig_b64 });

    let (first_status, first_body) = app.post("/api/v1/auth/verify", verify_body.clone()).await;
    assert_eq!(first_status, StatusCode::OK);
    assert!(first_body["token"].as_str().is_some());

    let (second_status, _) = app.post("/api/v1/auth/verify", verify_body).await;
    assert_eq!(second_status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn two_logins_get_different_tokens() {
    let app = TestApp::spawn().await;
    let token1 = app.login().await;
    let token2 = app.login().await;
    assert_ne!(token1, token2);
}

#[tokio::test]
async fn verify_rejects_a_signature_from_the_wrong_keypair() {
    use data_encoding::BASE64;
    use ed25519_dalek::{Signer, SigningKey};
    use rand::RngCore;

    let app = TestApp::spawn().await;

    let mut real_seed = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut real_seed);
    let real_key = SigningKey::from_bytes(&real_seed);
    let address =
        zenith_backend::strkey::encode_stellar_public_key(real_key.verifying_key().as_bytes());

    let (_, nonce_resp) = app
        .post(
            "/api/v1/auth/nonce",
            serde_json::json!({ "wallet_address": address }),
        )
        .await;
    let message = nonce_resp["message"].as_str().unwrap().to_string();

    // Sign with a DIFFERENT keypair than the one `address` actually
    // decodes to — a valid, well-formed ed25519 signature, just not one
    // that proves control of this wallet.
    let mut wrong_seed = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut wrong_seed);
    let wrong_key = SigningKey::from_bytes(&wrong_seed);
    let bad_signature = wrong_key.sign(message.as_bytes());
    let bad_sig_b64 = BASE64.encode(&bad_signature.to_bytes());

    let (status, body) = app
        .post(
            "/api/v1/auth/verify",
            serde_json::json!({ "wallet_address": address, "message": message, "signature": bad_sig_b64 }),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body["error"].as_str().unwrap().contains("does not verify"));

    // The nonce is still consumed on the failed attempt (single-use
    // regardless of outcome), so retrying with the SAME nonce — even with
    // the right key this time — must not succeed either.
    let real_signature = real_key.sign(message.as_bytes());
    let real_sig_b64 = BASE64.encode(&real_signature.to_bytes());
    let (retry_status, _) = app
        .post(
            "/api/v1/auth/verify",
            serde_json::json!({ "wallet_address": address, "message": message, "signature": real_sig_b64 }),
        )
        .await;
    assert_eq!(retry_status, StatusCode::UNAUTHORIZED);
}
