//! `cadcraft-cli`: headless CADCraft.
//!
//! ```text
//! cadcraft-cli info FILE.dxf                       summary as JSON
//! cadcraft-cli convert IN.dxf OUT.(dxf|svg|png) [--window x0,y0,x1,y1 | --view extents|current]
//! cadcraft-cli run [FILE|--sample|--metric] [--script TEXT|--script-file F.scr] [--cmd 'id {json}']... [--save OUT] [--export OUT.png] [--window ... | --view ...]
//! cadcraft-cli ubplot --folder DIR --out DIR [--mode merged|per-sheet] [--pages-per-file N] [--max-files N] [--max-depth N] [--jobs-dir DIR] [--templates FILE] [--layouts]
//! cadcraft-cli ubplot FILE.(dwg|dxf) --out OUT.pdf [--mode merged|per-sheet] [--pages-per-file N] [--jobs-dir DIR] [--templates FILE]
//! cadcraft-cli ubplot --compare A.json B.json [--tol X]
//! cadcraft-cli commands [FILTER]                   command catalog (JSON)
//! cadcraft-cli mcp [--connect HOST:PORT [--lazy] [--launch]]  MCP server on stdio (headless or bridged to the app)
//! cadcraft-cli perf [N]                            timing table on a synthetic N-entity drawing
//! cadcraft-cli perf FILE                           canvas display-list build of a drawing, zoomed in step by step
//! cadcraft-cli sample (bracket|floorplan) OUT       write a built-in sample drawing
//! ```
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

/// `println!` that doesn't panic when stdout is closed (`cadcraft-cli commands | head`) with
/// "failed printing to stdout: Broken pipe (os error 32)". Once stdout has failed, later output is
/// dropped and the work goes on: see `stdout_failed`.
macro_rules! outln {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        if !$crate::stdout_gone() {
            if let Err(e) = writeln!(std::io::stdout(), $($arg)*) {
                $crate::stdout_failed(e);
            }
        }
    }};
}

use std::process::ExitCode;

use cadcraft_engine::doc::Space;
use cadcraft_engine::geom::{Bounds2, Vec2};
use cadcraft_engine::{Session, View};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};

/// Set once a write to stdout has failed; later output is dropped.
static STDOUT_GONE: AtomicBool = AtomicBool::new(false);
/// Set when stdout failed for a reason other than a closed reader: the exit status becomes 1.
static STDOUT_ERROR: AtomicBool = AtomicBool::new(false);

fn stdout_gone() -> bool {
    STDOUT_GONE.load(Ordering::Relaxed)
}

/// stdout went away. The program doesn't stop there: the rest of `run` (later `--cmd` results,
/// `--save`, `--export`) still happens, so `cadcraft-cli run … --save out.dxf | head` keeps the
/// drawing. A reader that stopped early (a closed pipe) is not an error, as in ripgrep; any other
/// write error is reported and makes the exit status 1.
fn stdout_failed(e: std::io::Error) {
    if STDOUT_GONE.swap(true, Ordering::Relaxed) || e.kind() == std::io::ErrorKind::BrokenPipe {
        return;
    }
    eprintln!("cadcraft-cli: can't write to stdout: {e}");
    STDOUT_ERROR.store(true, Ordering::Relaxed);
}

const USAGE: &str = "usage:
  cadcraft-cli info FILE.dxf
  cadcraft-cli convert IN.dxf OUT.(dxf|dwg|svg|png|pdf) [FRAMING]
  cadcraft-cli run [FILE | --sample | --metric] [--script TEXT] [--script-file F.scr] [--cmd 'id {json}']... [--save OUT.dxf] [--export OUT.(png|svg|pdf)] [FRAMING]
  cadcraft-cli ubplot --folder DIR --out DIR [--mode merged|per-sheet] [--pages-per-file N] [--max-files N] [--max-depth N] [--jobs-dir DIR] [--templates FILE] [--layouts]
  cadcraft-cli ubplot FILE.(dwg|dxf) --out OUT.pdf [--mode merged|per-sheet] [--pages-per-file N] [--jobs-dir DIR] [--templates FILE]
  cadcraft-cli ubplot --compare A.json B.json [--tol X]
  cadcraft-cli commands [FILTER]
  cadcraft-cli mcp [--connect HOST:PORT [--lazy] [--launch]]
  cadcraft-cli perf [N | FILE]
  cadcraft-cli sample (bracket|floorplan) OUT.(dxf|dwg|svg|png)
  cadcraft-cli --version

ubplot comparison: exit 0 = same, 1 = different (one diff per line), 2 = invalid input.

ubplot jobs: --jobs-dir defaults to <OUT directory>/.ubplot-jobs; repeat the same command to resume.
  --templates FILE overrides saved frame templates for this run only (strict registry JSON, at most 2 MiB).
  stdout is the manifest JSON; exit 0 = DONE, 1 = failed/cancelled, 2 = bad arguments.

image framing (png 2400x1600, svg, pdf; always model space):
  default                  convert: fit the drawing extents.
                           run --export: the current view if the script/commands changed it
                           (zoom, pan, view.set...), otherwise fit the drawing extents.
  --window x0,y0,x1,y1     show this rectangle (drawing units, x0<x1, y0<y1), centred and
                           scaled to fit the image without distortion.
  --view extents           always fit the drawing extents.
  --view current           the current view (as last set by zoom/pan/view.set; a freshly
                           opened drawing's view is its extents plus a 10% margin).";

/// What part of model space an image export shows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Framing {
    /// `run`: the current view if the commands changed it, else the extents. `convert`: extents.
    Auto,
    Extents,
    Current,
    Window(Bounds2),
}

/// Parse `--window x0,y0,x1,y1` (min corner first). Hostile values are errors, never panics.
fn parse_window(text: &str) -> Result<Bounds2, String> {
    let parts: Vec<&str> = text.split(',').map(str::trim).collect();
    let [x0, y0, x1, y1] = parts.as_slice() else {
        return Err(format!("--window needs four numbers x0,y0,x1,y1, got `{text}`"));
    };
    let num = |name: &str, v: &str| -> Result<f64, String> {
        match v.parse::<f64>() {
            Ok(n) if n.is_finite() => Ok(n),
            _ => Err(format!("--window: {name} must be a finite number, got `{v}`")),
        }
    };
    let (x0, y0, x1, y1) = (num("x0", x0)?, num("y0", y0)?, num("x1", x1)?, num("y1", y1)?);
    if !(x0 < x1 && y0 < y1) {
        return Err(format!("--window: need x0 < x1 and y0 < y1 (lower-left corner first), got {x0},{y0},{x1},{y1}"));
    }
    let w = Bounds2 { min: Vec2::new(x0, y0), max: Vec2::new(x1, y1) };
    cadcraft_io::check_window(&w).map_err(|e| format!("--window: {e}"))?;
    Ok(w)
}

/// Parse a framing option (`--window`, `--view`) at `a`, taking its value from `it`. `Ok(false)`
/// means `a` is not a framing option.
fn framing_option<'a>(a: &str, it: &mut impl Iterator<Item = &'a String>, framing: &mut Framing) -> Result<bool, String> {
    let f = match a {
        "--window" => Framing::Window(parse_window(it.next().ok_or("--window needs x0,y0,x1,y1")?)?),
        "--view" => match it.next().map(|v| v.to_ascii_lowercase()).as_deref() {
            Some("extents") => Framing::Extents,
            Some("current") => Framing::Current,
            _ => return Err("--view needs `extents` or `current`".into()),
        },
        _ => return Ok(false),
    };
    if *framing != Framing::Auto && std::mem::discriminant(framing) != std::mem::discriminant(&f) {
        return Err("use only one of --window and --view".into());
    }
    *framing = f;
    Ok(true)
}

/// The model-space view of every open drawing, by drawing id (to tell whether commands changed it).
fn model_views(s: &Session) -> Vec<(u64, Option<View>)> {
    s.docs.iter().map(|st| (st.uid, st.views.iter().find(|(sp, _)| *sp == Space::Model).map(|(_, v)| *v))).collect()
}

/// The active drawing's current model-space view as a rectangle with the viewport's aspect ratio
/// (the CLI viewport is 3:2 like the PNG export, so the image shows exactly this view).
fn current_window(s: &Session) -> Option<Bounds2> {
    let st = s.state().ok()?;
    let v = st.views.iter().find(|(sp, _)| *sp == Space::Model).map(|(_, v)| *v)?;
    let (w, h) = s.viewport_px;
    let half = Vec2::new(v.height * w / h.max(1.0), v.height) * 0.5;
    Some(Bounds2::new(v.center - half, v.center + half))
}

/// The window an image export shows, or `None` to fit the extents. `before` is [`model_views`]
/// taken before the commands ran (`None` for `convert`, where nothing ran).
fn export_window(s: &Session, framing: Framing, before: Option<&[(u64, Option<View>)]>) -> Result<Option<Bounds2>, String> {
    match framing {
        Framing::Window(w) => Ok(Some(w)),
        Framing::Extents => Ok(None),
        Framing::Current => current_window(s).map(Some).ok_or_else(|| "--view current: the drawing has no model-space view".into()),
        Framing::Auto => {
            let Some(before) = before else { return Ok(None) };
            let Ok(st) = s.state() else { return Ok(None) };
            let now = model_views(s);
            let was = before.iter().find(|(uid, _)| *uid == st.uid);
            let is = now.iter().find(|(uid, _)| *uid == st.uid);
            // Only a view the commands changed counts; a drawing opened by the commands keeps
            // the extents framing.
            match (was, is) {
                (Some(a), Some(b)) if a.1 != b.1 => Ok(current_window(s)),
                _ => Ok(None),
            }
        }
    }
}

fn install_io() {
    #[cfg(not(target_arch = "wasm32"))]
    cadcraft_engine::sheetplan::registry_store::set_registry_store_factory(|| {
        Ok(Box::new(cadcraft_engine::sheetplan::registry_store::DirRegistryStore::settings_default()?))
    });
    #[cfg(not(target_arch = "wasm32"))]
    cadcraft_engine::cmd::ubplot::set_clock(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
            .unwrap_or(0)
    });
    cadcraft_engine::cmd::file::set_io(cadcraft_engine::cmd::file::IoHooks {
        read: |b, name| cadcraft_io::read(b, name).map_err(|e| e.to_string()),
        write: |d, name| cadcraft_io::write(d, name).map_err(|e| e.to_string()),
        plot: Some(|d, space, opts| cadcraft_io::plotter::plot(d, space, opts).map_err(|e| e.to_string())),
    });
    cadcraft_engine::cmd::file::set_budget_plot(|d, space, opts, cancel, max_prims| {
        cadcraft_io::pdf::plot_with_budget(d, space, opts, Some(cancel), Some(max_prims)).map_err(|error| error.to_string())
    });
    cadcraft_engine::cmd::file::set_merge_pdf(|parts, labels, title| {
        cadcraft_io::pdf_merge::merge_own(parts, labels, title).map_err(|error| error.to_string())
    });
    cadcraft_engine::cmd::file::set_pdf_paths(|bytes, page| {
        cadcraft_io::pdf_read::read_paths(bytes, page)
            .map(|p| cadcraft_engine::cmd::file::PdfPaths {
                pages: p.pages,
                paths: p
                    .paths
                    .into_iter()
                    .map(|q| cadcraft_engine::cmd::file::PdfShape {
                        circle: q.circle(),
                        arc: q.arc(),
                        points: q.points,
                        bulges: q.bulges,
                        closed: q.closed,
                        color: q.style.color,
                        width: q.style.width,
                        dash: q.style.dash,
                        layer: q.style.layer,
                    })
                    .collect(),
                texts: p
                    .texts
                    .into_iter()
                    .map(|t| cadcraft_engine::cmd::file::PdfRun {
                        value: t.value,
                        at: t.at,
                        height: t.height,
                        rotation: t.rotation,
                        color: t.color,
                        layer: t.layer,
                    })
                    .collect(),
                skipped_text: p.skipped_text,
                skipped_images: p.skipped_images,
            })
            .map_err(|error| error.to_string())
    });
    cadcraft_engine::cmd::file::set_write_as(|d, name, o| {
        cadcraft_io::write_with(d, name, &cadcraft_io::SaveOptions { version: o.version, binary: o.binary }).map_err(|e| e.to_string())
    });
    cadcraft_engine::cmd::file::set_write_reported(|d, name, o| {
        cadcraft_io::write_reported(d, name, &cadcraft_io::SaveOptions { version: o.version, binary: o.binary })
            .map(|(bytes, dropped)| {
                (bytes, cadcraft_engine::cmd::file::WriterLosses { entities: dropped.entities, objects: dropped.objects, data: dropped.data })
            })
            .map_err(|e| e.to_string())
    });
    // AutoLISP's entget, entmake and entmod see entities as DXF groups.
    cadcraft_engine::cmd::file::set_entity_codec(cadcraft_engine::cmd::file::EntityCodec {
        groups: cadcraft_io::entity_groups,
        entity: cadcraft_io::entity_from_groups,
        records: cadcraft_io::entity_records,
        attrib: cadcraft_io::attrib_from_groups,
    });
}

fn open(s: &mut Session, path: &str) -> Result<(), String> {
    s.execute("open", &json!({ "path": path })).map(|_| ()).map_err(|e| e.to_string())
}

#[derive(Clone, Copy)]
struct OptionSpec {
    name: &'static str,
    takes_value: bool,
}

fn validate_options(command: &str, args: &[String], specs: &[OptionSpec]) -> Result<(), String> {
    let mut i = 0;
    while let Some(arg) = args.get(i) {
        if let Some(name) = arg.strip_prefix("--") {
            let Some(spec) = specs.iter().find(|spec| spec.name == arg) else {
                return Err(format!("{command}: unknown option --{name}"));
            };
            if spec.takes_value && args.get(i + 1).is_some_and(|value| !value.starts_with("--")) {
                i += 2;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    Ok(())
}

const NO_OPTIONS: &[OptionSpec] = &[];

const UBPLOT_OPTIONS: &[OptionSpec] = &[
    OptionSpec { name: "--folder", takes_value: true },
    OptionSpec { name: "--out", takes_value: true },
    OptionSpec { name: "--mode", takes_value: true },
    OptionSpec { name: "--pages-per-file", takes_value: true },
    OptionSpec { name: "--max-files", takes_value: true },
    OptionSpec { name: "--max-depth", takes_value: true },
    OptionSpec { name: "--jobs-dir", takes_value: true },
    OptionSpec { name: "--templates", takes_value: true },
    OptionSpec { name: "--layouts", takes_value: false },
];

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
struct UbplotOptions {
    folder: Option<String>,
    file: Option<String>,
    out: String,
    mode: &'static str,
    pages_per_file: u32,
    max_files: u32,
    max_depth: u32,
    layouts: bool,
    jobs_dir: std::path::PathBuf,
    templates: Option<String>,
}

#[cfg(not(target_arch = "wasm32"))]
fn parse_ubplot_args(args: &[String]) -> Result<UbplotOptions, String> {
    validate_options("ubplot", args, UBPLOT_OPTIONS)?;
    let mut options = UbplotOptions {
        folder: None,
        file: None,
        out: String::new(),
        mode: "merged",
        pages_per_file: 256,
        max_files: 1000,
        max_depth: 16,
        layouts: false,
        jobs_dir: std::path::PathBuf::new(),
        templates: None,
    };
    let mut seen = std::collections::BTreeSet::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        if !arg.starts_with('-') {
            if options.file.replace(arg.clone()).is_some() {
                return Err("ubplot: supply one source file or --folder DIR".into());
            }
            continue;
        }
        if !seen.insert(arg.as_str()) {
            return Err(format!("ubplot: {arg} given more than once"));
        }
        if arg == "--layouts" {
            options.layouts = true;
            continue;
        }
        let value = it.next().filter(|value| !value.is_empty() && !value.starts_with("--"));
        let value = value.ok_or_else(|| format!("ubplot: {arg} needs a value"))?;
        let number = |min, max| -> Result<u32, String> {
            value
                .parse::<u32>()
                .ok()
                .filter(|number| (min..=max).contains(number))
                .ok_or_else(|| format!("ubplot: {arg} must be within {min}..={max}"))
        };
        match arg.as_str() {
            "--folder" => options.folder = Some(value.clone()),
            "--out" => options.out = value.clone(),
            "--jobs-dir" => options.jobs_dir = value.into(),
            "--templates" => options.templates = Some(value.clone()),
            "--mode" => {
                options.mode = match value.as_str() {
                    "merged" => "merged",
                    "per-sheet" => "split",
                    _ => return Err("ubplot: --mode must be merged or per-sheet".into()),
                };
            }
            "--pages-per-file" => options.pages_per_file = number(1, 256)?,
            "--max-files" => options.max_files = number(1, 5000)?,
            "--max-depth" => options.max_depth = number(0, 32)?,
            _ => return Err(format!("ubplot: unknown argument {arg}")),
        }
    }
    if options.folder.is_some() == options.file.is_some() {
        return Err("ubplot: supply one source file or --folder DIR".into());
    }
    if options.out.is_empty() {
        return Err("ubplot: --out is required".into());
    }
    if options.file.is_some() && ["--max-files", "--max-depth", "--layouts"].iter().any(|option| seen.contains(option)) {
        return Err("ubplot: --max-files, --max-depth and --layouts require --folder".into());
    }
    let extension = |path: &str, allowed: &[&str]| {
        let ext = std::path::Path::new(path).extension().and_then(|ext| ext.to_str());
        ext.is_some_and(|ext| allowed.iter().any(|allowed| ext.eq_ignore_ascii_case(allowed)))
    };
    if let Some(file) = &options.file {
        if !extension(file, &["dwg", "dxf"]) {
            return Err("ubplot: source file must be DWG or DXF".into());
        }
        if !extension(&options.out, &["pdf"]) {
            return Err("ubplot: single-file --out must be a PDF path".into());
        }
    }
    let output_dir = if options.folder.is_some() {
        std::path::Path::new(&options.out)
    } else {
        std::path::Path::new(&options.out).parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."))
    };
    if options.jobs_dir.as_os_str().is_empty() {
        options.jobs_dir = output_dir.join(".ubplot-jobs");
    }
    for path in options.folder.iter().chain(&options.file).chain(&options.templates).chain(std::iter::once(&options.out)) {
        if path.is_empty() || path.len() > 4096 || path.contains('\0') {
            return Err("ubplot: paths must contain 1 to 4096 bytes without NUL".into());
        }
    }
    if options.jobs_dir.as_os_str().len() > 4096 || options.jobs_dir.to_string_lossy().contains('\0') {
        return Err("ubplot: --jobs-dir path exceeds supported limits".into());
    }
    Ok(options)
}

#[cfg(not(target_arch = "wasm32"))]
fn read_ubplot_templates(path: &str) -> Result<cadcraft_engine::sheetplan::FrameRegistry, String> {
    use std::io::Read;

    // Match the registry parser's 2 MiB cap before allocating file contents.
    const MAX_TEMPLATE_BYTES: u64 = 2 * 1024 * 1024;
    let read = || -> Result<cadcraft_engine::sheetplan::FrameRegistry, String> {
        let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
        let mut text = String::new();
        file.take(MAX_TEMPLATE_BYTES + 1).read_to_string(&mut text).map_err(|error| error.to_string())?;
        if text.len() as u64 > MAX_TEMPLATE_BYTES {
            return Err("registry import exceeds 2 MiB".into());
        }
        cadcraft_engine::sheetplan::FrameRegistry::from_json(&text)
    };
    read().map_err(|error| format!("ubplot: --templates {path}: {error}"))
}

#[cfg(not(target_arch = "wasm32"))]
fn run_ubplot(options: UbplotOptions, registry: Option<cadcraft_engine::sheetplan::FrameRegistry>) -> Result<Value, String> {
    use cadcraft_engine::sheetplan::queue::{DirJobStore, MAX_MANIFEST_BYTES};

    let mut session = Session::empty();
    if let Some(registry) = registry {
        session.ubplot.registry = registry;
    }
    session.set_job_store(Box::new(DirJobStore::new(options.jobs_dir)));
    if let Some(folder) = options.folder {
        return session
            .execute(
                "ubplot.folder",
                &json!({
                    "folder": folder, "out": options.out, "mode": options.mode,
                    "pagesPerFile": options.pages_per_file, "maxFiles": options.max_files,
                    "maxDepth": options.max_depth, "layouts": options.layouts,
                }),
            )
            .map_err(|error| error.to_string());
    }
    let file = options.file.ok_or("ubplot: source file is missing")?;
    let file = std::fs::canonicalize(&file).map_err(|error| format!("ubplot: {file}: {error}"))?;
    let file = file.to_str().ok_or("ubplot: source path must be UTF-8")?;
    let source = cadcraft_engine::sheetplan::queue::folder::folder_source(file, &session.ubplot.registry, false)?;
    let blocked: Vec<_> = source
        .plan
        .sheets
        .iter()
        .flat_map(|sheet| {
            sheet
                .issues
                .iter()
                .filter(|issue| issue.severity == cadcraft_engine::sheetplan::Severity::Block)
                .map(|issue| format!("{}: {}: {}", sheet.sheet_id, issue.code, issue.message))
        })
        .collect();
    if !blocked.is_empty() {
        return Err(format!("ubplot: PLAN_HAS_BLOCKED: {}", blocked.join("; ")));
    }
    open(&mut session, file)?;
    let response = session
        .execute(
            "ubplot.publish",
            &json!({
                "plan": source.plan, "path": options.out, "mode": options.mode,
                "pagesPerFile": options.pages_per_file, "background": true,
            }),
        )
        .map_err(|error| error.to_string())?;
    let id = response.get("jobId").and_then(Value::as_str).ok_or("ubplot: queue did not return a jobId")?;
    let store = session.job_store_mut().ok_or("ubplot: job store is missing")?;
    if store.read_artifact(id, "folder.json")?.is_none() {
        let manifest = store.read_manifest(id)?.ok_or("ubplot: stored manifest is missing")?;
        if manifest.len() > MAX_MANIFEST_BYTES {
            return Err("ubplot: manifest exceeds supported limits".into());
        }
        // File jobs must reread and verify the source on resume just like folder jobs.
        store.commit(id, &[("folder.json".into(), b"true".to_vec())], &manifest)?;
    }
    session.execute("ubplot.jobs", &json!({"action": "resume", "jobId": id})).map_err(|error| error.to_string())
}

#[cfg(not(target_arch = "wasm32"))]
fn compare_ubplot(args: &[String]) -> Result<bool, String> {
    use std::io::Read;

    let (a, b, tol) = match args {
        [flag, a, b] if flag == "--compare" => (a, b, None),
        [flag, a, b, option, tol] if flag == "--compare" && option == "--tol" => (a, b, Some(tol)),
        _ => return Err("use --compare A.json B.json [--tol X]".into()),
    };
    let mut params = serde_json::Map::new();
    if let Some(tol) = tol {
        let tol = tol.parse::<f64>().map_err(|_| "tol must be a number")?;
        if !tol.is_finite() || tol <= 0.0 || tol > 1.0 {
            return Err("tol must be finite and within 0 < tol <= 1".into());
        }
        params.insert("tol".into(), json!(tol));
    }
    let read = |path: &str| -> Result<Value, String> {
        const MAX_PLAN_BYTES: u64 = 64 * 1024 * 1024;
        let file = std::fs::File::open(path).map_err(|error| format!("{path}: {error}"))?;
        let mut text = String::new();
        file.take(MAX_PLAN_BYTES + 1).read_to_string(&mut text).map_err(|error| format!("{path}: {error}"))?;
        if text.len() as u64 > MAX_PLAN_BYTES {
            return Err(format!("{path}: plan exceeds 64 MiB"));
        }
        serde_json::from_str(&text).map_err(|error| format!("{path}: {error}"))
    };
    params.insert("a".into(), read(a)?);
    params.insert("b".into(), read(b)?);
    let result = Session::empty().execute("ubplot.compare", &Value::Object(params)).map_err(|error| error.to_string())?;
    let diffs = result.get("diffs").and_then(Value::as_array).ok_or("comparison did not return diffs")?;
    for diff in diffs {
        outln!("{}", serde_json::to_string(diff).map_err(|error| error.to_string())?);
    }
    result.get("same").and_then(Value::as_bool).ok_or_else(|| "comparison did not return same".into())
}

#[cfg(not(target_arch = "wasm32"))]
fn ubplot(args: &[String]) -> ExitCode {
    if args.iter().any(|arg| matches!(arg.as_str(), "--compare" | "--tol")) {
        return match compare_ubplot(args) {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::FAILURE,
            Err(error) => {
                eprintln!("ubplot: {error}");
                ExitCode::from(2)
            }
        };
    }
    let options = match parse_ubplot_args(args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    let registry = match options.templates.as_deref().map(read_ubplot_templates).transpose() {
        Ok(registry) => registry,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    let result = run_ubplot(options, registry).and_then(|response| {
        let manifest = response.get("manifest").ok_or("ubplot: queue did not return a manifest")?;
        outln!("{}", serde_json::to_string(manifest).map_err(|error| error.to_string())?);
        if manifest.get("status").and_then(Value::as_str) == Some("DONE") {
            return Ok(());
        }
        if let Some(sheets) = manifest.get("sheets").and_then(Value::as_array) {
            for sheet in sheets {
                if sheet.get("status").and_then(Value::as_str).is_some_and(|status| matches!(status, "FAILED" | "BLOCKED")) {
                    eprintln!(
                        "ubplot: {}: {}",
                        sheet.get("sheet_id").and_then(Value::as_str).unwrap_or("unknown sheet"),
                        sheet.get("issues").unwrap_or(&Value::Null),
                    );
                }
            }
        }
        Err(format!("ubplot: job ended with status {}", manifest.get("status").unwrap_or(&Value::Null)))
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn ubplot(args: &[String]) -> ExitCode {
    if let Err(error) = validate_options("ubplot", args, UBPLOT_OPTIONS) {
        eprintln!("{error}");
        return ExitCode::from(2);
    }
    eprintln!("ubplot is only in the desktop app");
    ExitCode::FAILURE
}

fn info(path: &str) -> Result<(), String> {
    let mut s = Session::empty();
    open(&mut s, path)?;
    let v = s.execute("drawing.inspect", &json!({ "entities": false })).map_err(|e| e.to_string())?;
    outln!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
    Ok(())
}

fn export(s: &Session, out: &str) -> Result<(), String> {
    export_framed(s, out, None)
}

/// Write the drawing to `out` and say what the file leaves out. Writing over the file the drawing
/// was opened from is refused when the new file would leave out something that file holds.
fn export_framed(s: &Session, out: &str, window: Option<Bounds2>) -> Result<(), String> {
    use cadcraft_engine::cmd::file::{data_not_saved_message, drops_unknown, not_saved_message, objects_not_saved_message, same_file};
    let d = s.doc().map_err(|e| e.to_string())?;
    let (bytes, dropped) = if drops_unknown(out) {
        cadcraft_io::write_reported(d, out, &cadcraft_io::SaveOptions::default()).map_err(|e| e.to_string())?
    } else {
        (cadcraft_io::write_framed(d, out, window).map_err(|e| e.to_string())?, cadcraft_io::Dropped::default())
    };
    let unreadable = !d.read_notes.is_empty() || !d.skipped_records.is_empty();
    let source = s.state().ok().and_then(|st| st.source_path.clone());
    if (!dropped.is_empty() || unreadable) && source.is_some_and(|src| same_file(&src, out)) {
        let name = std::path::Path::new(out).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| out.to_string());
        return Err(format!(
            "Not saved over {name}: the new file would leave out data the original holds. Write it to another file; the original stays as it was."
        ));
    }
    std::fs::write(out, &bytes).map_err(|e| format!("{out}: {e}"))?;
    eprintln!("wrote {out} ({} bytes)", bytes.len());
    for m in [not_saved_message(&dropped.entities), objects_not_saved_message(&dropped.objects), data_not_saved_message(&dropped.data)]
        .into_iter()
        .flatten()
    {
        eprintln!("{m}");
    }
    Ok(())
}

fn sample(args: &[String]) -> Result<(), String> {
    let (Some(which), Some(out)) = (args.first(), args.get(1)) else { return Err(USAGE.into()) };
    let d = match which.as_str() {
        "bracket" => cadcraft_engine::sample::bracket(),
        "floorplan" | "floor" => cadcraft_engine::sample::floor_plan(),
        other => return Err(format!("unknown sample `{other}` (bracket, floorplan)")),
    };
    let bytes = cadcraft_io::write(&d, out).map_err(|e| e.to_string())?;
    std::fs::write(out, &bytes).map_err(|e| format!("{out}: {e}"))?;
    eprintln!("wrote {out} ({} bytes)", bytes.len());
    Ok(())
}

/// Reject an explicit framing option without an image output to apply it to.
fn check_framed_output(framing: Framing, out: Option<&str>) -> Result<(), String> {
    match out {
        _ if framing == Framing::Auto => Ok(()),
        Some(o) if !cadcraft_io::is_image(o) => Err(format!("--window/--view only apply to image output (png, svg, pdf), not `{o}`")),
        Some(_) => Ok(()),
        None => Err("--window/--view need an image output (--export OUT.png|svg|pdf)".into()),
    }
}

fn convert(args: &[String]) -> Result<(), String> {
    let mut framing = Framing::Auto;
    let mut files = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if !framing_option(a, &mut it, &mut framing)? {
            files.push(a);
        }
    }
    let [i, o] = files.as_slice() else { return Err(USAGE.into()) };
    check_framed_output(framing, Some(o))?;
    let mut s = Session::empty();
    open(&mut s, i)?;
    if let Some(m) = skipped_message(s.doc().map_err(|e| e.to_string())?, i) {
        eprintln!("{m}");
    }
    if cadcraft_io::is_image(o)
        && let Some(m) = undrawn_message(s.doc().map_err(|e| e.to_string())?, i)
    {
        eprintln!("{m}");
    }
    let window = export_window(&s, framing, None)?;
    export_framed(&s, o, window)
}

/// The warning for the model-space entities of `path` an image can't show, by type (those kept
/// as unknown objects, `Proxy` in `info`), or `None` when there are none.
fn undrawn_message(d: &cadcraft_engine::doc::Drawing, path: &str) -> Option<String> {
    let mut types: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    for e in d.model.iter() {
        if let cadcraft_engine::doc::EntityKind::Unknown(u) = &e.kind {
            let n = types.entry(u.dxf_type.as_str()).or_insert(0);
            *n = n.saturating_add(1);
        }
    }
    let n = types.values().fold(0usize, |a, n| a.saturating_add(*n));
    if n == 0 {
        return None;
    }
    let list: Vec<String> = types.iter().map(|(t, n)| format!("{t}: {n}")).collect();
    let entities = if n == 1 { "entity" } else { "entities" };
    Some(format!("{path}: {n} {entities} not drawn ({})", list.join(", ")))
}

/// The warning for the records of `path` the reader could not place, or `None` when there are none.
fn skipped_message(d: &cadcraft_engine::doc::Drawing, path: &str) -> Option<String> {
    let n = d.skipped_records.values().fold(0usize, |a, n| a.saturating_add(*n));
    if n == 0 {
        return None;
    }
    let list: Vec<String> = d.skipped_records.iter().map(|(section, n)| format!("{section}: {n}")).collect();
    let records = if n == 1 { "record" } else { "records" };
    Some(format!("{path}: {n} {records} could not be read and are left out ({})", list.join(", ")))
}

fn run(args: &[String]) -> Result<(), String> {
    let mut s = Session::empty();
    let mut it = args.iter();
    let mut save = None;
    let mut exp: Option<String> = None;
    let mut framing = Framing::Auto;
    let mut steps: Vec<(String, String)> = Vec::new();
    while let Some(a) = it.next() {
        if framing_option(a, &mut it, &mut framing)? {
            continue;
        }
        match a.as_str() {
            "--sample" => {
                s.open_drawing(cadcraft_engine::sample::default_sample(), "Bracket", None);
            }
            "--metric" => {
                s.new_drawing(true);
            }
            "--script" => steps.push(("script".into(), it.next().ok_or("--script needs text")?.replace("\\n", "\n"))),
            "--script-file" => {
                let p = it.next().ok_or("--script-file needs a path")?;
                steps.push(("script".into(), std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}"))?));
            }
            "--cmd" => steps.push(("cmd".into(), it.next().ok_or("--cmd needs `id {json}`")?.clone())),
            "--save" => save = Some(it.next().ok_or("--save needs a path")?.clone()),
            "--export" => exp = Some(it.next().ok_or("--export needs a path")?.clone()),
            f if !f.starts_with("--") => open(&mut s, f)?,
            other => return Err(format!("unknown option {other}")),
        }
    }
    if s.docs.is_empty() {
        s.new_drawing(false);
    }
    check_framed_output(framing, exp.as_deref())?;
    let before = model_views(&s);
    for (kind, body) in steps {
        match kind.as_str() {
            "script" => s.script(&body).map_err(|e| e.to_string())?,
            _ => {
                let (id, json) = body.split_once(' ').unwrap_or((&body, "{}"));
                let params: Value = serde_json::from_str(json).map_err(|e| format!("--cmd {id}: {e}"))?;
                let r = s.execute(id, &params).map_err(|e| e.to_string())?;
                if !r.is_null() {
                    outln!("{r}");
                }
            }
        }
    }
    for l in &s.log {
        eprintln!("{l}");
    }
    if let Some(p) = save {
        export(&s, &p)?;
    }
    if let Some(p) = exp {
        let window = if cadcraft_io::is_image(&p) { export_window(&s, framing, Some(&before))? } else { None };
        export_framed(&s, &p, window)?;
    }
    Ok(())
}

/// Small deterministic generator (xorshift64*) so perf runs are repeatable without a dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next()
    }
}

/// A synthetic drawing with `n` mixed entities (lines, circles, arcs, polylines, text) spread
/// over a square whose side grows with sqrt(n), so density stays constant.
fn synthetic(n: usize, side: f64) -> Result<cadcraft_engine::doc::Drawing, String> {
    use cadcraft_engine::doc::{self as d, Common, EntityKind, Space};
    use cadcraft_engine::geom::{PolyVertex, Vec2, Vec3};
    let mut dr = d::Drawing::new_imperial();
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    let v3 = |x: f64, y: f64| Vec3::new(x, y, 0.0);
    for i in 0..n {
        let (x, y) = (r.range(0.0, side), r.range(0.0, side));
        let s = r.range(0.5, 8.0);
        let kind = match i % 5 {
            0 => EntityKind::Line(d::Line { a: v3(x, y), b: v3(x + r.range(-s, s), y + r.range(-s, s)) }),
            1 => EntityKind::Circle(d::Circle { center: v3(x, y), radius: s * 0.5 }),
            2 => EntityKind::Arc(d::Arc { center: v3(x, y), radius: s * 0.5, start: r.range(0.0, 3.0), end: r.range(3.2, 6.2) }),
            3 => EntityKind::LwPolyline(d::LwPolyline {
                vertices: (0..6)
                    .map(|k| PolyVertex {
                        p: Vec2::new(x + f64::from(k) * s * 0.3, y + r.range(-s, s) * 0.3),
                        bulge: if k == 2 { 0.4 } else { 0.0 },
                        start_width: 0.0,
                        end_width: 0.0,
                    })
                    .collect(),
                closed: i % 2 == 0,
                const_width: 0.0,
                elevation: 0.0,
                plinegen: false,
            }),
            _ => EntityKind::Text(d::Text {
                insert: v3(x, y),
                align_pt: None,
                height: s * 0.2,
                value: format!("T{i}"),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: "Standard".into(),
                halign: d::HAlign::Left,
                valign: d::VAlign::Baseline,
            }),
        };
        dr.add(&Space::Model, Common::default(), kind).map_err(|e| e.to_string())?;
    }
    Ok(dr)
}

/// `perf FILE`: the display list built as the canvas builds it (a 1600 x 1000 px view at the
/// drawing's centre: tolerance, dash level of detail and view window from the zoom band), at
/// zoom extents and zoomed in 4x at a time, next to the full-detail build plots use.
fn perf_file(path: &str) -> Result<(), String> {
    use cadcraft_engine::geom::{Bounds2, Vec2};
    use cadcraft_engine::render::{Options, build};
    use std::time::Instant;
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    let mut s = Session::empty();
    let t = Instant::now();
    open(&mut s, path)?;
    let open_ms = ms(t);
    let st = s.state().map_err(|e| e.to_string())?;
    let (d, space) = (&st.doc, &st.space);
    let ext = d.extents(space);
    let size = ext.width().max(ext.height());
    if ext.is_empty() || !(size.is_finite() && size > 0.0) {
        return Err("perf: the drawing is empty".into());
    }
    outln!("open {open_ms:.0} ms, {} entities, extents {:.1} x {:.1}", d.entity_count(), ext.width(), ext.height());
    outln!("{:>8} {:>10} {:>10}", "zoom", "build ms", "prims");
    let mut finest = Options::default();
    for k in 0..5 {
        let zoom = 4f64.powi(k);
        let h = size / zoom;
        let pixel = 2f64.powi((h / 1000.0).max(1e-300).log2().floor() as i32);
        let half = Vec2::new(h * 0.8, h * 0.5);
        let visible = Bounds2::new(ext.center() - half, ext.center() + half);
        let screen = Options { tolerance: pixel * 0.5, min_dash: pixel * 2.0, view: Some(visible.expand(h * 0.8)), ..Default::default() };
        let t = Instant::now();
        let n = build(d, space, &screen).prims.len();
        outln!("{:>7}x {:>10.1} {n:>10}", zoom, ms(t));
        finest = screen;
    }
    // Plots: every pattern line, everywhere (last, so its large list doesn't weigh on the above).
    let t = Instant::now();
    let n = build(d, space, &Options { min_dash: 0.0, view: None, ..finest }).prims.len();
    outln!("{:>8} {:>10.1} {n:>10}", "full", ms(t));
    Ok(())
}

fn perf(args: &[String]) -> Result<(), String> {
    use cadcraft_engine::doc::Space;
    use cadcraft_engine::geom::{Bounds2, Vec2};
    use cadcraft_engine::{select, snap};
    use std::time::Instant;
    if let Some(path) = args.first().filter(|a| a.parse::<usize>().is_err()) {
        return perf_file(path);
    }
    let n: usize = match args.first() {
        Some(a) => a.parse().map_err(|_| format!("perf: bad entity count {a}"))?,
        None => 200_000,
    };
    let n = n.clamp(1, 20_000_000);
    let side = (n as f64).sqrt() * 10.0;
    let mut rows: Vec<(String, f64, String)> = Vec::new();
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;

    let t = Instant::now();
    let d = synthetic(n, side)?;
    rows.push(("build synthetic drawing".into(), ms(t), format!("{n} entities")));

    // Display list at a 1600 px wide "zoom extents" view (tolerance = half a pixel).
    let px = side / 1600.0;
    let opts = cadcraft_engine::render::Options { tolerance: px * 0.5, min_dash: px * 2.0, ..Default::default() };
    let t = Instant::now();
    let list = cadcraft_engine::render::build(&d, &Space::Model, &opts);
    rows.push(("display list build".into(), ms(t), format!("{} prims, {} segments", list.prims.len(), list.segment_count())));

    // Hit testing on a zoomed-in view (aperture = 5 px at 0.02 units/px).
    let ap = 0.1;
    let mut r = Rng(42);
    let pts: Vec<Vec2> = (0..1000).map(|_| Vec2::new(r.range(0.0, side), r.range(0.0, side))).collect();
    let t = Instant::now();
    let first = select::pick(&d, &Space::Model, pts.first().copied().unwrap_or(Vec2::ZERO), ap);
    rows.push(("first pick (incl. index build)".into(), ms(t), format!("{first:?}")));
    let t = Instant::now();
    let hits = pts.iter().filter(|p| select::pick(&d, &Space::Model, **p, ap).is_some()).count();
    let total = ms(t);
    rows.push(("pick x1000".into(), total, format!("{hits} hits, {:.3} ms/pick", total / 1000.0)));

    // One edit, then a pick: only the touched chunk is re-indexed.
    let mut edited = d.clone();
    if let Some(h) = edited.model.last().map(|e| e.handle) {
        edited.model.modify(h, |e| e.common.layer = "0".into());
    }
    let t = Instant::now();
    let _ = select::pick(&edited, &Space::Model, pts.first().copied().unwrap_or(Vec2::ZERO), ap);
    rows.push(("pick after one edit (incremental re-index)".into(), ms(t), String::new()));

    let mut sel = 0usize;
    let t = Instant::now();
    for k in 0..20 {
        let c = Vec2::new(r.range(0.0, side), r.range(0.0, side));
        let half = side * 0.05;
        sel += select::select_window(&d, &Space::Model, Bounds2::new(c - Vec2::new(half, half), c + Vec2::new(half, half)), k % 2 == 1).len();
    }
    rows.push(("window/crossing select x20 (10% side)".into(), ms(t), format!("{sel} selected")));

    let t = Instant::now();
    let fence: Vec<Vec2> = (0..4).map(|_| Vec2::new(r.range(0.0, side), r.range(0.0, side))).collect();
    let fsel = select::select_fence(&d, &Space::Model, &fence).len();
    rows.push(("fence select (3 legs)".into(), ms(t), format!("{fsel} selected")));

    let osmode = snap::mode::END | snap::mode::MID | snap::mode::CEN | snap::mode::QUA | snap::mode::INT;
    let t = Instant::now();
    let snaps = pts.iter().filter(|p| snap::osnap(&d, &Space::Model, **p, ap * 2.0, osmode, None, false).is_some()).count();
    let total = ms(t);
    rows.push(("osnap x1000".into(), total, format!("{snaps} hits, {:.3} ms/query", total / 1000.0)));

    let t = Instant::now();
    let bytes = cadcraft_io::write(&d, "perf.dxf").map_err(|e| e.to_string())?;
    rows.push(("DXF write".into(), ms(t), format!("{:.1} MB", bytes.len() as f64 / 1e6)));
    let t = Instant::now();
    let back = cadcraft_io::read(&bytes, "perf.dxf").map_err(|e| e.to_string())?;
    rows.push(("DXF read".into(), ms(t), format!("{} entities", back.entity_count())));

    outln!("{:<40} {:>12}  notes", "operation", "ms");
    outln!("{}", "-".repeat(80));
    for (name, t, note) in rows {
        outln!("{name:<40} {t:>12.2}  {note}");
    }
    Ok(())
}

/// The backend `cadcraft-cli mcp` serves from.
#[derive(Debug, PartialEq, Eq)]
enum McpTarget {
    /// An in-process drawing session (no `--connect`).
    Headless,
    /// The running app's control channel at `HOST:PORT`; `lazy`: reached at the first call;
    /// `launch`: opened then if it isn't running.
    Connect { addr: String, lazy: bool, launch: bool },
}

/// Parses the arguments after `mcp`. `--connect` must be followed by a `HOST:PORT`; a missing,
/// empty or flag-like value is an error, never a silent fall back to a headless session (#103).
fn parse_mcp_args(args: &[String]) -> Result<McpTarget, String> {
    let mut addr: Option<String> = None;
    let (mut lazy, mut launch) = (false, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--connect" => {
                let a = it
                    .next()
                    .map(|v| v.trim())
                    .filter(|v| !v.is_empty() && !v.starts_with('-'))
                    .ok_or("--connect needs HOST:PORT (the app's --control port, e.g. 127.0.0.1:7979)")?;
                if addr.is_some() {
                    return Err("--connect given more than once".into());
                }
                addr = Some(a.to_string());
            }
            "--lazy" => lazy = true,
            "--launch" => launch = true,
            other => return Err(format!("mcp: unknown argument {other}\n{USAGE}")),
        }
    }
    match addr {
        // `--launch` connects at the first call too (the app opens then).
        Some(addr) => Ok(McpTarget::Connect { addr, lazy: lazy || launch, launch }),
        None if lazy || launch => Err("--lazy and --launch need --connect HOST:PORT".into()),
        None => Ok(McpTarget::Headless),
    }
}

fn mcp(args: &[String]) -> Result<(), String> {
    let backend: Box<dyn cadcraft_mcp::Backend> = match parse_mcp_args(args)? {
        McpTarget::Connect { addr, lazy: true, launch } => Box::new(cadcraft_mcp::Remote::lazy(&addr, launch)),
        McpTarget::Connect { addr, .. } => match cadcraft_mcp::Remote::connect(&addr) {
            Ok(r) => Box::new(r),
            Err(e) => return Err(format!("cadcraft-cli: cannot connect to {addr}: {e}")),
        },
        McpTarget::Headless => Box::new(cadcraft_mcp::Headless::default()),
    };
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    cadcraft_mcp::Server::new(backend).serve(stdin.lock(), stdout.lock()).map_err(|e| e.to_string())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod ubplot_args_tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).into()).collect()
    }

    #[test]
    fn ubplot_parses_both_forms_and_jobs_defaults() {
        let options = parse_ubplot_args(&args(&["--folder", "drawings", "--out", "published", "--layouts"])).unwrap();
        assert_eq!(options.folder.as_deref(), Some("drawings"));
        assert_eq!(options.mode, "merged");
        assert_eq!(options.pages_per_file, 256);
        assert!(options.templates.is_none());
        assert!(options.layouts);
        assert_eq!(options.jobs_dir, std::path::Path::new("published").join(".ubplot-jobs"));
        let options =
            parse_ubplot_args(&args(&["drawing.DXF", "--out", "published/set.pdf", "--mode", "per-sheet", "--templates", "frames.json"])).unwrap();
        assert_eq!(options.templates.as_deref(), Some("frames.json"));
        assert_eq!(options.file.as_deref(), Some("drawing.DXF"));
        assert_eq!(options.mode, "split");
        assert_eq!(options.jobs_dir, std::path::Path::new("published").join(".ubplot-jobs"));
        let options = parse_ubplot_args(&args(&["drawing.dwg", "--out", "set.pdf", "--jobs-dir", "custom"])).unwrap();
        assert_eq!(options.jobs_dir, std::path::Path::new("custom"));
        let options = parse_ubplot_args(&args(&["--folder", "drawings", "--out", "published", "--templates", "office frames.json"])).unwrap();
        assert_eq!(options.templates.as_deref(), Some("office frames.json"));
    }

    #[test]
    fn ubplot_rejects_bad_values_before_execution() {
        for tail in [
            vec!["--pages-per-file", "0"],
            vec!["--pages-per-file", "257"],
            vec!["--pages-per-file", "18446744073709551616"],
            vec!["--max-files", "0"],
            vec!["--max-files", "5001"],
            vec!["--max-depth", "33"],
            vec!["--max-depth", "-1"],
            vec!["--mode", "split"],
            vec!["--mode"],
            vec!["--out", "other"],
            vec!["--jobs-dir", ""],
            vec!["--templates"],
            vec!["--templates", ""],
            vec!["--templates", "one.json", "--templates", "two.json"],
            vec!["--templates", "bad\0path"],
            vec!["extra.dxf"],
        ] {
            let mut input = args(&["--folder", "drawings", "--out", "published"]);
            input.extend(args(&tail));
            assert!(parse_ubplot_args(&input).is_err(), "{input:?}");
        }
        for input in [
            vec![],
            vec!["drawing.dxf", "--out", "out.png"],
            vec!["drawing.pdf", "--out", "out.pdf"],
            vec!["drawing.dxf", "--out", "out.pdf", "--layouts"],
            vec!["drawing.dxf", "--out", "out.pdf", "--max-depth", "1"],
        ] {
            assert!(parse_ubplot_args(&args(&input)).is_err(), "{input:?}");
        }
    }
}

#[cfg(test)]
mod mcp_args_tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn mcp_without_connect_is_headless() {
        assert_eq!(parse_mcp_args(&args(&[])), Ok(McpTarget::Headless));
    }

    #[test]
    fn mcp_connect_with_address_selects_remote() {
        let to = |addr: &str, lazy, launch| Ok(McpTarget::Connect { addr: addr.into(), lazy, launch });
        assert_eq!(parse_mcp_args(&args(&["--connect", "127.0.0.1:7979"])), to("127.0.0.1:7979", false, false));
        assert_eq!(parse_mcp_args(&args(&["--connect", "localhost:7979"])), to("localhost:7979", false, false));
        assert_eq!(parse_mcp_args(&args(&["--lazy", "--connect", "localhost:7979"])), to("localhost:7979", true, false));
        assert_eq!(parse_mcp_args(&args(&["--connect", "localhost:7979", "--launch"])), to("localhost:7979", true, true));
        // Without an app to reach they mean nothing: never a headless session.
        assert!(parse_mcp_args(&args(&["--lazy"])).is_err());
        assert!(parse_mcp_args(&args(&["--launch"])).is_err());
    }

    #[test]
    fn mcp_connect_without_address_is_an_error_not_headless() {
        for bad in [&["--connect"][..], &["--connect", ""], &["--connect", "  "], &["--connect", "--foo"], &["--connect", "-v"]] {
            let r = parse_mcp_args(&args(bad));
            let Err(e) = r else { panic!("{bad:?} should be rejected, got {r:?}") };
            assert!(e.contains("--connect needs HOST:PORT"), "{bad:?}: {e}");
        }
    }

    #[test]
    fn mcp_rejects_unknown_and_repeated_arguments() {
        assert!(parse_mcp_args(&args(&["--conect", "127.0.0.1:7979"])).is_err());
        assert!(parse_mcp_args(&args(&["127.0.0.1:7979"])).is_err());
        assert!(parse_mcp_args(&args(&["--connect", "127.0.0.1:1", "--connect", "127.0.0.1:2"])).is_err());
    }
}

fn main() -> ExitCode {
    let code = cli();
    if STDOUT_ERROR.load(Ordering::Relaxed) { ExitCode::FAILURE } else { code }
}

fn cli() -> ExitCode {
    install_io();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest: Vec<String> = args.iter().skip(1).cloned().collect();
    let r = match args.first().map(String::as_str) {
        Some("info") => validate_options("info", &rest, NO_OPTIONS).and_then(|_| rest.first().ok_or_else(|| USAGE.to_string())).and_then(|p| info(p)),
        Some("convert") => convert(&rest),
        Some("run") => run(&rest),
        Some("ubplot") => return ubplot(&rest),
        Some("perf") => validate_options("perf", &rest, NO_OPTIONS).and_then(|_| perf(&rest)),
        Some("sample") => validate_options("sample", &rest, NO_OPTIONS).and_then(|_| sample(&rest)),
        Some("commands") => validate_options("commands", &rest, NO_OPTIONS).map(|_| {
            let s = Session::new();
            let f = rest.first().map(|x| x.to_ascii_lowercase());
            let v: Vec<Value> = cadcraft_engine::command_specs()
                .iter()
                .filter(|c| f.as_ref().is_none_or(|f| c.id.contains(f.as_str()) || c.label.to_ascii_lowercase().contains(f.as_str())))
                .map(|c| serde_json::to_value(c.info(&s)).unwrap_or_default())
                .collect();
            outln!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
        }),
        Some("mcp") => mcp(&rest),
        Some("--version" | "-V") => {
            outln!("cadcraft-cli {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("--help" | "-h" | "help") => {
            outln!("{USAGE}");
            Ok(())
        }
        _ => Err(USAGE.into()),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(x0: f64, y0: f64, x1: f64, y1: f64) -> Bounds2 {
        Bounds2::new(Vec2::new(x0, y0), Vec2::new(x1, y1))
    }

    fn sample_session() -> Session {
        let mut s = Session::empty();
        s.open_drawing(cadcraft_engine::sample::default_sample(), "Bracket", None);
        s
    }

    fn view_box(svg: &str) -> String {
        let i = svg.find("viewBox=\"").map(|i| i + 9).unwrap_or(0);
        svg[i..].split('"').next().unwrap_or("").to_string()
    }

    fn assert_near(a: Bounds2, e: Bounds2) {
        let d = (a.min - e.min).len().max((a.max - e.max).len());
        assert!(d < 1e-9, "{a:?} != {e:?}");
    }

    #[test]
    fn window_parses() {
        assert_eq!(parse_window("0,0,30,20"), Ok(b(0.0, 0.0, 30.0, 20.0)));
        assert_eq!(parse_window(" -5.5, -1e3 ,2e3,4 "), Ok(b(-5.5, -1000.0, 2000.0, 4.0)));
    }

    #[test]
    fn hostile_window_is_an_error() {
        for w in [
            "",
            "1,2,3",
            "1,2,3,4,5",
            "a,0,1,1",
            "NaN,0,1,1",
            "0,0,inf,1",
            "0,0,1e400,1",
            "0,0,0,1",
            "0,0,1,0",
            "5,0,1,1",
            "0,5,1,1",
            "-1e300,-1e300,1e300,1e300",
            "0,0,1e-12,1e-12",
        ] {
            assert!(parse_window(w).is_err(), "`{w}` should be rejected");
        }
    }

    #[test]
    fn framing_options() {
        let parse = |args: &[&str]| -> Result<Framing, String> {
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            let mut f = Framing::Auto;
            let mut it = args.iter();
            while let Some(a) = it.next() {
                assert!(framing_option(a, &mut it, &mut f)?, "{a} is a framing option");
            }
            Ok(f)
        };
        assert_eq!(parse(&["--view", "extents"]), Ok(Framing::Extents));
        assert_eq!(parse(&["--view", "CURRENT"]), Ok(Framing::Current));
        assert_eq!(parse(&["--window", "0,0,2,1"]), Ok(Framing::Window(b(0.0, 0.0, 2.0, 1.0))));
        assert!(parse(&["--view"]).is_err());
        assert!(parse(&["--view", "selection"]).is_err());
        assert!(parse(&["--window"]).is_err());
        assert!(parse(&["--window", "0,0,2,1", "--view", "extents"]).is_err());
        assert!(check_framed_output(Framing::Extents, Some("a.dxf")).is_err());
        assert!(check_framed_output(Framing::Extents, None).is_err());
        assert!(check_framed_output(Framing::Extents, Some("a.png")).is_ok());
        assert!(check_framed_output(Framing::Auto, Some("a.dxf")).is_ok());
    }

    #[test]
    fn default_framing_is_extents() {
        // convert: nothing ran, always the extents.
        let s = sample_session();
        assert_eq!(export_window(&s, Framing::Auto, None), Ok(None));
        // run: commands that leave the view alone keep the extents framing.
        let mut s = sample_session();
        let before = model_views(&s);
        s.script("LINE 0,0 10,10\n\n").unwrap();
        assert_eq!(export_window(&s, Framing::Auto, Some(&before)), Ok(None));
        // A fresh drawing too.
        let mut s = Session::empty();
        s.new_drawing(false);
        let before = model_views(&s);
        s.execute("circle", &json!({"center": [0, 0], "radius": 5})).unwrap();
        assert_eq!(export_window(&s, Framing::Auto, Some(&before)), Ok(None));
    }

    #[test]
    fn zoom_window_frames_export() {
        let mut s = sample_session();
        let before = model_views(&s);
        s.execute("zoom", &json!({"mode": "window", "p1": [0, 0], "p2": [30, 20]})).unwrap();
        let w = export_window(&s, Framing::Auto, Some(&before)).unwrap().unwrap();
        // The CLI viewport is 3:2, so a 3:2 window is shown exactly.
        assert_near(w, b(0.0, 0.0, 30.0, 20.0));
        assert_eq!(export_window(&s, Framing::Current, Some(&before)), Ok(Some(w)));
        // --view extents and --window override the zoom.
        assert_eq!(export_window(&s, Framing::Extents, Some(&before)), Ok(None));
        let explicit = b(1.0, 1.0, 2.0, 2.0);
        assert_eq!(export_window(&s, Framing::Window(explicit), Some(&before)), Ok(Some(explicit)));
        // A taller window keeps its height; the 3:2 image adds room left and right.
        s.execute("zoom", &json!({"mode": "center", "center": [5, 5], "height": 4})).unwrap();
        assert_near(export_window(&s, Framing::Auto, Some(&before)).unwrap().unwrap(), b(2.0, 3.0, 8.0, 7.0));
    }

    #[test]
    fn zoom_object_frames_the_selection() {
        let mut s = sample_session();
        let before = model_views(&s);
        // The smallest entity with an area, selected then framed with ZOOM Object.
        let d = s.doc().unwrap();
        let bounds = |e: &cadcraft_engine::doc::Entity| cadcraft_engine::doc::entity_bounds(d, e, 0);
        let e = d
            .model
            .iter()
            .filter(|e| bounds(e).width() > 0.0 && bounds(e).height() > 0.0)
            .min_by(|a, b| bounds(a).width().total_cmp(&bounds(b).width()))
            .unwrap();
        let (h, eb, ext) = (e.handle, bounds(e), d.extents(&Space::Model));
        s.set_selection(vec![h]);
        s.execute("zoom", &json!({"mode": "object"})).unwrap();
        let w = export_window(&s, Framing::Auto, Some(&before)).unwrap().unwrap();
        assert!(w.contains(eb.min) && w.contains(eb.max));
        assert!(w.width() < ext.width() && w.height() < ext.height(), "{w:?} vs extents {ext:?}");
    }

    #[test]
    fn run_export_honours_zoom() {
        let dir = std::env::temp_dir().join(format!("cadcraft-cli-165-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = |n: &str| dir.join(n).to_string_lossy().to_string();
        let run_svg = |extra: &[&str], out: &str| -> String {
            let mut args: Vec<String> = ["--sample"].iter().chain(extra).map(|a| a.to_string()).collect();
            args.extend(["--export".to_string(), path(out)]);
            run(&args).unwrap();
            std::fs::read_to_string(path(out)).unwrap()
        };
        let base = run_svg(&[], "base.svg");
        let zoomed = run_svg(&["--cmd", r#"zoom {"mode":"window","p1":[0,0],"p2":[30,20]}"#], "zoom.svg");
        let window = run_svg(&["--window", "0,0,30,20"], "window.svg");
        let forced = run_svg(&["--cmd", r#"zoom {"mode":"window","p1":[0,0],"p2":[30,20]}"#, "--view", "extents"], "forced.svg");
        assert_ne!(view_box(&zoomed), view_box(&base));
        assert_eq!(view_box(&zoomed), "0 0 30.000000 20.000000");
        assert_eq!(zoomed, window);
        assert_eq!(forced, base);
        // Hostile --window: a clear error, nothing written.
        let bad: Vec<String> = ["--sample", "--window", "0,0,NaN,1", "--export", &path("bad.png")].iter().map(|a| a.to_string()).collect();
        assert!(run(&bad).unwrap_err().contains("--window"));
        assert!(!dir.join("bad.png").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).into()).collect()
    }

    #[test]
    fn validators_accept_only_the_documented_options() {
        assert!(validate_options("info", &args(&["file.dxf"]), NO_OPTIONS).is_ok());
        assert!(validate_options("perf", &args(&["100"]), NO_OPTIONS).is_ok());
        assert!(validate_options("sample", &args(&["bracket", "out.dxf"]), NO_OPTIONS).is_ok());
        assert!(validate_options("commands", &args(&["line"]), NO_OPTIONS).is_ok());
        for (command, specs) in [("info", NO_OPTIONS), ("perf", NO_OPTIONS), ("sample", NO_OPTIONS), ("commands", NO_OPTIONS)] {
            assert!(validate_options(command, &args(&["--typo"]), specs).is_err());
        }
    }

    #[test]
    fn unknown_options_are_rejected_before_side_effects() {
        assert_eq!(validate_options("info", &args(&["missing.dxf", "--typo"]), NO_OPTIONS), Err("info: unknown option --typo".into()));
        assert_eq!(validate_options("perf", &args(&["1", "--typo"]), NO_OPTIONS), Err("perf: unknown option --typo".into()));
        assert_eq!(validate_options("sample", &args(&["bracket", "out.dxf", "--typo"]), NO_OPTIONS), Err("sample: unknown option --typo".into()));
    }
}
