//! Fuzz target: sign-in message format parsing.
//!
//! The nonce endpoint accepts a `wallet_address` string and constructs a
//! canonical "Sign in to Zenith\nNonce: <hex>" message.  The verify
//! endpoint accepts that message back verbatim.  This target drives the
//! wallet-address validation path (which calls `decode_stellar_public_key`)
//! and the message-structure check independently of any database.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // Interpret the bytes as a potential wallet address string.
    let Ok(addr) = std::str::from_utf8(data) else {
        return;
    };

    // 1. decode_stellar_public_key must never panic on any UTF-8 input.
    let result = zenith_backend::strkey::decode_stellar_public_key(addr);

    // 2. If it looks like a valid G-address, verify the round-trip.
    if let Ok(bytes) = result {
        let re_encoded = zenith_backend::strkey::encode_stellar_public_key(&bytes);
        // A successfully decoded address must re-encode to something that
        // also decodes without error.
        let re_decoded = zenith_backend::strkey::decode_stellar_public_key(&re_encoded)
            .expect("re-encoding a valid pubkey must produce a decodable address");
        assert_eq!(
            bytes, re_decoded,
            "round-trip: original={addr}, re-encoded={re_encoded}"
        );
    }

// 3. The nonce message builder must never panic, must reject addresses
    //    that are empty after trimming, and must build the same message
    //    for a padded address as for the clean one.
    //    The sign-in message builder must reject blank addresses, and must
    //    treat a padded address exactly like the clean one.
    let nonce_hex = "deadbeef00112233445566778899aabb";
let message = zenith_backend::auth::build_auth_nonce_message(addr, nonce_hex);
    if addr.trim().is_empty() {
        assert!(message.is_none(), "whitespace-only address must be rejected");
    } else {
        let clean_message =
            zenith_backend::auth::build_auth_nonce_message(addr.trim(), nonce_hex);
        assert_eq!(message, clean_message, "padded and clean addresses must match");
        assert_eq!(
            message.as_deref(),
            Some("Sign in to Zenith\nNonce: deadbeef00112233445566778899aabb")
        );
    }
    let built = zenith_backend::auth::build_nonce_message(addr, nonce_hex);
    let clean = addr.trim();
    if clean.is_empty() {
        assert!(built.is_err(), "blank address must be rejected");
    } else {
        let built = built.expect("non-blank address must build a message");
        assert_eq!(built.wallet_address, clean);
        assert_eq!(built.message, format!("Sign in to Zenith\nNonce: {nonce_hex}"));
    }
});
