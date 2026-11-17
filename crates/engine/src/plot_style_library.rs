//! The plot style tables installed on this computer (góp ý 16/11 mục 3), as AutoCAD's "Plot
//! Styles" folder: `.ctb`/`.stb` files in folders, installed once and usable by every drawing
//! (see `cadcraft_doc::plot_style_table`). Copying files into a folder installs them: the app
//! reads the folders again when its window comes back to the front ([`reload_if_changed`]), and
//! Import in the Plot Style Manager copies files into the install folder. The drawing only keeps
//! the table's name.
//!
//! The folders are the app's to choose. On the desktop: `Plot Styles` next to UbotCAD.exe (made by
//! the installer, as AutoCAD's), `<settings>/Plot Styles`, and the Plot Styles folders AutoCAD keeps
//! for this user (`%APPDATA%\Autodesk\<product>\<release>\<language>\Plotters\Plot Styles`), so the
//! tables a user already set up for AutoCAD are there with no step at all. The first folder that
//! can be written is where Import installs. The web build has none, and its tables stay in each
//! drawing.

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};

use cadcraft_doc::{MAX_LIBRARY_TABLES, MAX_TABLE_FILE, PlotStyleTable};

/// The name of the folder in the settings folder (and next to the program).
pub const FOLDER: &str = "Plot Styles";

/// The most folders read (each is listed when the window comes to the front).
const MAX_FOLDERS: usize = 16;

#[derive(Clone, Default)]
struct Folders {
    /// Where Import installs: the first folder that can be written.
    install: Option<PathBuf>,
    /// Every folder read, the install folder first; an earlier folder's table wins a name.
    read: Vec<PathBuf>,
}

static FOLDERS: RwLock<Folders> = RwLock::new(Folders { install: None, read: Vec::new() });
/// What the folders held when last read ([`stamp`]).
static STAMP: Mutex<Option<u64>> = Mutex::new(None);

fn folders() -> Folders {
    match FOLDERS.read() {
        Ok(g) => g.clone(),
        Err(p) => p.into_inner().clone(),
    }
}

fn set_folders(f: Folders) {
    match FOLDERS.write() {
        Ok(mut g) => *g = f,
        Err(p) => *p.into_inner() = f,
    }
}

/// The folder Import installs tables into, if the app has one.
pub fn dir() -> Option<PathBuf> {
    folders().install
}

/// Every folder tables are read from, the install folder first.
pub fn dirs() -> Vec<PathBuf> {
    folders().read
}

/// Use `dir` (made when missing) as the only folder and read it. The number of tables read.
pub fn set_dir(dir: Option<PathBuf>) -> usize {
    match dir {
        Some(d) => set_dirs(vec![d], Vec::new()),
        None => set_dirs(Vec::new(), Vec::new()),
    }
}

/// Use these folders and read them. `install` are the folders Import may write to, in order of
/// preference (each is made when missing; the first that can be written is used, and every one
/// that exists is read); `extra` are folders only read (AutoCAD's). The number of tables read.
pub fn set_dirs(install: Vec<PathBuf>, extra: Vec<PathBuf>) -> usize {
    let mut f = Folders::default();
    for d in install {
        if let Err(e) = std::fs::create_dir_all(&d) {
            log::info!("no plot styles folder {}: {e}", d.display());
        }
        if f.install.is_none() && writable(&d) {
            f.install = Some(d.clone());
        }
        if d.is_dir() {
            push_folder(&mut f.read, d);
        }
    }
    for d in extra {
        if d.is_dir() {
            push_folder(&mut f.read, d);
        }
    }
    // The install folder is read first: what Import installed wins a name.
    if let Some(i) = &f.install
        && let Some(at) = f.read.iter().position(|d| same_path(d, i))
    {
        let d = f.read.remove(at);
        f.read.insert(0, d);
    }
    set_folders(f);
    reload()
}

fn push_folder(v: &mut Vec<PathBuf>, d: PathBuf) {
    if v.len() < MAX_FOLDERS && !v.iter().any(|x| same_path(x, &d)) {
        v.push(d);
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    a == b || cfg!(windows) && a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}

/// Whether files can be made in `dir` (Program Files needs the installer's permission).
fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".ubotcad-write-test-{}", std::process::id()));
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(f) => {
            drop(f);
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let _ = std::fs::remove_file(&probe);
            false
        }
        Err(_) => false,
    }
}

/// The subfolders of `p`, newest name first, at most 256.
fn subdirs(p: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(p) else { return Vec::new() };
    let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).take(256).collect();
    v.sort();
    v.reverse();
    v
}

/// The Plot Styles folders AutoCAD keeps for this user under `appdata` (`%APPDATA%` on Windows):
/// `Autodesk\<product>\<release>\<language>\Plotters\Plot Styles`, the newest product first. These
/// hold the user's own tables; nothing of the AutoCAD program is read.
pub fn autocad_folders(appdata: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for product in subdirs(&appdata.join("Autodesk")) {
        // AutoCAD and its verticals (AutoCAD Architecture, Civil 3D…); never Revit and the like.
        let name = product.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !(name.starts_with("autocad") || name.starts_with("civil")) {
            continue;
        }
        for release in subdirs(&product) {
            for language in subdirs(&release) {
                let d = language.join("Plotters").join(FOLDER);
                if d.is_dir() && out.len() < MAX_FOLDERS {
                    out.push(d);
                }
            }
        }
    }
    out
}

/// Whether `name` is a plot style table's file name.
pub fn is_table_file(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.ends_with(".ctb") || n.ends_with(".stb")
}

/// The table in file `path`, named after the file (as page setups name tables).
fn read_table(path: &Path) -> Option<PlotStyleTable> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_TABLE_FILE as u64 {
        return None;
    }
    let file = path.file_name()?.to_string_lossy().into_owned();
    let bytes = std::fs::read(path).ok()?;
    match PlotStyleTable::from_file_bytes(&file, &bytes) {
        Ok(mut t) => {
            t.name = file;
            Some(t)
        }
        Err(e) => {
            log::warn!("plot style table {}: {e}", path.display());
            None
        }
    }
}

/// The table files in a folder, by name.
fn files(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| is_table_file(&n.to_string_lossy())))
        .take(MAX_LIBRARY_TABLES * 2)
        .collect();
    v.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    v
}

/// What the folders hold: each table file's name, size and time.
fn stamp(dirs: &[PathBuf]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for d in dirs {
        d.hash(&mut h);
        for p in files(d) {
            p.hash(&mut h);
            if let Ok(m) = std::fs::metadata(&p) {
                m.len().hash(&mut h);
                if let Ok(t) = m.modified() {
                    t.hash(&mut h);
                }
            }
        }
    }
    h.finish()
}

fn set_stamp(v: Option<u64>) {
    match STAMP.lock() {
        Ok(mut g) => *g = v,
        Err(p) => *p.into_inner() = v,
    }
}

fn last_stamp() -> Option<u64> {
    match STAMP.lock() {
        Ok(g) => *g,
        Err(p) => *p.into_inner(),
    }
}

/// Read the folders again (after files were copied into them). The number of tables read.
pub fn reload() -> usize {
    let dirs = dirs();
    set_stamp(Some(stamp(&dirs)));
    let mut tables: Vec<PlotStyleTable> = Vec::new();
    'folders: for d in &dirs {
        for p in files(d) {
            if tables.len() >= MAX_LIBRARY_TABLES {
                break 'folders;
            }
            let Some(name) = p.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
            // An earlier folder's table of the same name wins.
            if tables.iter().any(|t| t.name.eq_ignore_ascii_case(&name)) {
                continue;
            }
            if let Some(t) = read_table(&p) {
                tables.push(t);
            }
        }
    }
    let n = tables.len();
    cadcraft_doc::set_plot_style_library(tables);
    n
}

/// Read the folders again if a table file was added, changed or removed since they were last
/// read: the app calls it when its window comes back to the front, so files copied in Explorer
/// are there with no Reload. The number of tables read, or `None` when nothing changed.
pub fn reload_if_changed() -> Option<usize> {
    let dirs = dirs();
    if dirs.is_empty() || last_stamp() == Some(stamp(&dirs)) {
        return None;
    }
    Some(reload())
}

/// Install a table file (its bytes and file name): checked, written into the install folder
/// (replacing a file of the same name) and read. The installed table.
pub fn install(file_name: &str, bytes: &[u8]) -> Result<PlotStyleTable, String> {
    let dir = dir().ok_or("there is no plot styles folder that can be written here")?;
    let file = Path::new(file_name.trim()).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if !is_table_file(&file) {
        return Err(format!("`{file_name}` is not a .ctb or .stb file"));
    }
    if bytes.len() > MAX_TABLE_FILE {
        return Err("the plot style table file is too large".into());
    }
    let mut t = PlotStyleTable::from_file_bytes(&file, bytes)?;
    t.name = file.clone();
    let path = dir.join(&file);
    let tmp = dir.join(format!("{file}.cadcraft-tmp"));
    std::fs::write(&tmp, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    if let Err(e) = std::fs::rename(&tmp, &path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{}: {e}", path.display()));
    }
    reload();
    Ok(t)
}

/// The file of installed table `name`: the first folder's that has it.
pub fn file_of(name: &str) -> Option<PathBuf> {
    let name = name.trim();
    dirs().iter().find_map(|d| files(d).into_iter().find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name))))
}

/// Remove the installed table `name` (its file in the install folder). Whether there was one; an
/// error for a table in a folder only read (AutoCAD's), which is the user's to change there.
pub fn uninstall(name: &str) -> Result<bool, String> {
    let Some(path) = file_of(name) else { return Ok(false) };
    let in_install = dir().is_some_and(|d| path.parent().is_some_and(|p| same_path(p, &d)));
    if !in_install {
        return Err(format!("{path} is in a folder UbotCAD only reads; delete the file there", path = path.display()));
    }
    std::fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    reload();
    Ok(true)
}
