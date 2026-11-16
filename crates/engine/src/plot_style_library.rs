//! The plot style tables installed on this computer (góp ý 16/11 mục 3), as AutoCAD's "Plot
//! Styles" folder: `.ctb`/`.stb` files in one folder, installed once and usable by every drawing
//! (see `cadcraft_doc::plot_style_table`). Copying files into the folder and choosing Reload, or
//! Import in the Plot Style Manager, installs them; the drawing only keeps the table's name.
//!
//! The folder is the app's to choose (`<settings>/Plot Styles` on the desktop); the web build has
//! none, and its tables stay in each drawing.

use std::path::{Path, PathBuf};
use std::sync::RwLock;

use cadcraft_doc::{MAX_LIBRARY_TABLES, MAX_TABLE_FILE, PlotStyleTable};

/// The name of the folder in the settings folder.
pub const FOLDER: &str = "Plot Styles";

static DIR: RwLock<Option<PathBuf>> = RwLock::new(None);

/// The folder installed tables are kept in, if the app has one.
pub fn dir() -> Option<PathBuf> {
    match DIR.read() {
        Ok(g) => g.clone(),
        Err(p) => p.into_inner().clone(),
    }
}

/// Use `dir` (made when missing) as the installed tables' folder and read them. The number read.
pub fn set_dir(dir: Option<PathBuf>) -> usize {
    if let Some(d) = &dir
        && let Err(e) = std::fs::create_dir_all(d)
    {
        log::warn!("no plot styles folder {}: {e}", d.display());
    }
    match DIR.write() {
        Ok(mut g) => *g = dir,
        Err(p) => *p.into_inner() = dir,
    }
    reload()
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

/// The table files in the folder, by name.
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

/// Read the folder again (after files were copied into it). The number of tables read.
pub fn reload() -> usize {
    let tables: Vec<PlotStyleTable> = dir().map(|d| files(&d).iter().filter_map(|p| read_table(p)).collect()).unwrap_or_default();
    let n = tables.len().min(MAX_LIBRARY_TABLES);
    cadcraft_doc::set_plot_style_library(tables);
    n
}

/// Install a table file (its bytes and file name): checked, written into the folder (replacing a
/// file of the same name) and read. The installed table.
pub fn install(file_name: &str, bytes: &[u8]) -> Result<PlotStyleTable, String> {
    let dir = dir().ok_or("there is no plot styles folder here")?;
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
    std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))?;
    reload();
    Ok(t)
}

/// Remove the installed table `name` (its file). Whether there was one.
pub fn uninstall(name: &str) -> Result<bool, String> {
    let Some(dir) = dir() else { return Ok(false) };
    let Some(path) = files(&dir).into_iter().find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name.trim()))) else {
        return Ok(false);
    };
    std::fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    reload();
    Ok(true)
}
