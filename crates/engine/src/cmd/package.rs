//! PACKAGE.MANIFEST: the drawing package a drawing needs to open elsewhere as it does here, for
//! UbotCAD Cloud (spec 03 "UbotCAD Distributed Cloud"): the root drawing, its xrefs with the
//! xrefs nested in them, the fonts, plot style tables and raster images it uses, units, file
//! hashes, and what keeps the package from being published as one piece.
//!
//! The package root is the root drawing's folder. Every dependency gets a package path relative
//! to it ('/' separators); a stored xref path that climbs out of the root (`..\..\x.dwg`) is
//! refused (`PATH_TRAVERSAL`), as is a circular reference (`XREF_CIRCULAR`). Nested xref files are
//! read from disk within the limits an xref load has; nothing in the drawing changes. On the web
//! there are no files to follow, so xrefs are listed as stored with `unavailable`.
//!
//! The JSON is `ubotcad.drawing-package/0.1`, a proposal until the Cloud service's contract is
//! signed (S0/WP1).

use std::path::{Path, PathBuf};

use cadcraft_doc::{Drawing, EntityKind, EntityStore, MAX_BLOCK_DEPTH};
use serde_json::{Value, json};

use super::blocks::xref::load;
use super::*;
use crate::{Result, Session};

/// The manifest's schema id.
pub const SCHEMA: &str = "ubotcad.drawing-package/0.1";

/// Most xref files (nested ones included) one manifest follows.
const MAX_FILES: usize = 1000;
/// Largest xref file read.
#[cfg(not(target_arch = "wasm32"))]
const MAX_FILE_BYTES: u64 = 512 << 20;
/// Most bytes read from xref files for one manifest.
#[cfg(not(target_arch = "wasm32"))]
const MAX_TOTAL_BYTES: u64 = 1 << 30;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("package.manifest", "Drawing Package Manifest", run_manifest)
            .params(
                "{} → {schema, root: {name, path, packagePath, sha256, bytes, dirty, version, units}, xrefs: [{id, parent, depth, name, type, storedPath, packagePath, foundAt, status, sha256, bytes, units}], fonts: [{style, font, bigFont, used, state, with}], plotStyles: [{layout, table, source}], images: [{path, embedded, count}], issues: [{code, severity: info|warn|block, qa?, subject, message}], valid}",
            )
            .noundo(),
    ]
}

fn run_manifest(s: &mut Session, _p: &Value) -> Result<Value> {
    manifest(s)
}

/// One finding about the package.
struct Issue {
    code: &'static str,
    severity: &'static str,
    /// The QA registry case the finding answers (05_QA_Registry.csv).
    qa: Option<&'static str>,
    subject: String,
    message: String,
}

impl Issue {
    fn new(code: &'static str, severity: &'static str, subject: impl Into<String>, message: impl Into<String>) -> Self {
        let qa = match code {
            "XREF_MISSING" => Some("UB003"),
            "XREF_CIRCULAR" => Some("UB004"),
            "PATH_TRAVERSAL" => Some("UB011"),
            _ => None,
        };
        Issue { code, severity, qa, subject: subject.into(), message: message.into() }
    }

    fn json(&self) -> Value {
        let mut v = json!({ "code": self.code, "severity": self.severity, "subject": self.subject, "message": self.message });
        if let Some(qa) = self.qa {
            v["qa"] = json!(qa);
        }
        v
    }
}

/// Where a stored path puts a file in the package: `Ok(parts)` relative to the package root,
/// `Err(Absolute)` for a drive, root, network or URL path, `Err(Outside)` when its `..` climb
/// above the package root. `dir` is the package folder of the drawing that stores the path.
pub(crate) fn package_path(dir: &[String], stored: &str) -> std::result::Result<Vec<String>, Placement> {
    let s = stored.trim();
    let bytes = s.as_bytes();
    let drive = bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic();
    if drive || s.starts_with(['/', '\\']) || s.contains("://") {
        return Err(Placement::Absolute);
    }
    let mut parts = dir.to_vec();
    for part in s.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop().ok_or(Placement::Outside)?;
            }
            p => parts.push(p.to_string()),
        }
    }
    // `a/..` names the folder itself, not a file in it.
    if parts.is_empty() {
        return Err(Placement::Outside);
    }
    Ok(parts)
}

/// Why a stored path has no place in the package.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Placement {
    Absolute,
    Outside,
}

/// One xref in the package graph.
struct Node {
    parent: Option<usize>,
    depth: usize,
    name: String,
    overlay: bool,
    stored: String,
    package_path: Option<String>,
    found_at: Option<String>,
    status: &'static str,
    sha256: Option<String>,
    bytes: Option<u64>,
    units: Option<i64>,
}

impl Node {
    fn json(&self, id: usize) -> Value {
        json!({
            "id": id,
            "parent": self.parent,
            "depth": self.depth,
            "name": self.name,
            "type": if self.overlay { "Overlay" } else { "Attach" },
            "storedPath": self.stored,
            "packagePath": self.package_path,
            "foundAt": self.found_at,
            "status": self.status,
            "sha256": self.sha256,
            "bytes": self.bytes,
            "units": self.units,
        })
    }
}

/// What one manifest walk has used and found so far.
struct Walk {
    nodes: Vec<Node>,
    issues: Vec<Issue>,
    /// The files being walked, outermost first (a file already here is a circular reference).
    chain: Vec<PathBuf>,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    read: u64,
}

/// The xrefs a drawing attaches itself (not the `xref|name` blocks that came with them).
fn own_xrefs(d: &Drawing) -> Vec<(String, String, bool)> {
    d.blocks
        .values()
        .filter(|b| !b.name.contains('|'))
        .filter_map(|b| b.xref_path.as_ref().map(|p| (b.name.clone(), p.clone(), b.xref_overlay)))
        .collect()
}

/// List the xrefs of drawing `d` (saved at `host`, at package folder `dir`) and, natively, the
/// xrefs nested in their files.
fn walk(w: &mut Walk, d: &Drawing, host: Option<&Path>, dir: Option<&[String]>, parent: Option<usize>, depth: usize) {
    for (name, stored, overlay) in own_xrefs(d) {
        let id = w.nodes.len();
        let subject = if parent.is_some() { format!("{} > {name}", w.nodes[parent.unwrap_or(0)].name) } else { name.clone() };
        let mut node = Node {
            parent,
            depth,
            name: name.clone(),
            overlay,
            stored: stored.clone(),
            package_path: None,
            found_at: None,
            status: "missing",
            sha256: None,
            bytes: None,
            units: None,
        };
        // Where the stored path puts the file in the package.
        let in_package = dir.map(|dir| package_path(dir, &stored));
        match &in_package {
            Some(Err(Placement::Absolute)) => w.issues.push(Issue::new(
                "PATH_ABSOLUTE",
                "warn",
                &subject,
                format!("{stored}: an absolute path does not travel with the package; store it relative to the drawing"),
            )),
            Some(Err(Placement::Outside)) => {
                // Refused, not followed: the package never reads a file it may not contain.
                w.issues.push(Issue::new("PATH_TRAVERSAL", "block", &subject, format!("{stored}: the path leaves the package folder")));
                node.status = "refused";
                w.nodes.push(node);
                continue;
            }
            _ => {}
        }
        let in_package = in_package.and_then(std::result::Result::ok);
        node.package_path = in_package.as_ref().map(|p| p.join("/"));
        if w.nodes.len() >= MAX_FILES {
            node.status = "notFollowed";
            w.issues.push(Issue::new("XREF_SCAN_LIMIT", "block", &subject, format!("more than {MAX_FILES} xref files")));
            w.nodes.push(node);
            continue;
        }
        if depth >= MAX_BLOCK_DEPTH {
            node.status = "tooDeep";
            w.issues.push(Issue::new("XREF_TOO_DEEP", "block", &subject, "xrefs are nested too deeply"));
            w.nodes.push(node);
            continue;
        }
        // Overlays nested in an xref are not loaded with it (as in AutoCAD): listed, not followed.
        if overlay && parent.is_some() {
            node.status = "notFollowed";
            w.nodes.push(node);
            continue;
        }
        if cfg!(target_arch = "wasm32") || crate::remote::remote_input() {
            node.status = "unavailable";
            w.nodes.push(node);
            continue;
        }
        let found = match load::find(&stored, host, false) {
            Ok(f) => f,
            Err(load::Missing::NotFound) => {
                w.issues.push(Issue::new("XREF_MISSING", "warn", &subject, format!("{stored}: file not found")));
                w.nodes.push(node);
                continue;
            }
            Err(load::Missing::Refused(r)) => {
                node.status = "unresolved";
                w.issues.push(Issue::new("XREF_UNRESOLVED", "warn", &subject, format!("{stored}: not opened, {r}")));
                w.nodes.push(node);
                continue;
            }
        };
        node.found_at = Some(found.to_string_lossy().into_owned());
        check_found(w, &subject, &stored, &found, host);
        let canon = canonical(&found);
        if w.chain.contains(&canon) {
            node.status = "circular";
            w.issues.push(Issue::new("XREF_CIRCULAR", "block", &subject, format!("{stored}: circular reference")));
            w.nodes.push(node);
            continue;
        }
        match read(w, &found) {
            Ok((bytes, x)) => {
                node.status = "found";
                node.sha256 = Some(crate::hash::sha256_hex(&bytes));
                node.bytes = Some(bytes.len() as u64);
                node.units = Some(x.header.i64("INSUNITS", 0));
                w.nodes.push(node);
                let dir = in_package.as_ref().map(|p| p[..p.len().saturating_sub(1)].to_vec());
                w.chain.push(canon);
                walk(w, &x, Some(&found), dir.as_deref(), Some(id), depth + 1);
                w.chain.pop();
            }
            Err(e) => {
                node.status = "unreadable";
                w.issues.push(Issue::new("XREF_UNREADABLE", "warn", &subject, format!("{}: {e}", found.to_string_lossy())));
                w.nodes.push(node);
            }
        }
    }
}

/// What a found xref file says about its stored path: found under another name than stored, or
/// by its name beside the drawing instead of where the path points.
fn check_found(w: &mut Walk, subject: &str, stored: &str, found: &Path, host: Option<&Path>) {
    let stored_name = stored.trim().rsplit(['/', '\\']).next().unwrap_or_default();
    if let Some(real) = on_disk_name(found)
        && real != stored_name
        && real.eq_ignore_ascii_case(stored_name)
    {
        w.issues.push(Issue::new(
            "PATH_CASE_MISMATCH",
            "warn",
            subject,
            format!("{stored}: the file is named {real}; a case-sensitive server would not find it"),
        ));
    }
    let direct = crate::doc_path::resolve(stored.trim(), host).ok();
    if direct.as_deref().is_some_and(|d| canonical(d) != canonical(found)) || direct.is_none() {
        w.issues.push(Issue::new(
            "XREF_PATH_FALLBACK",
            "warn",
            subject,
            format!("{stored}: not at that path; found by its name beside the drawing ({})", found.to_string_lossy()),
        ));
    }
}

/// The file name as the folder lists it (its real case).
#[cfg(not(target_arch = "wasm32"))]
fn on_disk_name(file: &Path) -> Option<String> {
    let want = file.file_name()?.to_string_lossy().into_owned();
    let dir = file.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).find(|n| n.eq_ignore_ascii_case(&want))
}
#[cfg(target_arch = "wasm32")]
fn on_disk_name(_file: &Path) -> Option<String> {
    None
}

#[cfg(not(target_arch = "wasm32"))]
fn canonical(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}
#[cfg(target_arch = "wasm32")]
fn canonical(p: &Path) -> PathBuf {
    p.to_path_buf()
}

/// Read and parse an xref file within the manifest's limits.
#[cfg(not(target_arch = "wasm32"))]
fn read(w: &mut Walk, file: &Path) -> std::result::Result<(Vec<u8>, Drawing), String> {
    use std::io::Read;
    let hooks = super::file::io().ok_or("file formats are not available in this build")?;
    let limit = MAX_FILE_BYTES.min(MAX_TOTAL_BYTES.saturating_sub(w.read));
    let f = std::fs::File::open(file).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    f.take(limit.saturating_add(1)).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err(format!("larger than the {} MB a package reads", limit >> 20));
    }
    w.read = w.read.saturating_add(bytes.len() as u64);
    let d = (hooks.read)(&bytes, &file.to_string_lossy())?;
    Ok((bytes, d))
}
#[cfg(target_arch = "wasm32")]
fn read(_w: &mut Walk, _file: &Path) -> std::result::Result<(Vec<u8>, Drawing), String> {
    Err("files are not available on the web".into())
}

/// The root drawing's file, hashed when it is on disk and the drawing has no unsaved changes.
fn root(s: &Session, issues: &mut Vec<Issue>) -> Result<Value> {
    let st = s.state()?;
    let d = st.drawing();
    let dirty = st.is_dirty();
    let path = st.path.clone();
    let name = path.as_deref().and_then(|p| p.rsplit(['/', '\\']).next()).map(str::to_string).unwrap_or_else(|| st.title.clone());
    #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
    let mut file: Option<(String, u64)> = None;
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(p) = path.as_deref().filter(|_| !dirty)
        && let Ok(meta) = std::fs::metadata(p)
        && meta.is_file()
        && meta.len() <= MAX_FILE_BYTES
        && let Ok(bytes) = std::fs::read(p)
    {
        file = Some((crate::hash::sha256_hex(&bytes), bytes.len() as u64));
    }
    if dirty {
        issues.push(Issue::new("ROOT_UNSAVED", "warn", &name, "the drawing has unsaved changes: save it before publishing the package"));
    }
    let units = d.header.i64("INSUNITS", 0);
    if units == 0 {
        issues.push(Issue::new("UNITS_UNSET", "info", &name, "the drawing declares no units (INSUNITS 0)"));
    }
    Ok(json!({
        "name": name,
        "path": path,
        "packagePath": name,
        "sha256": file.as_ref().map(|f| f.0.clone()),
        "bytes": file.as_ref().map(|f| f.1),
        "dirty": dirty,
        "version": d.header.str("ACADVER", ""),
        "units": { "insunits": units, "measurement": d.header.i64("MEASUREMENT", 1) },
        "crs": Value::Null,
    }))
}

/// The xrefs whose units differ from the root's: CADCraft draws them unscaled.
fn units_issues(nodes: &[Node], root_units: i64, issues: &mut Vec<Issue>) {
    for n in nodes.iter().filter(|n| n.parent.is_none()) {
        if let Some(u) = n.units
            && u != 0
            && root_units != 0
            && u != root_units
        {
            issues.push(Issue::new(
                "UNITS_MISMATCH",
                "warn",
                &n.name,
                format!("the xref is in units {u} and the drawing in units {root_units}; it is drawn unscaled"),
            ));
        }
    }
}

fn fonts(s: &Session, issues: &mut Vec<Issue>) -> Vec<Value> {
    let report = super::fonts::report(s);
    let big: Vec<(String, String)> =
        s.doc().map(|d| d.text_styles.iter().map(|t| (t.name.to_ascii_lowercase(), t.big_font.clone())).collect()).unwrap_or_default();
    let mut out = Vec::new();
    for st in report["styles"].as_array().into_iter().flatten() {
        let style = st["style"].as_str().unwrap_or_default();
        let big_font = big.iter().find(|(n, _)| *n == style.to_ascii_lowercase()).map(|(_, b)| b.clone()).filter(|b| !b.is_empty());
        if st["used"] == true && st["state"] == "missing" {
            issues.push(Issue::new(
                "FONT_MISSING",
                "warn",
                style,
                format!("{}: not on this computer and not in the package", st["font"].as_str().unwrap_or_default()),
            ));
        }
        out.push(json!({
            "style": style,
            "font": st["font"],
            "bigFont": big_font,
            "used": st["used"],
            "state": st["state"],
            "with": st["with"],
        }));
    }
    out
}

fn plot_styles(d: &Drawing, issues: &mut Vec<Issue>) -> Vec<Value> {
    let mut out = Vec::new();
    for l in &d.layouts {
        let table = l.page.plot_style_table.trim();
        if cadcraft_doc::no_plot_style_table(table) {
            continue;
        }
        let source = if d.plot_style_tables.iter().any(|t| t.name.eq_ignore_ascii_case(table)) {
            "drawing"
        } else if cadcraft_doc::BUILTIN_PLOT_STYLE_TABLES.iter().any(|t| t.eq_ignore_ascii_case(table)) {
            "builtin"
        } else {
            issues.push(Issue::new(
                "PLOT_STYLE_MISSING",
                "warn",
                &l.name,
                format!("{table}: the plot style table is neither kept in the drawing nor built in"),
            ));
            "missing"
        };
        out.push(json!({ "layout": l.name, "table": table, "source": source }));
    }
    out
}

/// Raster images by file, and the underlays CADCraft keeps but can't show or carry.
fn images(d: &Drawing, issues: &mut Vec<Issue>) -> Vec<Value> {
    let mut by_path: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    let mut underlays: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    let own_blocks = d.blocks.values().filter(|b| b.xref_path.is_none() && !b.name.contains('|')).map(|b| &b.entities);
    let stores: Vec<&EntityStore> = std::iter::once(&d.model).chain(d.layouts.iter().map(|l| &l.entities)).chain(own_blocks).collect();
    for e in stores.into_iter().flat_map(|s| s.iter()) {
        match &e.kind {
            EntityKind::Image(i) => *by_path.entry(i.path.clone()).or_default() += 1,
            EntityKind::Unknown(u) if u.dxf_type.to_ascii_uppercase().ends_with("UNDERLAY") => *underlays.entry(u.dxf_type.clone()).or_default() += 1,
            _ => {}
        }
    }
    let mut out = Vec::new();
    for (path, count) in by_path {
        let embedded = d.images.contains_key(&path);
        if !embedded {
            issues.push(Issue::new(
                "IMAGE_NOT_EMBEDDED",
                "warn",
                &path,
                "the image file is linked, not kept in the drawing, and is not part of the package",
            ));
        }
        out.push(json!({ "path": path, "embedded": embedded, "count": count }));
    }
    for (kind, n) in underlays {
        issues.push(Issue::new(
            "UNDERLAY_UNSUPPORTED",
            "warn",
            &kind,
            format!("{n} {kind}: underlays are kept but their files are not part of the package"),
        ));
    }
    out
}

/// The manifest of the current drawing.
pub fn manifest(s: &Session) -> Result<Value> {
    let mut issues = Vec::new();
    let root = root(s, &mut issues)?;
    let st = s.state()?;
    let d = st.drawing();
    let host = st.path.clone();
    let host_path = host.as_deref().map(Path::new).filter(|p| p.file_name().is_some());
    let mut w = Walk { nodes: Vec::new(), issues: Vec::new(), chain: host_path.map(canonical).into_iter().collect(), read: 0 };
    walk(&mut w, d, host_path, Some(&[]), None, 0);
    issues.append(&mut w.issues);
    units_issues(&w.nodes, d.header.i64("INSUNITS", 0), &mut issues);
    let fonts = fonts(s, &mut issues);
    let plot_styles = plot_styles(d, &mut issues);
    let images = images(d, &mut issues);
    let valid = !issues.iter().any(|i| i.severity == "block");
    Ok(json!({
        "schema": SCHEMA,
        "status": "PROPOSED_VERIFY_AT_S0",
        "root": root,
        "xrefs": w.nodes.iter().enumerate().map(|(i, n)| n.json(i)).collect::<Vec<_>>(),
        "fonts": fonts,
        "plotStyles": plot_styles,
        "images": images,
        "issues": issues.iter().map(Issue::json).collect::<Vec<_>>(),
        "valid": valid,
    }))
}

#[cfg(test)]
mod tests {
    use super::{Placement, package_path};

    #[test]
    fn stored_paths_fold_dots_and_stay_in_the_package() {
        let root: Vec<String> = Vec::new();
        let sub = vec!["xref".to_string()];
        let at = |dir: &[String], s: &str| package_path(dir, s).map(|p| p.join("/"));
        assert_eq!(at(&root, "site.dwg"), Ok("site.dwg".into()));
        assert_eq!(at(&root, ".\\xref\\site.dwg"), Ok("xref/site.dwg".into()));
        assert_eq!(at(&root, "xref/../site.dwg"), Ok("site.dwg".into()));
        assert_eq!(at(&sub, "..\\site.dwg"), Ok("site.dwg".into()), "a nested xref back in the root folder");
        assert_eq!(at(&root, "..\\shared\\site.dwg"), Err(Placement::Outside));
        assert_eq!(at(&sub, "../../site.dwg"), Err(Placement::Outside));
        assert_eq!(at(&root, "a/.."), Err(Placement::Outside), "a folder is not a file");
        for abs in ["C:\\proj\\site.dwg", "c:site.dwg", "\\\\server\\share\\x.dwg", "/srv/x.dwg", "https://x/y.dwg"] {
            assert_eq!(package_path(&root, abs), Err(Placement::Absolute), "{abs}");
        }
    }
}
