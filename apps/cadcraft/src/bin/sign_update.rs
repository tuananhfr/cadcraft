//! Offline signing tool: private key files are never copied into release bundles.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]
#[path = "../update_signature.rs"]
mod update_signature;

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signer, SigningKey, pkcs8::DecodePrivateKey};
use serde_json::json;

fn sign(key_file: &Path, input: &Path, output: &Path) -> Result<(), String> {
    if output.exists() || output == input || output == key_file {
        return Err("Signing output must be a new file, distinct from input and key".into());
    }
    let size = fs::metadata(key_file).map_err(|_| "Cannot read signing key")?.len();
    if size > 16_384 {
        return Err("Invalid signing key size".into());
    }
    let pem = fs::read_to_string(key_file).map_err(|_| "Cannot read signing key")?;
    let key = SigningKey::from_pkcs8_pem(&pem).map_err(|_| "Expected an Ed25519 PKCS#8 private key")?;
    if key.verifying_key().to_bytes() != update_signature::PUBLIC_KEY {
        return Err("Signing key does not match the public key trusted by UbotCAD".into());
    }
    if fs::metadata(input).map_err(|_| "Cannot read update manifest")?.len() > update_signature::MAX_PAYLOAD as u64 {
        return Err("Update manifest is too large".into());
    }
    let payload = fs::read(input).map_err(|_| "Cannot read update manifest")?;
    if payload.len() > update_signature::MAX_PAYLOAD {
        return Err("Update manifest is too large".into());
    }
    let value: serde_json::Value = serde_json::from_slice(&payload).map_err(|_| "Invalid update manifest JSON")?;
    if value.get("product").and_then(serde_json::Value::as_str) != Some("ubotcad") {
        return Err("Refusing to sign another product's manifest".into());
    }
    let signature = key.sign(&update_signature::message(&payload));
    let envelope = json!({"schema": update_signature::SCHEMA, "key_id": update_signature::KEY_ID,
        "payload": STANDARD.encode(&payload), "signature": STANDARD.encode(signature.to_bytes())});
    let encoded = serde_json::to_string_pretty(&envelope).map_err(|_| "Cannot encode signed manifest")? + "\n";
    update_signature::verify(&encoded)?;
    let mut file = OpenOptions::new().write(true).create_new(true).open(output).map_err(|_| "Cannot create signing output")?;
    file.write_all(encoded.as_bytes()).map_err(|_| "Cannot write signed manifest")?;
    Ok(())
}

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let result = match args.as_slice() {
        [key, input, output] => sign(Path::new(key), Path::new(input), Path::new(output)),
        _ => Err("Usage: ubotcad-sign-update KEY_FILE INPUT_JSON NEW_OUTPUT_JSON".into()),
    };
    if let Err(message) = result {
        eprintln!("{message}");
        std::process::exit(1);
    }
    println!("Signed update manifest prepared; no files uploaded.");
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::pkcs8::EncodePrivateKey;

    #[test]
    fn refuses_a_different_signing_key_without_modifying_it() {
        let dir = tempfile::tempdir().unwrap();
        let key_path = dir.path().join("key.pem");
        let input = dir.path().join("latest.json");
        let output = dir.path().join("signed.json");
        let key = SigningKey::from_bytes(&[7; 32]);
        let pem = key.to_pkcs8_pem(Default::default()).unwrap();
        fs::write(&key_path, pem.as_bytes()).unwrap();
        fs::write(&input, r#"{"product":"ubotcad","available":false}"#).unwrap();
        assert!(sign(&key_path, &input, &output).unwrap_err().contains("does not match"));
        assert!(!output.exists());
        assert_eq!(fs::read_to_string(&key_path).unwrap(), pem.as_str());
        fs::write(&output, "existing output").unwrap();
        assert!(sign(&key_path, &input, &output).is_err());
        assert_eq!(fs::read_to_string(&output).unwrap(), "existing output");
    }
}
