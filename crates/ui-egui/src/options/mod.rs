//! OPTIONS: the user's preferences, in one dialog and one JSON form.
//!
//! Typed (OPTIONS, OP), chosen from Tools ▸ Options… or, on macOS, CADCraft ▸ Settings… (⌘,),
//! OPTIONS opens the Options dialog ([`dialog`]). A JSON call never opens it: `options {}` reports
//! every preference and `options {"PICKBOX": 5, "modelBackground": "#ffffff"}` changes some (all
//! or nothing; `"reset": true` restores the defaults first). Upper-case names are the engine's
//! profile variables (`cadcraft_engine::cmd::options`); camel-case names are the interface's own:
//!
//! | name | value |
//! |---|---|
//! | `theme` | `"system"`, `"light"` or `"dark"` |
//! | `animations` | `"system"`, `"on"` or `"off"`: dialog and menu fades and smoothed scrolling |
//! | `fileTabsAtTop` | drawing tabs above the ribbon (true); false restores the previous placement |
//! | `coalesceNavigation` | defer view-only tessellation until navigation settles (true); false restores immediate rebuilds |
//! | `interfaceLanguage` | `"auto"`, `"en"`, `"uk"`, `"pt-BR"`, `"de"`, `"es"`, `"cs"`, `"ru"`, `"fr"`, `"zh"`, `"it"`, `"ko"`, `"sv"`, `"ar"`, `"hu"`, `"tr"` or `"el"` |
//! | `saveFormat` | `"dxf"` or `"dwg"`: the format Save As suggests for new drawings |
//! | `saveVersion` | `"2000"` … `"2018"`: the version drawings with no file yet are saved in |
//! | `SAVETIME` | minutes between automatic saves, 0–600 (0: off) |
//! | `SAVEFILEPATH` | the folder automatic saves go to |
//! | `saveToFileMinutes` | minutes between saves of drawings straight back to their own file, 0–600 (0: off, the default; [`crate::save_to_file`]) |
//! | `timeSensitiveRightClick` | while a command runs, a quick right-click is Enter and holding the button opens the shortcut menu (default); `false`: a right-click always opens the menu |
//! | `systemCursor` | keep the system cursor visible over the drawing area |
//! | `historyLines` | command-line history lines, 0–12 |
//! | `uiScale` | interface zoom, 0.75–2.0 (`ui_scale` is accepted on input) |
//! | `modelBackground`, `paperBackground` | `"#rrggbb"`, or `null` for the default |
//! | `selectionColor` | the colour selected objects are highlighted in: `"#rrggbb"`, or `null` for the theme's |
//! | `snapMarkerSize` | object snap marker size in points, 5–31 |
//! | `interfaceScale` | the interface's size, 0.5–3 (1: the system's own) |
//! | `hardwareAcceleration` | draw the drawing area with the graphics card (true, the default); false draws it on the CPU, for drivers that draw it wrong |
//! | `plotFolder` | the folder plot and PDF save dialogs open in (`""`: the dialog's own choice) |
//!
//! SAVETIME and SAVEFILEPATH are the engine's autosave settings, kept with the autosave state
//! rather than in the profile.
//!
//! The profile variables and the interface preferences survive restarts: the host saves
//! [`CadApp::profile_json`] under [`PROFILE_KEY`] next to the interface prefs and restores it with
//! [`CadApp::load_profile`].

mod dialog;

pub use dialog::dialog;

use egui::Color32;
use serde_json::{Map, Value, json};

use crate::CadApp;
use crate::animation::AnimationPref;
use crate::theme::{self, ThemePref};

/// The host storage key for [`CadApp::profile_json`].
pub const PROFILE_KEY: &str = "cadcraft.profile";

/// The largest saved profile [`CadApp::load_profile`] reads.
const MAX_PROFILE_BYTES: usize = 64 * 1024;

/// The longest SAVEFILEPATH or plotFolder the JSON form accepts.
const MAX_PATH_CHARS: usize = 1024;

/// Object snap marker sizes the Options dialog offers, in points.
pub const SNAP_MARKER_SIZES: std::ops::RangeInclusive<f32> = 5.0..=31.0;

/// Interface scales the JSON form accepts (1: the system's own size).
pub const INTERFACE_SCALES: std::ops::RangeInclusive<f32> = 0.5..=3.0;

/// The interface's own preferences (the drafting ones are engine settings).
#[derive(Clone, Debug, PartialEq)]
pub struct UiOptions {
    /// Model-space background; `None` keeps the theme's.
    pub model_background: Option<Color32>,
    /// The sheet colour on layout tabs; `None` is white.
    pub paper_background: Option<Color32>,
    /// Object snap marker size in points.
    pub snap_marker_size: f32,
    /// The selection highlight colour; `None` keeps the theme's.
    pub selection_color: Option<Color32>,
    /// While a command runs: a quick right-click is Enter and a held one opens the shortcut menu
    /// (AutoCAD's time-sensitive right-click). Off: a right-click always opens the menu.
    pub time_sensitive_right_click: bool,
    /// The size of every menu, palette, dialog and the command line (1: the system's own).
    pub interface_scale: f32,
    /// Draw the drawing area with the graphics card when the app has one ([`CadApp::apply_renderer`]).
    pub hardware_acceleration: bool,
    /// The folder plot and PDF save dialogs open in; empty: the dialog's own choice
    /// ([`CadApp::plot_file_name`]).
    pub plot_folder: String,
}

impl Default for UiOptions {
    fn default() -> Self {
        UiOptions {
            model_background: None,
            paper_background: None,
            snap_marker_size: theme::SNAP_MARKER,
            selection_color: None,
            time_sensitive_right_click: true,
            interface_scale: 1.0,
            hardware_acceleration: true,
            plot_folder: String::new(),
        }
    }
}

impl UiOptions {
    /// What the drawing area paints with.
    pub fn canvas(&self) -> theme::Canvas {
        theme::Canvas {
            model: self.model_background,
            paper: self.paper_background,
            snap_marker: self.snap_marker_size,
            selection: self.selection_color,
        }
    }
}

/// `"#rrggbb"`.
pub fn hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

/// Parse `"#rrggbb"` (the `#` is optional).
pub fn parse_hex(s: &str) -> Option<Color32> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 || !h.is_ascii() {
        return None;
    }
    let byte = |i: usize| h.get(i..i + 2).and_then(|b| u8::from_str_radix(b, 16).ok());
    Some(Color32::from_rgb(byte(0)?, byte(2)?, byte(4)?))
}

fn color_json(c: Option<Color32>) -> Value {
    c.map_or(Value::Null, |c| json!(hex(c)))
}

/// Open the dialog for a typed or menu-invoked OPTIONS; run the JSON form for a call with
/// parameters. `None` if `id` isn't OPTIONS.
pub fn route(app: &mut CadApp, id: &str, params: &Value) -> Option<Result<Value, String>> {
    if !matches!(id, "options" | "op" | "preferences") {
        return None;
    }
    if params.is_null() {
        app.ui.dialog = Some("options".into());
        return Some(Ok(Value::Null));
    }
    Some(run_json(app, params))
}

/// The interface preferences a JSON call may set, parsed before anything changes.
#[derive(Default)]
struct UiChanges {
    view_history_limit: Option<usize>,
    file_tabs_at_top: Option<bool>,
    coalesce_navigation: Option<bool>,
    theme: Option<ThemePref>,
    animations: Option<AnimationPref>,
    language: Option<crate::i18n::Preference>,
    save_format: Option<crate::SaveFormat>,
    system_cursor: Option<bool>,
    history_lines: Option<usize>,
    ui_scale: Option<f32>,
    model_background: Option<Option<Color32>>,
    paper_background: Option<Option<Color32>>,
    selection_color: Option<Option<Color32>>,
    snap_marker_size: Option<f32>,
    save_version: Option<crate::SaveVersion>,
    savetime: Option<u32>,
    save_to_file_minutes: Option<u32>,
    savefilepath: Option<String>,
    qnew_template: Option<String>,
    time_sensitive_right_click: Option<bool>,
    interface_scale: Option<f32>,
    hardware_acceleration: Option<bool>,
    plot_folder: Option<String>,
}

fn color_param(key: &str, v: &Value) -> Result<Option<Color32>, String> {
    match v {
        Value::Null => Ok(None),
        Value::String(s) => parse_hex(s).map(Some).ok_or_else(|| crate::tf!("{key} must be \"#rrggbb\" or null", key = key)),
        _ => Err(crate::tf!("{key} must be \"#rrggbb\" or null", key = key)),
    }
}

fn parse_ui(key: &str, v: &Value, c: &mut UiChanges) -> Result<bool, String> {
    let text = || v.as_str().ok_or_else(|| format!("{key} must be text"));
    match key {
        "theme" => c.theme = Some(ThemePref::parse(text()?).ok_or("theme must be system, light or dark")?),
        "animations" => c.animations = Some(AnimationPref::parse(text()?).ok_or("animations must be system, on or off")?),
        "interfaceLanguage" => {
            c.language = Some(
                crate::i18n::Preference::parse(text()?).ok_or_else(|| format!("interfaceLanguage must be {}", crate::i18n::Preference::codes()))?,
            )
        }
        "saveFormat" => c.save_format = Some(crate::SaveFormat::parse(text()?).ok_or("saveFormat must be dxf or dwg")?),
        "systemCursor" => c.system_cursor = Some(v.as_bool().ok_or("systemCursor must be true or false")?),
        "uiScale" | "ui_scale" => {
            let scale = v.as_f64().filter(|scale| scale.is_finite() && (0.75..=2.0).contains(scale)).ok_or("uiScale must be from 0.75 to 2.0")?;
            c.ui_scale = Some(scale as f32);
        }
        "historyLines" => {
            let n = v.as_u64().filter(|n| *n <= crate::cmdline::MAX_LINES as u64).ok_or("historyLines must be a whole number from 0 to 12")?;
            c.history_lines = Some(n as usize);
        }
        "fileTabsAtTop" => c.file_tabs_at_top = Some(v.as_bool().ok_or("fileTabsAtTop must be a boolean")?),
        "viewHistoryLimit" => {
            c.view_history_limit = Some(v.as_u64().filter(|n| (1..=100).contains(n)).ok_or("viewHistoryLimit must be from 1 to 100")? as usize)
        }
        "coalesceNavigation" => c.coalesce_navigation = Some(v.as_bool().ok_or("coalesceNavigation must be a boolean")?),
        "modelBackground" => c.model_background = Some(color_param(key, v)?),
        "paperBackground" => c.paper_background = Some(color_param(key, v)?),
        "selectionColor" => c.selection_color = Some(color_param(key, v)?),
        "snapMarkerSize" => {
            let n = v.as_f64().filter(|n| SNAP_MARKER_SIZES.contains(&(*n as f32)) && n.is_finite()).ok_or("snapMarkerSize must be from 5 to 31")?;
            c.snap_marker_size = Some(n as f32);
        }
        "interfaceScale" => {
            let n = v.as_f64().filter(|n| n.is_finite() && INTERFACE_SCALES.contains(&(*n as f32))).ok_or("interfaceScale must be from 0.5 to 3")?;
            c.interface_scale = Some(n as f32);
        }
        "saveVersion" => {
            let name = v.as_str().map_or_else(|| v.to_string(), str::to_string);
            c.save_version = Some(crate::SaveVersion::parse(name.trim()).ok_or("saveVersion must be 2000, 2004, 2007, 2010, 2013 or 2018")?);
        }
        "saveToFileMinutes" => {
            let max = crate::save_to_file::MAX_MINUTES;
            let n = v
                .as_f64()
                .filter(|n| n.is_finite() && (0.0..=f64::from(max)).contains(n))
                .ok_or_else(|| crate::tf!("saveToFileMinutes must be from 0 to {max} minutes", max = max))?;
            c.save_to_file_minutes = Some(n.round() as u32);
        }
        "timeSensitiveRightClick" => c.time_sensitive_right_click = Some(v.as_bool().ok_or("timeSensitiveRightClick must be true or false")?),
        "hardwareAcceleration" => c.hardware_acceleration = Some(v.as_bool().ok_or("hardwareAcceleration must be true or false")?),
        "plotFolder" => {
            let p = v.as_str().map(str::trim).filter(|p| p.chars().count() <= MAX_PATH_CHARS && !p.chars().any(char::is_control));
            c.plot_folder = Some(p.ok_or(crate::tl!("plotFolder must be a folder path"))?.to_string());
        }
        k if k.eq_ignore_ascii_case("SAVETIME") => {
            let max = cadcraft_engine::autosave::MAX_SAVETIME;
            let n = v
                .as_f64()
                .filter(|n| n.is_finite() && (0.0..=f64::from(max)).contains(n))
                .ok_or_else(|| crate::tf!("SAVETIME must be from 0 to {max} minutes", max = max))?;
            c.savetime = Some(n.round() as u32);
        }
        k if k.eq_ignore_ascii_case("SAVEFILEPATH") => {
            let p = v.as_str().map(str::trim).filter(|p| p.chars().count() <= MAX_PATH_CHARS && !p.chars().any(char::is_control));
            c.savefilepath = Some(p.ok_or(crate::tl!("SAVEFILEPATH must be a folder path"))?.to_string());
        }
        k if k.eq_ignore_ascii_case("QNEWTEMPLATE") => {
            let p = v.as_str().map(str::trim).filter(|p| p.chars().count() <= MAX_PATH_CHARS && !p.chars().any(char::is_control));
            c.qnew_template = Some(p.ok_or(crate::tl!("QNEWTEMPLATE must be a template file path"))?.to_string());
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// The interface preferences as the JSON form reports them.
fn ui_json(app: &CadApp) -> Map<String, Value> {
    let o = &app.options;
    let mut m = Map::new();
    m.insert("theme".into(), json!(app.ui.theme.as_str()));
    m.insert("animations".into(), json!(app.ui.animations.as_str()));
    m.insert("fileTabsAtTop".into(), json!(app.ui.file_tabs_at_top));
    m.insert("coalesceNavigation".into(), json!(app.ui.coalesce_navigation));
    m.insert("viewHistoryLimit".into(), json!(app.ui.view_history_limit));
    m.insert("interfaceLanguage".into(), json!(app.ui.interface_language.code()));
    m.insert("saveFormat".into(), json!(app.ui.save_format.as_str()));
    m.insert("systemCursor".into(), json!(app.ui.system_cursor));
    m.insert("historyLines".into(), json!(app.ui.history_lines));
    m.insert("uiScale".into(), json!(app.ws.device.ui_scale));
    m.insert("modelBackground".into(), color_json(o.model_background));
    m.insert("paperBackground".into(), color_json(o.paper_background));
    m.insert("selectionColor".into(), color_json(o.selection_color));
    m.insert("snapMarkerSize".into(), json!(o.snap_marker_size));
    m.insert("interfaceScale".into(), json!(o.interface_scale));
    m.insert("saveVersion".into(), json!(app.ui.save_version));
    m.insert("SAVETIME".into(), json!(cadcraft_engine::autosave::savetime()));
    m.insert("SAVEFILEPATH".into(), json!(cadcraft_engine::autosave::savefilepath()));
    m.insert("saveToFileMinutes".into(), json!(app.ui.save_to_file_minutes));
    m.insert("QNEWTEMPLATE".into(), json!(cadcraft_engine::cmd::file::qnew_template()));
    m.insert("timeSensitiveRightClick".into(), json!(o.time_sensitive_right_click));
    m.insert("hardwareAcceleration".into(), json!(o.hardware_acceleration));
    m.insert("plotFolder".into(), json!(o.plot_folder));
    m
}

/// Every preference: the interface's and the engine's profile variables.
pub fn report(app: &CadApp) -> Value {
    let mut m = ui_json(app);
    if let Value::Object(engine) = cadcraft_engine::cmd::options::profile(&app.session) {
        m.extend(engine);
    }
    Value::Object(m)
}

/// The OPTIONS JSON form: validate everything, then change it.
fn run_json(app: &mut CadApp, params: &Value) -> Result<Value, String> {
    let Some(obj) = params.as_object() else { return Err("options: expected an object".into()) };
    let mut ui = UiChanges::default();
    let mut engine = Map::new();
    for (k, v) in obj {
        if !parse_ui(k, v, &mut ui)? {
            engine.insert(k.clone(), v.clone());
        }
    }
    let reset = engine.get("reset").and_then(Value::as_bool) == Some(true);
    // The engine checks its part (and refuses unknown names) before anything here changes.
    app.session.execute("options", &Value::Object(engine)).map_err(|e| e.to_string())?;
    if reset {
        reset_ui(app);
    }
    if let Some(scale) = ui.ui_scale.or(reset.then_some(1.0)) {
        app.run("ui.workspace.set", json!({"pointer": "/ui_scale", "value": scale}))?;
    }
    if let Some(t) = ui.theme {
        app.ui.theme = t;
    }
    if let Some(a) = ui.animations {
        app.ui.animations = a;
    }
    if let Some(on) = ui.file_tabs_at_top {
        app.ui.file_tabs_at_top = on;
    }
    if let Some(on) = ui.coalesce_navigation {
        app.ui.coalesce_navigation = on;
    }
    if let Some(n) = ui.view_history_limit {
        app.ui.view_history_limit = n;
        for doc in &mut app.session.docs {
            doc.view_history.set_limit(n);
        }
    }
    if let Some(l) = ui.language {
        app.pseudo_locale = false;
        app.ui.interface_language = l;
    }
    if let Some(f) = ui.save_format {
        app.ui.save_format = f;
    }
    if let Some(b) = ui.system_cursor {
        app.ui.system_cursor = b;
    }
    if let Some(n) = ui.history_lines {
        app.ui.history_lines = n;
    }
    if let Some(c) = ui.model_background {
        app.options.model_background = c;
    }
    if let Some(c) = ui.paper_background {
        app.options.paper_background = c;
    }
    if let Some(c) = ui.selection_color {
        app.options.selection_color = c;
    }
    if let Some(n) = ui.snap_marker_size {
        app.options.snap_marker_size = n;
    }
    if let Some(n) = ui.interface_scale {
        app.options.interface_scale = n;
    }
    if let Some(v) = ui.save_version {
        app.ui.save_version = v.year().to_string();
    }
    if let Some(m) = ui.savetime {
        cadcraft_engine::autosave::set_savetime(m);
    }
    if let Some(m) = ui.save_to_file_minutes {
        app.ui.save_to_file_minutes = m;
    }
    if let Some(p) = &ui.savefilepath {
        cadcraft_engine::autosave::set_savefilepath(p);
    }
    if let Some(p) = &ui.qnew_template {
        cadcraft_engine::cmd::file::set_qnew_template(p);
    }
    if let Some(b) = ui.time_sensitive_right_click {
        app.options.time_sensitive_right_click = b;
    }
    if let Some(b) = ui.hardware_acceleration {
        app.options.hardware_acceleration = b;
    }
    if let Some(p) = ui.plot_folder {
        app.options.plot_folder = p;
    }
    app.apply_renderer();
    Ok(report(app))
}

/// The interface preferences back to their defaults (the interface language stays).
fn reset_ui(app: &mut CadApp) {
    let d = crate::UiState::default();
    app.ui.theme = d.theme;
    app.ui.animations = d.animations;
    app.ui.file_tabs_at_top = d.file_tabs_at_top;
    app.ui.coalesce_navigation = d.coalesce_navigation;
    app.ui.view_history_limit = d.view_history_limit;
    for doc in &mut app.session.docs {
        doc.view_history.set_limit(d.view_history_limit);
    }
    app.ui.save_format = d.save_format;
    app.ui.save_version = d.save_version;
    app.ui.save_to_file_minutes = d.save_to_file_minutes;
    app.ui.system_cursor = d.system_cursor;
    app.ui.history_lines = d.history_lines;
    app.options = UiOptions::default();
}

impl CadApp {
    /// The user profile kept across restarts, as JSON for the host's storage ([`PROFILE_KEY`]):
    /// the engine's profile variables and the interface preferences the interface prefs
    /// ([`CadApp::prefs_json`]) and the desktop workspace file (panels, command line) do not
    /// already keep.
    pub fn profile_json(&self) -> String {
        json!({
            "version": 1,
            "sysvars": cadcraft_engine::cmd::options::profile(&self.session),
            "fonts": cadcraft_engine::cmd::fonts::profile(),
            "qnewTemplate": cadcraft_engine::cmd::file::qnew_template(),
            "lispApproved": cadcraft_engine::lisp::trust::approved(),
            "systemCursor": self.ui.system_cursor,
            "modelBackground": color_json(self.options.model_background),
            "paperBackground": color_json(self.options.paper_background),
            "selectionColor": color_json(self.options.selection_color),
            "snapMarkerSize": self.options.snap_marker_size,
            "timeSensitiveRightClick": self.options.time_sensitive_right_click,
            "interfaceScale": self.options.interface_scale,
            "hardwareAcceleration": self.options.hardware_acceleration,
            "plotFolder": self.options.plot_folder,
        })
        .to_string()
    }

    /// Restore a profile saved by [`Self::profile_json`]. Unknown, malformed or out-of-range
    /// entries are skipped; a profile from a newer version still restores what it can.
    pub fn load_profile(&mut self, json: &str) {
        if json.len() > MAX_PROFILE_BYTES {
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(json) else { return };
        if let Some(vars) = v.get("sysvars") {
            cadcraft_engine::cmd::options::restore(&mut self.session, vars);
        }
        if let Some(fonts) = v.get("fonts") {
            cadcraft_engine::cmd::fonts::restore(fonts);
        }
        if let Some(template) = v.get("qnewTemplate").and_then(Value::as_str).filter(|t| t.chars().count() <= MAX_PATH_CHARS) {
            cadcraft_engine::cmd::file::set_qnew_template(template);
        }
        if let Some(list) = v.get("lispApproved").and_then(Value::as_array) {
            cadcraft_engine::lisp::trust::set_approved(
                list.iter().take(cadcraft_engine::lisp::trust::MAX_APPROVED).filter_map(Value::as_str).map(str::to_string).collect(),
            );
        }
        let mut c = UiChanges::default();
        for key in [
            "systemCursor",
            "modelBackground",
            "paperBackground",
            "selectionColor",
            "snapMarkerSize",
            "timeSensitiveRightClick",
            "interfaceScale",
            "hardwareAcceleration",
            "plotFolder",
        ] {
            if let Some(value) = v.get(key) {
                let _ = parse_ui(key, value, &mut c);
            }
        }
        // CADCRAFT_SYSTEM_CURSOR=1 turns the system cursor on whatever was saved.
        if c.system_cursor == Some(true) {
            self.ui.system_cursor = true;
        }
        if let Some(bg) = c.model_background {
            self.options.model_background = bg;
        }
        if let Some(bg) = c.paper_background {
            self.options.paper_background = bg;
        }
        if let Some(sel) = c.selection_color {
            self.options.selection_color = sel;
        }
        if let Some(n) = c.snap_marker_size {
            self.options.snap_marker_size = n;
        }
        if let Some(b) = c.time_sensitive_right_click {
            self.options.time_sensitive_right_click = b;
        }
        if let Some(n) = c.interface_scale {
            self.options.interface_scale = n;
        }
        if let Some(b) = c.hardware_acceleration {
            self.options.hardware_acceleration = b;
        }
        if let Some(p) = c.plot_folder {
            self.options.plot_folder = p;
        }
        self.apply_renderer();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_colours_round_trip_and_bad_ones_are_refused() {
        let c = Color32::from_rgb(0x12, 0xab, 0xff);
        assert_eq!(parse_hex(&hex(c)), Some(c));
        assert_eq!(parse_hex("FFFFFF"), Some(Color32::WHITE));
        for bad in ["", "#fff", "#gggggg", "#12345678", "#ééé", "#1234567"] {
            assert_eq!(parse_hex(bad), None, "{bad}");
        }
    }

    fn app_with_gpu() -> CadApp {
        let mut app = CadApp::new(cadcraft_engine::Session::new(), crate::Services::default());
        app.canvas.gpu_target = Some(crate::gpu::GpuTarget { format: egui_wgpu::wgpu::TextureFormat::Bgra8Unorm, stencil: None });
        app.apply_renderer();
        app
    }

    /// UBOT CAD góp ý 09/11 #2: objects vanished after drawing while their grips showed. The canvas
    /// can be drawn on the CPU, by choice or after a GPU fault.
    #[test]
    fn hardware_acceleration_and_gpu_faults_choose_the_renderer() {
        let mut app = app_with_gpu();
        assert!(app.canvas.gpu.is_some(), "on by default");
        run_json(&mut app, &json!({ "hardwareAcceleration": false })).unwrap();
        assert!(app.canvas.gpu.is_none());
        assert_eq!(report(&app)["hardwareAcceleration"], json!(false));
        assert!(run_json(&mut app, &json!({ "hardwareAcceleration": "off" })).is_err());

        // Kept across restarts.
        let mut restarted = app_with_gpu();
        restarted.load_profile(&app.profile_json());
        assert!(restarted.canvas.gpu.is_none());

        run_json(&mut app, &json!({ "hardwareAcceleration": true })).unwrap();
        assert!(app.canvas.gpu.is_some());
        // A GPU error draws on the CPU for the rest of the session, whatever the option says.
        app.gpu_faults.error("Validation Error".into());
        app.gpu_fault_tick(&egui::Context::default());
        assert!(app.canvas.gpu.is_none());
        assert!(app.gpu_notice.as_ref().is_some_and(|n| n.cpu_fallback));
        run_json(&mut app, &json!({ "hardwareAcceleration": true })).unwrap();
        assert!(app.canvas.gpu.is_none());
        // Reset keeps it off too, and turns the option back on for the next start.
        run_json(&mut app, &json!({ "reset": true })).unwrap();
        assert!(app.options.hardware_acceleration && app.canvas.gpu.is_none());
    }

    /// UBOT CAD góp ý 09/11 #3: the folder plotted PDFs are saved in.
    #[test]
    fn the_pdf_folder_is_checked_kept_and_suggested() {
        let mut app = app_with_gpu();
        assert_eq!(app.plot_file_name("A1.pdf"), "A1.pdf", "no folder: the dialog's own choice");
        run_json(&mut app, &json!({ "plotFolder": "  D:/Ban ve/PDF " })).unwrap();
        assert_eq!(app.options.plot_folder, "D:/Ban ve/PDF");
        assert_eq!(report(&app)["plotFolder"], json!("D:/Ban ve/PDF"));
        let expected = std::path::Path::new("D:/Ban ve/PDF").join("A1.pdf").to_string_lossy().into_owned();
        assert_eq!(app.plot_file_name("A1.pdf"), expected);
        for bad in [json!(5), json!("D:/a\nb"), json!("x".repeat(MAX_PATH_CHARS + 1))] {
            assert!(run_json(&mut app, &json!({ "plotFolder": bad })).is_err(), "{bad}");
        }
        assert_eq!(app.options.plot_folder, "D:/Ban ve/PDF", "a refused value changes nothing");

        let mut restarted = app_with_gpu();
        restarted.load_profile(&app.profile_json());
        assert_eq!(restarted.options.plot_folder, "D:/Ban ve/PDF");
        run_json(&mut app, &json!({ "plotFolder": "" })).unwrap();
        assert_eq!(app.plot_file_name("A1.pdf"), "A1.pdf");
    }

    #[test]
    fn dialog_labels_have_ukrainian_translations() {
        let sources = [include_str!("dialog.rs")];
        let mut missing: Vec<String> = dialog::tabs().iter().filter(|(_, l)| crate::i18n::tr("uk", l) == *l).map(|(_, l)| l.to_string()).collect();
        for source in sources {
            for rest in source.split(concat!("crate::tl!", "(")).skip(1) {
                let Some(text) = rest.strip_prefix('"').and_then(|r| r.split('"').next()) else { continue };
                // File format names read the same in every language.
                if crate::i18n::tr("uk", text) == text && !["DXF", "DWG"].contains(&text) {
                    missing.push(text.to_string());
                }
            }
        }
        assert!(missing.is_empty(), "missing translations: {missing:?}");
    }
}
