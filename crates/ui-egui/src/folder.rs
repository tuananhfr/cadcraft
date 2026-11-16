//! Showing a folder in the system's file manager (Explorer, Finder, the desktop's), for the folders
//! the user copies files into: installed plot styles and fonts (góp ý 16/11 mục 3 và 13).

use std::path::Path;

/// Open `dir` in the file manager, made first when missing. The opener is waited for off the UI
/// thread.
#[cfg(not(target_arch = "wasm32"))]
pub fn open(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    #[cfg(target_os = "windows")]
    let opener = "explorer";
    #[cfg(target_os = "macos")]
    let opener = "open";
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let opener = "xdg-open";
    let dir = dir.to_path_buf();
    std::thread::Builder::new()
        .name("cadcraft-open-folder".into())
        .spawn(move || {
            if let Err(error) = std::process::Command::new(opener).arg(&dir).status() {
                log::warn!("could not open {}: {error}", dir.display());
            }
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// The web build has no folders to show.
#[cfg(target_arch = "wasm32")]
pub fn open(_dir: &Path) -> Result<(), String> {
    Err("folders can't be opened here".into())
}
