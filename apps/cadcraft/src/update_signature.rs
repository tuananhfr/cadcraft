//! Authenticated desktop release metadata. Only this public key ships to clients.
use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signature, VerifyingKey};
use serde_json::Value;

pub const SCHEMA: &str = "ubotcad-update-v1";
pub const KEY_ID: &str = "ubotcad-ed25519-2026-01";
pub const DOMAIN: &[u8] = b"UbotCAD update manifest v1\n";
pub const MAX_ENVELOPE: usize = 65_536;
pub const MAX_PAYLOAD: usize = 40_000;
pub const PUBLIC_KEY: [u8; 32] = [
    0xe9, 0xa7, 0xdd, 0x9f, 0x1d, 0x45, 0x50, 0xe0, 0xdd, 0x13, 0x98, 0x6d, 0x67, 0x89, 0x36, 0x66, 0xa3, 0xbd, 0xb1, 0x83, 0x3a, 0xe0, 0x4e, 0x5b,
    0x93, 0xac, 0xe4, 0x5b, 0x4f, 0x01, 0xbd, 0xa3,
];

pub fn message(payload: &[u8]) -> Vec<u8> {
    let mut message = Vec::with_capacity(DOMAIN.len().saturating_add(payload.len()));
    message.extend_from_slice(DOMAIN);
    message.extend_from_slice(payload);
    message
}

/// Verify the original UTF-8 bytes before parsing release fields. No unsigned fallback.
pub fn verify(text: &str) -> Result<String, &'static str> {
    if text.len() > MAX_ENVELOPE {
        return Err("Signed update response is too large");
    }
    let envelope: Value = serde_json::from_str(text).map_err(|_| "Invalid signed update JSON")?;
    if envelope.get("schema").and_then(Value::as_str) != Some(SCHEMA) || envelope.get("key_id").and_then(Value::as_str) != Some(KEY_ID) {
        return Err("Unknown update signing key or schema");
    }
    let payload = envelope.get("payload").and_then(Value::as_str).ok_or("Missing update payload")?;
    let signature = envelope.get("signature").and_then(Value::as_str).ok_or("Missing update signature")?;
    if payload.len() > MAX_PAYLOAD.div_ceil(3) * 4 || signature.len() != 88 {
        return Err("Invalid signed update size");
    }
    let payload = STANDARD.decode(payload).map_err(|_| "Invalid payload encoding")?;
    if payload.len() > MAX_PAYLOAD {
        return Err("Update payload is too large");
    }
    let signature = STANDARD.decode(signature).map_err(|_| "Invalid signature encoding")?;
    let signature = Signature::from_slice(&signature).map_err(|_| "Invalid update signature")?;
    let key = VerifyingKey::from_bytes(&PUBLIC_KEY).map_err(|_| "Invalid trusted public key")?;
    key.verify_strict(&message(&payload), &signature).map_err(|_| "Update signature verification failed")?;
    String::from_utf8(payload).map_err(|_| "Update payload is not UTF-8")
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../tests/fixtures/update-signed.json");

    #[test]
    fn accepts_the_cross_language_signed_release() {
        let payload: Value = serde_json::from_str(&verify(FIXTURE).unwrap()).unwrap();
        assert_eq!(payload["product"], "ubotcad");
        assert_eq!(payload["tag_name"], "ubotcad-v0.10.1");
    }

    #[test]
    fn rejects_tampering_unsigned_data_and_unknown_keys() {
        let original: Value = serde_json::from_str(FIXTURE).unwrap();
        for (field, value) in [
            ("key_id", "attacker".to_string()),
            ("schema", "other-product".to_string()),
            ("signature", STANDARD.encode([0_u8; 64])),
            ("payload", STANDARD.encode(b"{\"product\":\"ubotcad\",\"available\":false}")),
            ("payload", "!invalid!".to_string()),
            ("payload", STANDARD.encode(vec![0; MAX_PAYLOAD + 1])),
        ] {
            let mut changed = original.clone();
            changed[field] = Value::String(value);
            assert!(verify(&changed.to_string()).is_err(), "accepted {field}");
        }
        assert!(verify(r#"{"product":"ubotcad","available":false}"#).is_err());
        assert!(verify(&"x".repeat(MAX_ENVELOPE + 1)).is_err());
    }
}
