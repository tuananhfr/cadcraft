//! Where this computer's pi-core device token is kept: Windows Credential Manager, else an
//! owner-only file in the settings folder (decision 10).
//!
//! The token is stored with the address that issued it, so it is only ever sent back there.

use serde::{Deserialize, Serialize};

/// Larger than any record this app writes; a bigger one is not ours.
const MAX_RECORD_BYTES: usize = 4096;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    pub server: String,
    pub token: String,
    /// The pi-core account it belongs to, for the dialog.
    pub email: String,
}

/// pi-core tokens are base64url (`newSecretToken`); anything else could split the `Authorization` header.
pub fn valid_token(token: &str) -> bool {
    (16..=256).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn parse(text: &str) -> Result<Device, String> {
    if text.len() > MAX_RECORD_BYTES {
        return Err("the stored pi-core token is too large".into());
    }
    let device: Device = serde_json::from_str(text).map_err(|e| format!("the stored pi-core token is damaged: {e}"))?;
    if !valid_token(&device.token) {
        return Err("the stored pi-core token is damaged".into());
    }
    Ok(device)
}

fn record(device: &Device) -> Result<String, String> {
    let text = serde_json::to_string(device).map_err(|e| e.to_string())?;
    if text.len() > MAX_RECORD_BYTES {
        return Err("the pi-core token is too large to keep".into());
    }
    Ok(text)
}

pub trait TokenStore: Send + Sync {
    fn load(&self) -> Result<Option<Device>, String>;
    fn save(&self, device: &Device) -> Result<(), String>;
    /// Forgetting a token that is not there succeeds.
    fn clear(&self) -> Result<(), String>;
}

/// `<settings dir>/picore-token.json`, readable by its owner only. Windows uses Credential
/// Manager instead; its tests use this file.
#[cfg(any(not(windows), test))]
pub struct FileStore {
    path: std::path::PathBuf,
}

#[cfg(any(not(windows), test))]
impl FileStore {
    pub fn new(path: std::path::PathBuf) -> Self {
        FileStore { path }
    }
}

#[cfg(any(not(windows), test))]
impl TokenStore for FileStore {
    fn load(&self) -> Result<Option<Device>, String> {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => parse(&text).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn save(&self, device: &Device) -> Result<(), String> {
        use std::io::Write;
        let text = record(device)?;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        // Written beside and renamed over, so a crash never leaves half a token; the mode is set at
        // creation, so the token is never readable by others, not even briefly.
        let partial = self.path.with_extension("json.partial");
        let _ = std::fs::remove_file(&partial);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let written = options.open(&partial).and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()
        });
        let saved = written.and_then(|()| std::fs::rename(&partial, &self.path));
        if saved.is_err() {
            let _ = std::fs::remove_file(&partial);
        }
        saved.map_err(|e| e.to_string())
    }

    fn clear(&self) -> Result<(), String> {
        match std::fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

/// Windows Credential Manager.
#[cfg(windows)]
pub struct KeyringStore(keyring::Entry);

#[cfg(windows)]
impl KeyringStore {
    pub fn open() -> Result<Self, String> {
        keyring::Entry::new("UbotCAD pi-core", "device-v1").map(Self).map_err(|e| e.to_string())
    }
}

#[cfg(windows)]
impl TokenStore for KeyringStore {
    fn load(&self) -> Result<Option<Device>, String> {
        match self.0.get_password() {
            Ok(text) => parse(&text).map(Some),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn save(&self, device: &Device) -> Result<(), String> {
        self.0.set_password(&record(device)?).map_err(|e| e.to_string())
    }

    fn clear(&self) -> Result<(), String> {
        match self.0.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_store_roundtrip_and_clear() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings").join("picore-token.json");
        let store = FileStore::new(path.clone());
        assert_eq!(store.load().unwrap(), None);
        store.clear().unwrap();
        let device = Device {
            server: "https://pi-core.example".into(),
            token: "Q2hhbmdlZC1ieS10aGUtc2VydmVyLW9ubHktb25jZQA".into(),
            email: "an@example.com".into(),
        };
        store.save(&device).unwrap();
        assert_eq!(store.load().unwrap(), Some(device.clone()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600, "only the user reads the token");
        }
        let other = Device { token: "b".repeat(43), ..device };
        store.save(&other).unwrap();
        assert_eq!(store.load().unwrap(), Some(other));
        store.clear().unwrap();
        assert_eq!(store.load().unwrap(), None);
        assert!(!path.exists());

        std::fs::write(&path, r#"{"server":"https://pi-core.example","token":"not a token\r\nX: y","email":""}"#).unwrap();
        assert!(store.load().is_err(), "a token that is not one never reaches a request header");
        #[cfg(windows)]
        let _: fn() -> Result<KeyringStore, String> = KeyringStore::open;
    }
}
