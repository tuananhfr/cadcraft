//! A one-time connection attempt per user settings directory, never a credential.
use std::fs::{self, OpenOptions};
use std::path::Path;

/// Claim before launching the browser, so cancellation or failure cannot cause a restart loop.
pub(super) fn claim(dir: &Path) -> bool {
    if let Err(error) = fs::create_dir_all(dir) {
        log::warn!("automatic account connection unavailable: {error}");
        return false;
    }
    match OpenOptions::new().write(true).create_new(true).open(dir.join("account-connect-attempted-v2")) {
        Ok(_) => true,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => false,
        Err(error) => {
            log::warn!("automatic account connection unavailable: {error}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_is_claimed_once_and_does_not_change_other_user_files() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("settings");
        assert!(claim(&dir));
        fs::write(dir.join("drawing.dwg"), "user drawing").unwrap();
        assert!(!claim(&dir));
        assert_eq!(fs::read_to_string(dir.join("drawing.dwg")).unwrap(), "user drawing");
    }

    #[test]
    fn unwritable_settings_do_not_enable_repeated_browser_launches() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("not-a-directory");
        fs::write(&file, "preserve").unwrap();
        assert!(!claim(&file));
        assert_eq!(fs::read_to_string(file).unwrap(), "preserve");
    }
}
