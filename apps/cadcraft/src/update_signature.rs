//! Authenticated desktop release metadata. Only this public key ships to clients.
use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signature, VerifyingKey};
use serde_json::Value;

pub const SCHEMA: &str = "ubotcad-update-v1";
pub const KEY_ID: &str = "ubotcad-ed25519-2026-02";
pub const DOMAIN: &[u8] = b"UbotCAD update manifest v1\n";
pub const MAX_ENVELOPE: usize = 65_536;
pub const MAX_PAYLOAD: usize = 40_000;
pub const PUBLIC_KEY: [u8; 32] = [
    0x2f, 0x03, 0x75, 0xe6, 0xa8, 0xab, 0xd3, 0xcc, 0x50, 0xd7, 0x52, 0x9b, 0x16, 0xd8, 0xdb, 0x7b, 0x0d, 0x10, 0x4b, 0x7e, 0xe7, 0x24, 0x41, 0x12,
    0xb7, 0x26, 0x91, 0x57, 0x17, 0x67, 0x3d, 0xa4,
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
