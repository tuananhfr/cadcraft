use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use cadcraft_doc::{Drawing, Handle, Space};
use serde_json::{Value, json};

use super::{LastPlan, bad, io, source_hash};
use crate::cmd::file::base64_encode;
use crate::sheetplan::approval::{carry_over, issues, merge_audit, refresh_status, validate_approvals, validate_issue_approvals};
use crate::sheetplan::codes::{self, issue};
use crate::sheetplan::exclude::plot_drawing;
use crate::sheetplan::ids::{sha256_hex, sheet_key};
use crate::sheetplan::paper::sheet_margins;
use crate::sheetplan::queue::store::validate_output_file_name;
use crate::sheetplan::{PlotScale, ScanMode, ScanRequest, Severity, Sheet, SheetPlan, SheetSource, SheetStatus, parse_plan};
use crate::{Result, Session};

const COMMAND: &str = "ubplot.publish";
const MAX_PAGES: usize = cadcraft_doc::MAX_PLOT_PAGES;

pub(super) fn run_publish(s: &mut Session, params: &Value) -> Result<Value> {
    let (resolved, effective) = super::profile::resolve_params(s, params, COMMAND)?;
    let params = &resolved;
    let profile_id = super::profile::profile_id(s)?;
    let pages_per_file = params
        .get("pagesPerFile")
        .and_then(Value::as_u64)
        .and_then(|pages| usize::try_from(pages).ok())
        .filter(|pages| (1..=MAX_PAGES).contains(pages))
        .ok_or_else(|| bad(COMMAND, "pages_per_file is outside the PDF page limits"))?;
    let naming = params.get("naming").and_then(Value::as_str).ok_or_else(|| bad(COMMAND, "naming must be a string"))?;
    crate::sheetplan::profile::naming_tokens(naming).map_err(|error| bad(COMMAND, error))?;
    let output = text(params, "output")?.unwrap_or("merged");
    if !matches!(output, "merged" | "split") {
        return Err(bad(COMMAND, "output must be merged or split"));
    }
    let path = text(params, "path")?;
    if path.is_some_and(|path| path.is_empty() || path.len() > 4096) {
        return Err(bad(COMMAND, "path must contain 1 to 4096 bytes"));
    }
    let title = text(params, "title")?.unwrap_or("");
    let plot_style = super::profile::plot_style(params, COMMAND)?;
    super::profile::check_plot_style(s.doc()?, &plot_style, COMMAND)?;
    let supplied = params.get("plan");
    let mut plan = match supplied {
        Some(value) => parse_plan(value).map_err(|error| bad(COMMAND, error))?,
        None => {
            let uid = s.state()?.uid;
            s.ubplot.last.as_ref().filter(|last| last.doc_uid == uid).ok_or_else(|| bad(COMMAND, "no previous UBPLOT plan"))?.plan.clone()
        }
    };
    let uid = s.state()?.uid;
    if let Some(last) = s.ubplot.last.as_ref().filter(|last| last.doc_uid == uid) {
        plan.audit = merge_audit(&last.plan.audit, &plan.audit).map_err(|error| bad(COMMAND, error))?;
    }
    super::profile::apply_plan(s.doc()?, &mut plan, params, &effective, COMMAND)?;
    validate_issue_approvals(&plan).map_err(|error| bad(COMMAND, error))?;
    let previous = plan.clone();
    let device = plan.device.as_deref().and_then(crate::cmd::plotters::find_device);
    let missing = plan.device.is_some() && device.is_none();
    crate::sheetplan::preflight::check_devices(&mut plan, device.as_ref(), missing, cfg!(target_arch = "wasm32"));
    crate::sheetplan::preflight::check_plot_style_table(s.doc()?, &mut plan, plot_style.used_table());
    carry_over(&previous, &mut plan);
    validate_approvals(&plan).map_err(|error| bad(COMMAND, error))?;
    let warnings: BTreeSet<_> = issues(&plan)
        .filter(|(_, issue)| issue.severity == Severity::Warn && !issue.approved_by_user)
        .map(|(key, issue)| format!("{key}:{}", issue.code))
        .collect();
    if !warnings.is_empty() {
        return Err(bad(COMMAND, format!("WARN_NOT_APPROVED: {}", warnings.into_iter().collect::<Vec<_>>().join(", "))));
    }
    if source_hash(s)? != plan.source_hash {
        return Err(bad(COMMAND, "PLAN_STALE: drawing changed since scan; scan again"));
    }
    if plan.sheets.is_empty() {
        return Err(bad(COMMAND, "PLAN_INVALID: there are no sheets to publish"));
    }
    if plan.job_id.is_empty() || plan.job_id.len() > 128 || !plan.job_id.bytes().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_')) {
        return Err(bad(COMMAND, "PLAN_INVALID: job_id is not safe for a temporary file name"));
    }
    plan.sheets.sort_by_key(|sheet| sheet.order);
    let page_count = plan
        .sheets
        .iter()
        .try_fold(0_usize, |total, sheet| {
            total.checked_add(sheet.split.as_ref().filter(|split| split.approved).map_or(1, |split| split.pieces.len()))
        })
        .ok_or_else(|| bad(COMMAND, "page count overflow"))?;
    if page_count > crate::sheetplan::queue::MAX_JOB_SHEETS {
        return Err(bad(COMMAND, "output exceeds supported page limits"));
    }
    #[cfg(target_arch = "wasm32")]
    if output == "split" && plan.sheets.len() > 20 {
        return Err(bad(COMMAND, "web split output is limited to 20 files; use merged output"));
    }
    for sheet in &mut plan.sheets {
        sheet.issues.retain(|entry| entry.code != codes::FILE_RENAMED);
    }
    refresh_status(&mut plan);
    let names = split_names(&plan.sheets);
    let suggested = if naming == "{stem}" {
        "Drawing.pdf".into()
    } else {
        let title = &s.state()?.title;
        let stem = Path::new(title).file_stem().and_then(|stem| stem.to_str()).unwrap_or("Drawing");
        format!("{stem}.pdf")
    };
    let base = Path::new(path.unwrap_or(&suggested));
    let mut groups: Vec<std::ops::Range<usize>> = Vec::new();
    let mut group_pages = 0_usize;
    for (index, sheet) in plan.sheets.iter().enumerate() {
        let count = sheet.split.as_ref().filter(|split| split.approved).map_or(1, |split| split.pieces.len());
        if count > pages_per_file {
            return Err(bad(COMMAND, "a sheet exceeds pages_per_file; increase the page limit"));
        }
        if output == "split" || groups.is_empty() || group_pages.saturating_add(count) > pages_per_file {
            groups.push(index..index + 1);
            group_pages = count;
        } else if let Some(group) = groups.last_mut() {
            group.end = index + 1;
            group_pages += count;
        }
    }
    let mut destinations = Vec::with_capacity(groups.len());
    let mut used_names = BTreeSet::new();
    let stem = base.file_stem().and_then(|name| name.to_str()).unwrap_or("Drawing");
    for (index, group) in groups.iter().enumerate() {
        let sheet = plan.sheets.get(group.start).ok_or_else(|| bad(COMMAND, "missing output sheet"))?;
        let destination = if naming != "{stem}" {
            let name = crate::sheetplan::profile::output_name(naming, stem, sheet, index + 1).map_err(|error| bad(COMMAND, error))?;
            base.with_file_name(name)
        } else if output == "merged" && groups.len() == 1 {
            base.to_path_buf()
        } else if output == "merged" {
            base.with_file_name(format!("{stem}-{:03}.pdf", index + 1))
        } else {
            let name = names.get(index).ok_or_else(|| bad(COMMAND, "missing output name"))?;
            base.with_file_name(format!("{stem}-{name}.pdf"))
        };
        let name = destination.file_name().and_then(|name| name.to_str()).ok_or_else(|| bad(COMMAND, "output needs a file name"))?;
        validate_output_file_name(name).map_err(|error| bad(COMMAND, error))?;
        if !used_names.insert(destination.to_string_lossy().to_lowercase()) {
            return Err(bad(COMMAND, "output file names collide; include {part}, {order} or {sheet_id} in naming"));
        }
        destinations.push(destination);
    }
    #[cfg(not(target_arch = "wasm32"))]
    if path.is_some()
        && let Some(source) = s.state()?.path.as_deref()
    {
        check_source(base, source)?;
        for destination in &destinations {
            check_source(destination, source)?;
            let temporary = temporary_path(destination, &plan.job_id).map_err(|error| bad(COMMAND, error))?;
            check_source(&temporary, source)?;
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    if path.is_some() && s.lisp_running() {
        // Split names are derived from the plan and can name existing symlinks.
        for destination in &destinations {
            let path = destination.to_str().ok_or_else(|| bad(COMMAND, "output path is not UTF-8"))?;
            crate::lisp::sandbox::check_write(path).map_err(|error| bad(COMMAND, error))?;
        }
    }
    let blocked: Vec<_> = plan.sheets.iter().filter(|sheet| sheet.status == SheetStatus::Blocked).map(sheet_key).collect();
    if output == "merged" && !blocked.is_empty() {
        remember(s, &plan, supplied)?;
        return Err(bad(COMMAND, format!("BLOCKED: {}; plan={}", blocked.join(", "), serialize(&plan)?)));
    }
    let plot = io().and_then(|hooks| hooks.plot).ok_or_else(|| bad(COMMAND, "PDF plotting is not available in this build"))?;
    let mut files = Vec::new();
    if output == "merged" {
        for (index, group) in groups.iter().enumerate() {
            let sheets = plan.sheets.get(group.clone()).ok_or_else(|| bad(COMMAND, "missing output group"))?;
            let rendered = sheets.iter().map(|sheet| sheet_pages(s, sheet)).collect::<std::result::Result<Vec<_>, _>>().and_then(|pages| {
                let drawing = plot_drawing(s.doc().map_err(|error| error.to_string())?, sheets);
                plot(&drawing, &Space::Model, &options(pages.into_iter().flatten().collect(), title, &plot_style))
            });
            let result = rendered.and_then(|bytes| finish(&destinations, index, path.is_some(), &plan.job_id, sheets, &bytes));
            match result {
                Ok(file) => {
                    files.push(file);
                    if let Some(sheets) = plan.sheets.get_mut(group.clone()) {
                        for sheet in sheets {
                            sheet.status = SheetStatus::Done;
                        }
                    }
                }
                Err(error) => {
                    for sheet in plan.sheets.iter_mut().filter(|sheet| sheet.status != SheetStatus::Done) {
                        failed(sheet, &error);
                    }
                    remember(s, &plan, supplied)?;
                    return Err(bad(COMMAND, format!("{error}; plan={}", serialize(&plan)?)));
                }
            }
        }
    } else {
        for (index, sheet) in plan.sheets.iter_mut().enumerate() {
            if sheet.status == SheetStatus::Blocked {
                continue;
            }
            let result = sheet_pages(s, sheet)
                .and_then(|pages| {
                    let drawing = plot_drawing(s.doc().map_err(|error| error.to_string())?, std::slice::from_ref(sheet));
                    plot(&drawing, &Space::Model, &options(pages, title, &plot_style))
                })
                .and_then(|bytes| finish(&destinations, index, path.is_some(), &plan.job_id, std::slice::from_ref(sheet), &bytes));
            match result {
                Ok(file) => {
                    if let Some(name) = file.get("name").and_then(Value::as_str)
                        && Path::new(name).file_stem().and_then(|stem| stem.to_str()) != Some(sheet.sheet_id.as_str())
                    {
                        sheet.issues.push(issue(
                            Severity::Info,
                            codes::FILE_RENAMED,
                            format!("Sheet `{}` is published as `{name}`.", sheet.sheet_id),
                            Some(&sheet.sheet_id),
                        ));
                    }
                    sheet.status = SheetStatus::Done;
                    files.push(file);
                }
                Err(error) => failed(sheet, &error),
            }
        }
    }
    let failed: Vec<_> = plan
        .sheets
        .iter()
        .filter(|sheet| matches!(sheet.status, SheetStatus::Failed | SheetStatus::Blocked))
        .map(|sheet| {
            let issues: Vec<_> = sheet.issues.iter().chain(plan.issues.iter().filter(|entry| entry.severity == Severity::Block)).collect();
            json!({"sheetKey": sheet_key(sheet), "issues": issues})
        })
        .collect();
    remember(s, &plan, supplied)?;
    let manifest_files: Vec<_> = files
        .iter()
        .map(|file| {
            json!({
                "name": file.get("name"), "sheets": file.get("sheets"), "bytes": file.get("bytes"), "sha256": file.get("sha256")
            })
        })
        .collect();
    Ok(json!({"plan": plan, "files": files, "failed": failed,
        "manifest": {"profile_id": profile_id, "profile_version": effective.version, "files": manifest_files}}))
}

fn text<'a>(params: &'a Value, key: &str) -> Result<Option<&'a str>> {
    params.get(key).map(|value| value.as_str().ok_or_else(|| bad(COMMAND, format!("{key} must be a string")))).transpose()
}

fn serialize(plan: &SheetPlan) -> Result<String> {
    serde_json::to_string(plan).map_err(|error| bad(COMMAND, error.to_string()))
}

pub(super) fn remember(s: &mut Session, plan: &SheetPlan, supplied: Option<&Value>) -> Result<()> {
    let state = s.state()?;
    let (uid, revision) = (state.uid, state.revision);
    if let Some(last) = &mut s.ubplot.last
        && last.doc_uid == uid
    {
        last.plan = plan.clone();
    } else {
        let request = ScanRequest { mode: ScanMode::Plan, plan: supplied.cloned(), ..Default::default() };
        s.ubplot.last = Some(LastPlan { doc_uid: uid, revision, request, plan: plan.clone() });
    }
    Ok(())
}

fn sheet_pages(s: &Session, sheet: &Sheet) -> std::result::Result<Vec<Value>, String> {
    sheet_pages_for_drawing(s.doc().map_err(|error| error.to_string())?, sheet)
}

pub(crate) fn sheet_pages_for_drawing(d: &Drawing, sheet: &Sheet) -> std::result::Result<Vec<Value>, String> {
    let Some(split) = sheet.split.as_ref().filter(|split| split.approved) else {
        return page_for_drawing(d, sheet).map(|page| vec![page]);
    };
    if !(2..=MAX_PAGES).contains(&split.pieces.len()) {
        return Err("split piece count is outside the page limits".into());
    }
    let (_, [width, height], scale) = crate::sheetplan::split::frame(sheet).ok_or_else(|| "split needs a rectangular outline".to_string())?;
    let mut pages = Vec::with_capacity(split.pieces.len());
    for (index, outline) in split.pieces.iter().enumerate() {
        let mut piece = sheet.clone();
        match &mut piece.source {
            SheetSource::Block { outline: source, .. } | SheetSource::Window { outline: source, .. } => *source = *outline,
            SheetSource::Layout { .. } => return Err("layout splits are not available; choose PDF".into()),
        }
        let [a, b, c, _] = outline.map(|[x, y]| cadcraft_geom::Vec2::new(x, y));
        let (piece_width, piece_height) = ((b - a).len() * scale, (c - b).len() * scale);
        piece.paper_mm = [piece_width, piece_height];
        piece.landscape = piece_width > piece_height;
        piece.plot_scale = PlotScale::Ratio { paper_mm: scale, drawing_units: 1.0 };
        piece.sheet_id = format!("{} ({}/{})", sheet.sheet_id, index.saturating_add(1), split.pieces.len());
        let mut value = page_for_drawing(d, &piece)?;
        let seams = if width >= height {
            [index > 0, false, index.saturating_add(1) < split.pieces.len(), false]
        } else {
            [false, index > 0, false, index.saturating_add(1) < split.pieces.len()]
        };
        let object = value.as_object_mut().ok_or_else(|| "page must be an object".to_string())?;
        // Each piece is an exact crop; inherited roll margins would clip its seam-area geometry.
        object.insert("margins".into(), json!([0.0, 0.0, 0.0, 0.0]));
        object.insert("seams".into(), json!(seams));
        object.insert("seamOverlapMm".into(), json!(split.overlap_mm));
        pages.push(value);
    }
    Ok(pages)
}

pub(crate) fn page_item(sheet: &Sheet) -> Value {
    let [a, b] = sheet.paper_mm;
    let (width, height) = if sheet.landscape { (a.max(b), a.min(b)) } else { (a.min(b), a.max(b)) };
    let mut page = json!({
        "width": width, "height": height, "landscape": sheet.landscape, "label": sheet.sheet_id,
        "margins": [0.0, 0.0, 0.0, 0.0],
    });
    if let Some(object) = page.as_object_mut() {
        match &sheet.source {
            SheetSource::Block { outline, .. } | SheetSource::Window { outline, .. } => {
                object.insert("space".into(), json!("Model"));
                object.insert("outline".into(), json!(outline));
            }
            SheetSource::Layout { name } => {
                object.insert("layout".into(), json!(name));
            }
        }
        if let Some(table) = &sheet.plot_style_table {
            object.insert("plotStyleTable".into(), json!(table));
        }
        match sheet.plot_scale {
            PlotScale::Fit => {
                object.insert("fit".into(), json!(true));
            }
            PlotScale::Ratio { paper_mm, drawing_units } => {
                object.insert("scale".into(), json!(paper_mm / drawing_units));
                object.insert("fit".into(), json!(false));
            }
        }
    }
    page
}

pub(crate) fn page_for_drawing(d: &Drawing, sheet: &Sheet) -> std::result::Result<Value, String> {
    let mut page = page_item(sheet);
    let object = page.as_object_mut().ok_or_else(|| "page must be an object".to_string())?;
    if let SheetSource::Block { block_handle, .. } = &sheet.source {
        let handle = Handle::parse_hex(block_handle).ok_or_else(|| "invalid block handle".to_string())?;
        let space = d.space_of(handle).ok_or_else(|| "frame block no longer exists".to_string())?;
        object.insert("space".into(), json!(space.tab_name()));
    }
    if let PlotScale::Ratio { paper_mm, drawing_units } = sheet.plot_scale {
        let scale = paper_mm / drawing_units / cadcraft_render::paper::paper_unit_mm(d);
        if !scale.is_finite() || scale <= 0.0 {
            return Err("plot scale must be finite and positive after unit conversion".into());
        }
        object.insert("scale".into(), json!(scale));
    }
    object.insert("margins".into(), json!(sheet_margins(d, sheet)));
    Ok(page)
}

fn options(pages: Vec<Value>, title: &str, plot_style: &super::profile::PlotStyleChoice) -> Value {
    let mut options = json!({"pages": pages, "title": title, "output": "pdf"});
    crate::sheetplan::queue::render::plot_style_options(&mut options, plot_style.table.as_deref(), plot_style.lineweights);
    options
}

fn failed(sheet: &mut Sheet, error: &str) {
    sheet.status = SheetStatus::Failed;
    sheet.issues.push(issue(Severity::Block, codes::RENDER_FAILED, error, Some(&sheet.sheet_id)));
}

fn split_names(sheets: &[Sheet]) -> Vec<String> {
    let parts: Vec<_> = sheets
        .iter()
        .map(|sheet| {
            let part: String = sheet
                .sheet_id
                .chars()
                .take(120)
                .map(|ch| if ch.is_alphanumeric() || matches!(ch, ' ' | '-' | '_' | '.') { ch } else { '_' })
                .collect();
            let part = part.trim_matches([' ', '.']);
            if part.is_empty() { "Sheet".into() } else { part.to_string() }
        })
        .collect();
    let mut counts = BTreeMap::<String, usize>::new();
    for part in &parts {
        let count = counts.entry(part.to_lowercase()).or_default();
        *count = count.saturating_add(1);
    }
    let mut used = BTreeSet::new();
    sheets
        .iter()
        .zip(&parts)
        .map(|(sheet, part)| {
            let upper = part.split('.').next().unwrap_or("").to_ascii_uppercase();
            let device = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
                || ["COM", "LPT"].iter().any(|prefix| {
                    upper.strip_prefix(prefix).is_some_and(|suffix| matches!(suffix, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"))
                });
            let duplicate = counts.get(&part.to_lowercase()).is_some_and(|count| *count > 1);
            let mut name = if device || duplicate { format!("{part}-{}", sheet.order) } else { part.clone() };
            // A generated suffix can collide with another sheet's literal id.
            for _ in 0..=sheets.len() {
                if used.insert(name.to_lowercase()) {
                    break;
                }
                name = format!("{name}-{}", sheet.order);
            }
            name
        })
        .collect()
}

fn finish(
    destinations: &[PathBuf],
    index: usize,
    has_path: bool,
    job_id: &str,
    sheets: &[Sheet],
    bytes: &[u8],
) -> std::result::Result<Value, String> {
    let destination = destinations.get(index).ok_or_else(|| "missing output destination".to_string())?;
    let name = destination.file_name().and_then(|name| name.to_str()).ok_or_else(|| "output needs a file name".to_string())?;
    let mut result = json!({
        "name": name, "sheets": sheets.iter().map(sheet_key).collect::<Vec<_>>(), "bytes": bytes.len(), "sha256": sha256_hex(bytes)
    });
    let object = result.as_object_mut().ok_or_else(|| "file result must be an object".to_string())?;
    if has_path {
        store(destination, job_id, bytes)?;
        #[cfg(not(target_arch = "wasm32"))]
        object.insert("path".into(), json!(destination.to_string_lossy()));
    } else {
        object.insert("data".into(), json!(base64_encode(bytes)));
    }
    Ok(result)
}

#[cfg(not(target_arch = "wasm32"))]
fn temporary_path(path: &Path, job_id: &str) -> std::result::Result<PathBuf, String> {
    let name = path.file_name().and_then(|name| name.to_str()).ok_or_else(|| "output needs a file name".to_string())?;
    let temporary = crate::sheetplan::queue::DirJobStore::temp_name(job_id, name);
    validate_output_file_name(&temporary)?;
    Ok(path.with_file_name(temporary))
}

#[cfg(not(target_arch = "wasm32"))]
fn store(path: &Path, job_id: &str, bytes: &[u8]) -> std::result::Result<(), String> {
    use std::io::Write;

    let temporary = temporary_path(path, job_id)?;
    // Never truncate an existing temp file belonging to another publisher.
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temporary).map_err(|error| error.to_string())?;
    let result = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = result.and_then(|()| std::fs::rename(&temporary, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result.map_err(|error| error.to_string())
}

#[cfg(target_arch = "wasm32")]
fn store(path: &Path, _job_id: &str, bytes: &[u8]) -> std::result::Result<(), String> {
    let name = path.file_name().and_then(|name| name.to_str()).ok_or_else(|| "output needs a file name".to_string())?;
    crate::cmd::file::deliver().ok_or_else(|| "file delivery is not available in this build".to_string())?(name, "application/pdf", bytes)
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn check_source(output: &Path, source: &str) -> Result<()> {
    fn normalize(path: &Path) -> std::io::Result<PathBuf> {
        use std::path::Component;
        let absolute = if path.is_absolute() { path.to_path_buf() } else { std::env::current_dir()?.join(path) };
        let mut result = PathBuf::new();
        for component in absolute.components() {
            match component {
                Component::CurDir => {}
                Component::ParentDir => {
                    result.pop();
                }
                other => {
                    result.push(other.as_os_str());
                    if let Ok(canonical) = std::fs::canonicalize(&result) {
                        result = canonical;
                    }
                }
            }
        }
        Ok(result)
    }
    let output = normalize(output).map_err(|error| bad(COMMAND, error.to_string()))?;
    let source = normalize(Path::new(source)).map_err(|error| bad(COMMAND, error.to_string()))?;
    #[cfg(target_os = "windows")]
    let equal = output.to_string_lossy().to_lowercase() == source.to_string_lossy().to_lowercase();
    #[cfg(not(target_os = "windows"))]
    let equal = output == source;
    if equal { Err(bad(COMMAND, "OUTPUT_IS_SOURCE: output would overwrite the source drawing")) } else { Ok(()) }
}
