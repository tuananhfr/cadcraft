//! The folders the desktop reads fonts from, as AutoCAD's Fonts folder and support paths (góp ý
//! 16/11 mục 13): font files copied into one are there for every drawing, at every start, with
//! nothing to load by hand.
//!
//! - `Fonts` next to UbotCAD.exe (`C:\Program Files\UbotCAD\Fonts`, made by the installer, which
//!   lets users copy files into it), as AutoCAD's `C:\Program Files\Autodesk\AutoCAD …\Fonts`;
//! - `<settings>/fonts`, where fonts added in Tools ▸ Fonts are kept;
//! - folders the user adds once (Add font folder…), remembered in `<settings>/font-folders.txt`.
//!   AutoCAD's Fonts folders on the computer are offered with one click; they are read only when
//!   the user chooses so.
//!
//! The folders are read at start-up and again when the window comes back to the front: only files
//! added or changed since are read ([`CadApp::scan_font_folders`]).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use cadcraft_fonts::ttf;

use crate::CadApp;

const FONT_EXTENSIONS: &[&str] = &["ttf", "otf", "ttc", "otc", "shx"];
/// The most folders the user may add.
pub const MAX_EXTRA_FOLDERS: usize = 32;
/// The most files read from one folder.
const MAX_FILES_PER_FOLDER: usize = 4096;

#[derive(Default)]
pub struct FontFolders {
    /// `Fonts` next to the program.
    pub program: Option<PathBuf>,
    /// `<settings>/fonts`: the fonts added in Tools ▸ Fonts.
    pub settings: Option<PathBuf>,
    /// Folders the user added, read at every start.
    pub extra: Vec<PathBuf>,
    /// Where [`Self::extra`] is kept (`<settings>/font-folders.txt`).
    pub list_file: Option<PathBuf>,
    /// AutoCAD's Fonts folders on this computer ([`autocad_font_folders`]), offered in Tools ▸ Fonts.
    pub autocad: Vec<PathBuf>,
    /// Each font file read, with the size and time it had: read again only when they change.
    seen: HashMap<PathBuf, (u64, Option<SystemTime>)>,
}

impl FontFolders {
    /// Every folder read, in the order fonts are added (a later one wins a font name): the user's
    /// folders, the program's, then the fonts added in Tools ▸ Fonts.
    pub fn all(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = Vec::new();
        for d in self.extra.iter().chain(self.program.iter()).chain(self.settings.iter()) {
            if !v.iter().any(|x| same_path(x, d)) {
                v.push(d.clone());
            }
        }
        v
    }

    /// Read the remembered folders from [`Self::list_file`].
    pub fn load_list(&mut self) {
        let Some(file) = &self.list_file else { return };
        let Ok(text) = std::fs::read_to_string(file) else { return };
        self.extra = text.lines().map(str::trim).filter(|l| !l.is_empty()).map(PathBuf::from).take(MAX_EXTRA_FOLDERS).collect();
    }

    fn save_list(&self) -> Result<(), String> {
        let Some(file) = &self.list_file else { return Ok(()) };
        let text: String = self.extra.iter().map(|d| format!("{}\n", d.display())).collect();
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(file, text).map_err(|e| format!("{}: {e}", file.display()))
    }

    /// Whether `dir` is one of the folders read.
    pub fn contains(&self, dir: &Path) -> bool {
        self.all().iter().any(|d| same_path(d, dir))
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    a == b || cfg!(windows) && a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}

fn is_font_file(path: &Path) -> bool {
    path.extension().is_some_and(|e| FONT_EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// The font files of a folder, by name.
fn font_files(dir: &Path) -> Vec<(PathBuf, u64, Option<SystemTime>)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<(PathBuf, u64, Option<SystemTime>)> = rd
        .flatten()
        .take(MAX_FILES_PER_FOLDER)
        .filter_map(|e| {
            let path = e.path();
            // Temporary copies being written start with a dot.
            if !is_font_file(&path) || e.file_name().to_string_lossy().starts_with('.') {
                return None;
            }
            let meta = e.metadata().ok().filter(std::fs::Metadata::is_file)?;
            Some((path, meta.len(), meta.modified().ok()))
        })
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

/// AutoCAD's Fonts folders on this computer (`<Program Files>\Autodesk\AutoCAD …\Fonts`), offered
/// in Tools ▸ Fonts for the user to read with one click. Only folder names are looked at here.
pub fn autocad_font_folders() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    for key in ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(v) = std::env::var_os(key).filter(|v| !v.is_empty()) {
            let p = PathBuf::from(v);
            if !roots.iter().any(|r| same_path(r, &p)) {
                roots.push(p);
            }
        }
    }
    let mut out: Vec<PathBuf> = Vec::new();
    for root in roots {
        let Ok(rd) = std::fs::read_dir(root.join("Autodesk")) else { continue };
        let mut products: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with("autocad")))
            .take(64)
            .collect();
        products.sort();
        products.reverse();
        for p in products {
            let fonts = p.join("Fonts");
            if fonts.is_dir() && !out.iter().any(|d| same_path(d, &fonts)) {
                out.push(fonts);
            }
        }
    }
    out
}

impl CadApp {
    /// Read the font folders: the files added or changed since they were last read. The number of
    /// fonts read; the drawing is redrawn when there are any.
    pub fn scan_font_folders(&mut self) -> usize {
        let mut read = 0;
        let mut failed: Option<String> = None;
        for dir in self.fontmgr.folders.all() {
            for (path, len, time) in font_files(&dir) {
                if self.fontmgr.folders.seen.get(&path) == Some(&(len, time)) {
                    continue;
                }
                self.fontmgr.folders.seen.insert(path.clone(), (len, time));
                if len > ttf::MAX_USER_FONT_BYTES as u64 {
                    continue;
                }
                let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
                match crate::fontstore::read_font_file(&path).map_err(|e| e.to_string()).and_then(|bytes| self.restore_font(&name, bytes)) {
                    Ok(()) => read += 1,
                    Err(e) => {
                        log::warn!("font {}: {e}", path.display());
                        failed.get_or_insert(format!("{name}: {e}"));
                    }
                }
            }
        }
        if read > 0 {
            self.fontmgr.report = None;
            self.session.touch();
        }
        if let Some(e) = failed {
            log::info!("some fonts could not be read ({e})");
        }
        read
    }

    /// Read `dir` for fonts at every start from now on (and now).
    pub fn add_font_search_folder(&mut self, dir: PathBuf) {
        if self.fontmgr.folders.contains(&dir) {
            let n = self.scan_font_folders();
            self.after_font_change(crate::tf!("Fonts folder read: {count} new fonts", count = n));
            return;
        }
        if self.fontmgr.folders.extra.len() >= MAX_EXTRA_FOLDERS {
            self.font_add_failed(crate::tf!("At most {count} font folders", count = MAX_EXTRA_FOLDERS));
            return;
        }
        self.fontmgr.folders.extra.push(dir.clone());
        if let Err(e) = self.fontmgr.folders.save_list() {
            self.font_add_failed(crate::tf!("The font folder could not be kept for the next run: {e}", e = e));
        }
        let n = self.scan_font_folders();
        self.after_font_change(crate::tf!("{path}: {count} fonts read; read again at every start", path = dir.display().to_string(), count = n));
    }

    /// Stop reading `dir` at start (fonts already read stay until UbotCAD closes).
    pub fn remove_font_search_folder(&mut self, dir: &Path) {
        self.fontmgr.folders.extra.retain(|d| !same_path(d, dir));
        if let Err(e) = self.fontmgr.folders.save_list() {
            self.font_add_failed(e);
            return;
        }
        self.after_font_change(crate::tf!("{path} is no longer read at start", path = dir.display().to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadcraft_engine::Session;

    #[test]
    fn folders_are_remembered_and_only_changed_files_are_read_again() {
        let root = std::env::temp_dir().join(format!("cadcraft-font-folders-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (program, settings, extra) = (root.join("Fonts"), root.join("settings").join("fonts"), root.join("LPC fonts"));
        for d in [&program, &settings, &extra] {
            std::fs::create_dir_all(d).unwrap();
        }
        let mut app = CadApp::new(Session::new(), crate::Services::default());
        app.fontmgr.folders.program = Some(program.clone());
        app.fontmgr.folders.settings = Some(settings.clone());
        app.fontmgr.folders.list_file = Some(root.join("settings").join("font-folders.txt"));
        // Not fonts: looked at once, not again until they change.
        std::fs::write(program.join("broken.shx"), b"not a font").unwrap();
        std::fs::write(program.join("readme.txt"), b"x").unwrap();
        assert_eq!(app.scan_font_folders(), 0);
        assert_eq!(app.fontmgr.folders.seen.len(), 1);
        app.add_font_search_folder(extra.clone());
        assert_eq!(app.fontmgr.folders.all(), [extra.clone(), program.clone(), settings.clone()]);
        // Kept for the next start.
        let mut next = FontFolders { list_file: app.fontmgr.folders.list_file.clone(), ..FontFolders::default() };
        next.load_list();
        assert_eq!(next.extra, std::slice::from_ref(&extra));
        app.remove_font_search_folder(&extra);
        next.load_list();
        assert!(next.extra.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
