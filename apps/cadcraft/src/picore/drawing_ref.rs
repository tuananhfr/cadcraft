//! The identities protocol 4 gives pi-core: this window's id, and a file's path hash, which finds a
//! drawing again whose key was never saved into it. The path itself never leaves the computer.

use sha2::{Digest, Sha256};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The first 32 hex digits of the SHA-256 of `path` made absolute, with forward slashes, and
/// lowercased on Windows, whose file names ignore case.
pub fn path_hash(path: &str) -> String {
    let absolute = std::path::absolute(path).map_or_else(|_| path.to_owned(), |absolute| absolute.to_string_lossy().into_owned());
    let normalized = absolute.replace('\\', "/");
    #[cfg(windows)]
    let normalized = normalized.to_lowercase();
    hex(&Sha256::digest(normalized.as_bytes())[..16])
}

/// A new window id: 32 lowercase hex digits.
pub fn window_id() -> String {
    let mut bytes = [0u8; 16];
    if getrandom::fill(&mut bytes).is_err() {
        // It only has to differ from this user's other windows; the drawing key is as random.
        return cadcraft_engine::new_agent_key();
    }
    hex(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_hex_32(text: &str) -> bool {
        text.len() == 32 && text.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
    }

    #[cfg(windows)]
    #[test]
    fn path_hash_ignores_case_and_slashes_on_windows() {
        assert_eq!(path_hash(r"C:\A\b.dwg"), path_hash("c:/a/B.dwg"));
        assert_ne!(path_hash(r"C:\A\b.dwg"), path_hash(r"C:\A\c.dwg"));
    }

    #[test]
    fn path_hash_is_32_hex() {
        let hash = path_hash("/home/an/Nhà A.dwg");
        assert!(is_hex_32(&hash), "{hash}");
        assert_eq!(hash, path_hash("/home/an/Nhà A.dwg"));
        assert_ne!(hash, path_hash("/home/an/Nhà B.dwg"));
        assert!(is_hex_32(&window_id()));
        assert_ne!(window_id(), window_id());
    }
}
