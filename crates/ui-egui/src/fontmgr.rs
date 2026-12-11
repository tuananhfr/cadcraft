//! Tools ▸ Fonts...: the fonts the open drawing's text styles ask for, what is drawn where this
//! computer lacks one, and the font files the user adds. The table and FONTALT are the engine's
//! `fonts` command ([`cadcraft_engine::cmd::fonts`]); the added fonts live in
//! [`cadcraft_fonts::ttf`]. The host keeps both between runs: the table in the profile, the added
//! fonts through [`CadApp::take_font_changes`].

use std::collections::BTreeMap;

use cadcraft_fonts::BUILTIN_FONT;
use cadcraft_fonts::ttf::{self, FontOrigin};
use egui::RichText;
use serde_json::{Value, json};

use crate::CadApp;
use crate::theme::Tokens;

/// A change to the fonts the user added, for the host to keep between runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FontChange {
    Added { file_name: String, bytes: Vec<u8> },
    Removed { stem: String },
}

/// A picked font's name and contents, cancellation, or an error to show in Fonts.
pub type PickFontResult = Result<Option<(String, Vec<u8>)>, String>;

/// Reads a font file chosen by the user: its name and contents. Set by a host with a file picker.
pub type PickFont = Box<dyn Fn() -> PickFontResult>;
pub type PickFontFolder = Box<dyn Fn() -> Result<Vec<(String, Vec<u8>)>, String>>;

/// Admission before any selected font is read, shared by desktop and browser pickers.
#[derive(Default)]
pub struct FolderBudget {
    names: std::collections::BTreeSet<String>,
    bytes: u64,
}

impl FolderBudget {
    pub fn is_font(name: &str) -> bool {
        let key = name.to_ascii_lowercase();
        [".ttf", ".otf", ".ttc", ".otc", ".shx"].iter().any(|ext| key.ends_with(ext))
    }

    pub fn accept(&mut self, name: &str, bytes: u64) -> Result<bool, String> {
        let key = name.rsplit(['/', '\\']).next().unwrap_or(name).to_lowercase();
        if !Self::is_font(name) {
            return Ok(false);
        }
        if self.names.contains(&key) {
            return Err(format!("Duplicate font file name: {name}. Choose a folder with unique names."));
        }
        if self.names.len() >= ttf::MAX_USER_FONTS
            || bytes > ttf::MAX_USER_FONT_BYTES as u64
            || self.bytes.saturating_add(bytes) > ttf::MAX_USER_TOTAL_BYTES as u64
        {
            return Err(format!(
                "Choose a smaller font folder (at most {} files, {} MB per file and {} MB total).",
                ttf::MAX_USER_FONTS,
                ttf::MAX_USER_FONT_BYTES >> 20,
                ttf::MAX_USER_TOTAL_BYTES >> 20
            ));
        }
        self.bytes += bytes;
        self.names.insert(key);
        Ok(true)
    }
}

#[derive(Default)]
pub struct State {
    changes: Vec<FontChange>,
    /// The web host shows its own picker when this is set (see [`CadApp::take_font_pick_request`]).
    pick_wanted: bool,
    folder_wanted: bool,
    /// The desktop host's picker; `None` where the host has none.
    pub pick_file: Option<PickFont>,
    pub pick_folder: Option<PickFontFolder>,
    /// The browser can list the fonts installed on the computer (Chromium's `queryLocalFonts`);
    /// set by the web host.
    pub local_supported: bool,
    /// The user asked for the list; the host answers with [`CadApp::set_local_fonts`].
    local_wanted: bool,
    /// The installed fonts the browser listed, and the ones the user chose to add.
    local_fonts: Option<Vec<String>>,
    local_chosen: Vec<String>,
    /// What the last add or remove said.
    note: Option<String>,
    /// The folder the desktop keeps added fonts in (`<settings>/fonts`): font files copied into it
    /// are read at start-up or with Reload, as AutoCAD's Fonts folder (góp ý 16/11 mục 13).
    pub folder: Option<std::path::PathBuf>,
    /// Every folder the desktop reads fonts from, at start and when the window comes to the front.
    #[cfg(not(target_arch = "wasm32"))]
    pub folders: crate::fontfolders::FontFolders,
    /// The desktop's folder picker: a folder to read fonts from at every start.
    pub pick_search_folder: Option<Box<dyn Fn() -> Option<std::path::PathBuf>>>,
    /// The report the dialog shows, and the revision and table it was made for.
    pub(crate) report: Option<(u64, u64, usize, Value)>,
}

impl CadApp {
    /// Add a font file the user chose. Kept for the next session by the host
    /// ([`Self::take_font_changes`]).
    pub fn add_font(&mut self, file_name: &str, bytes: Vec<u8>) -> Result<ttf::UserFont, String> {
        let font = self.add_font_quietly(file_name, bytes)?;
        self.after_font_change(crate::tf!("Added font {font}", font = font.families.first().unwrap_or(&font.stem)));
        Ok(font)
    }

    /// [`Self::add_font`] without the note, for a folder that reports once for all its fonts.
    fn add_font_quietly(&mut self, file_name: &str, bytes: Vec<u8>) -> Result<ttf::UserFont, String> {
        let font = ttf::add_user_font(file_name, bytes.clone())?;
        // An SHX font under another extension is keyed (and so kept and removed) as `<stem>.shx`.
        let kept = if font.is_shx() && !ttf::key(file_name).ends_with(".shx") { font.stem.clone() } else { file_name.to_string() };
        self.fontmgr.changes.push(FontChange::Added { file_name: kept, bytes });
        Ok(font)
    }

    /// Add a font the host kept from an earlier run (nothing to keep again).
    pub fn restore_font(&mut self, file_name: &str, bytes: Vec<u8>) -> Result<(), String> {
        ttf::add_user_font(file_name, bytes).map(|_| ())
    }

    /// Remove a font the user added.
    pub fn remove_font(&mut self, stem: &str) {
        if ttf::remove_user_font(stem) {
            self.fontmgr.changes.push(FontChange::Removed { stem: stem.to_string() });
            self.after_font_change(crate::tf!("Removed font {font}", font = stem));
        }
    }

    /// The added or removed fonts the host has not kept yet.
    pub fn take_font_changes(&mut self) -> Vec<FontChange> {
        std::mem::take(&mut self.fontmgr.changes)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn retry_font_changes(&mut self, mut changes: Vec<FontChange>) {
        changes.append(&mut self.fontmgr.changes);
        self.fontmgr.changes = changes;
    }

    /// Whether the user asked to add a font file and the host has no picker of its own.
    pub fn take_font_pick_request(&mut self) -> bool {
        std::mem::take(&mut self.fontmgr.pick_wanted)
    }

    pub fn take_font_folder_request(&mut self) -> bool {
        std::mem::take(&mut self.fontmgr.folder_wanted)
    }

    fn request_font_folder(&mut self) {
        let Some(pick) = self.fontmgr.pick_folder.as_ref() else {
            self.fontmgr.folder_wanted = true;
            return;
        };
        match pick() {
            Ok(files) => {
                // One note for the folder: how many were added, and why the first that wasn't
                // (SHX bigfonts, files that are no font).
                let (mut added, mut failed, mut first_error) = (0, 0, None);
                for (name, bytes) in files {
                    match self.add_font_quietly(&name, bytes) {
                        Ok(_) => added += 1,
                        Err(error) => {
                            failed += 1;
                            first_error.get_or_insert(error);
                        }
                    }
                }
                let mut note = crate::tf!("Added {count} fonts from the folder", count = added);
                if let Some(error) = first_error {
                    note = crate::tf!("{note}; {count} could not be added ({why})", note = note, count = failed, why = error);
                }
                if added > 0 {
                    self.after_font_change(note);
                } else {
                    self.font_add_failed(note);
                }
            }
            Err(error) => self.font_add_failed(error),
        }
    }

    /// Whether the user asked to list the installed fonts (the web host asks the browser).
    pub fn take_local_fonts_request(&mut self) -> bool {
        std::mem::take(&mut self.fontmgr.local_wanted)
    }

    /// The names of the installed fonts the browser listed.
    pub fn set_local_fonts(&mut self, names: Vec<String>) {
        self.fontmgr.local_fonts = Some(names);
        self.fontmgr.note = None;
    }

    /// The installed fonts the user chose to add; the host reads each and calls [`Self::add_font`].
    pub fn take_local_font_choices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.fontmgr.local_chosen)
    }

    /// Say why a font file could not be added (the host's picker or its read failed).
    pub fn font_add_failed(&mut self, why: impl Into<String>) {
        let why = why.into();
        self.set_status(why.clone());
        self.fontmgr.note = Some(why);
    }

    fn request_font_file(&mut self) {
        let Some(pick) = self.fontmgr.pick_file.as_ref() else {
            self.fontmgr.pick_wanted = true;
            return;
        };
        match pick() {
            Ok(Some((name, bytes))) => {
                if let Err(e) = self.add_font(&name, bytes) {
                    self.font_add_failed(e);
                }
            }
            Ok(None) => {}
            Err(e) => self.font_add_failed(e),
        }
    }

    /// Read the fonts folders again: font files copied into them since they were read are added.
    #[cfg(not(target_arch = "wasm32"))]
    fn reload_font_folder(&mut self) {
        let added = self.scan_font_folders();
        self.after_font_change(crate::tf!("Fonts folder read: {count} new fonts", count = added));
    }

    #[cfg(target_arch = "wasm32")]
    fn reload_font_folder(&mut self) {}

    pub(crate) fn after_font_change(&mut self, note: String) {
        self.set_status(note.clone());
        self.fontmgr.note = Some(note);
        self.fontmgr.report = None;
        self.session.touch();
    }

    /// After a drawing opens: say which of its fonts this computer lacks and what each is drawn
    /// with (the command line and the status bar), so a user knows why text looks different and
    /// where to change it, then the symbols no font here can draw (V21-106).
    pub fn notify_missing_fonts(&mut self) {
        let report = cadcraft_engine::cmd::fonts::report(&self.session);
        let used_missing: Vec<&Value> =
            report["styles"].as_array().into_iter().flatten().filter(|s| s["used"] == true && s["state"] == "missing").collect();
        let missing: Vec<(&str, &str)> = used_missing
            .iter()
            .filter(|s| s["mapped"] != true)
            .filter_map(|s| Some((s["font"].as_str()?, s["with"].as_str().unwrap_or(cadcraft_fonts::BUILTIN_FONT))))
            .collect();
        let mut lost: Vec<&str> = Vec::new();
        for c in used_missing.iter().flat_map(|s| s["lost"].as_array().into_iter().flatten()).filter_map(Value::as_str) {
            if !lost.contains(&c) && lost.len() < 16 {
                lost.push(c);
            }
        }
        // Complex linetypes draw their shapes from SHX shape files the user adds like a font.
        let shapes: Vec<&str> = report["missingShapeFiles"].as_array().into_iter().flatten().filter_map(|f| f.as_str()).collect();
        if !shapes.is_empty() {
            let text = crate::tf!(
                "Linetype shape files missing: {files}. Add them with Tools > Fonts... > Add font file to draw the linetypes' symbols.",
                files = shapes.join(", ")
            );
            self.session.echo(text.clone());
            self.set_status(text);
        }
        self.notify_fonts_drawn_instead(&missing);
        if !lost.is_empty() {
            let text = crate::tf!(
                "No font here draws these characters: {chars}. Add a font that has them with Tools > Fonts... > Add font file.",
                chars = lost.join(" ")
            );
            self.session.echo(text.clone());
            self.set_status(text);
        }
    }

    /// The missing fonts, each with the font drawn instead (`vhtime.shx → CADCraft Stroke`).
    fn notify_fonts_drawn_instead(&mut self, missing: &[(&str, &str)]) {
        if missing.is_empty() {
            return;
        }
        let mut names: Vec<String> = Vec::new();
        let mut seen: Vec<&str> = Vec::new();
        for (font, with) in missing {
            if !seen.iter().any(|n| n.eq_ignore_ascii_case(font)) {
                seen.push(font);
                names.push(format!("{font} → {with}"));
            }
        }
        let shown = names.iter().take(4).cloned().collect::<Vec<_>>().join(", ");
        let more = if names.len() > 4 { crate::tf!(" and {n} more", n = names.len() - 4) } else { String::new() };
        let text = if names.len() == 1 {
            crate::tf!(
                "{n} font missing: {shown}{more}. Tools > Fonts... lets you choose what to draw instead.",
                n = names.len(),
                shown = shown,
                more = more
            )
        } else {
            crate::tf!(
                "{n} fonts missing: {shown}{more}. Tools > Fonts... lets you choose what to draw instead.",
                n = names.len(),
                shown = shown,
                more = more
            )
        };
        self.session.echo(text.clone());
        self.set_status(text);
    }
}

/// FONTS typed or chosen from the menu opens the dialog; with parameters it is the engine command.
pub fn route(app: &mut CadApp, id: &str, params: &Value) -> Option<Result<Value, String>> {
    if !params.is_null() || cadcraft_engine::cmd::resolve_alias(id) != "fonts" {
        return None;
    }
    app.ui.dialog = Some("fonts".into());
    Some(Ok(Value::Null))
}

/// One font a drawing asks for, with the styles that use it.
struct Row {
    font: String,
    styles: Vec<String>,
    used: bool,
    state: String,
    with: Option<String>,
    mapped: bool,
    legacy: Option<String>,
    object_ids: Vec<String>,
}

fn rows(report: &Value) -> Vec<Row> {
    let mut by_font: BTreeMap<String, Row> = BTreeMap::new();
    for s in report["styles"].as_array().into_iter().flatten() {
        let font = s["font"].as_str().unwrap_or_default().to_string();
        let row = by_font.entry(font.to_ascii_lowercase()).or_insert_with(|| Row {
            font: font.clone(),
            styles: Vec::new(),
            used: false,
            state: s["state"].as_str().unwrap_or("stroke").to_string(),
            with: s["with"].as_str().map(str::to_string),
            mapped: s["mapped"] == true,
            legacy: s["legacy"].as_str().map(str::to_string),
            object_ids: Vec::new(),
        });
        row.styles.push(s["style"].as_str().unwrap_or_default().to_string());
        row.object_ids.extend(s["objectIds"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)));
        row.used |= s["used"] == true;
    }
    let mut rows: Vec<Row> = by_font.into_values().collect();
    // What needs a decision first: missing fonts in use, then the rest in use, then unused styles.
    rows.sort_by_key(|r| (!r.used, r.state != "missing"));
    rows
}

/// What a click in the dialog asks for.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
enum Act {
    Map(String, String),
    Alt(String),
    Add,
    AddFolder,
    Remove(String),
    ListLocal,
    AddLocal(String),
    ReloadFolder,
    /// Show this folder in the file manager.
    Show(std::path::PathBuf),
    /// Read this folder at every start (AutoCAD's Fonts folder).
    Search(std::path::PathBuf),
    /// Stop reading this folder at start.
    Unsearch(std::path::PathBuf),
}

pub fn report(app: &mut CadApp) -> Value {
    let uid = app.session.state().map_or(0, |st| st.uid);
    let revision = app.session.state().map_or(0, |st| st.revision);
    let table = cadcraft_fonts::font_map().len();
    let stale = !matches!(&app.fontmgr.report, Some((u, r, t, _)) if *u == uid && *r == revision && *t == table);
    if stale {
        app.fontmgr.report = Some((uid, revision, table, cadcraft_engine::cmd::fonts::report(&app.session)));
    }
    app.fontmgr.report.as_ref().map(|r| r.3.clone()).unwrap_or(Value::Null)
}

pub fn dialog(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) {
    // Never taller than the window: with hundreds of added fonts the list scrolls inside, and the
    // title bar (and its close button) stays on screen (góp ý 16/11 mục 13).
    let screen = ctx.content_rect();
    let max_h = (screen.height() - 48.0).max(240.0);
    egui::Window::new(crate::tl!("Fonts"))
        .id(egui::Id::new("cc_fonts"))
        .open(open)
        .collapsible(false)
        .resizable(true)
        .default_width(680.0)
        .default_height(max_h.min(620.0))
        .max_height(max_h)
        .constrain_to(screen)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(screen.center())
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().id_salt("fonts-body").auto_shrink([false, false]).show(ui, |ui| body(ui, app));
        });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        *open = false;
    }
}

pub fn body(ui: &mut egui::Ui, app: &mut CadApp) {
    let report = report(app);
    let rows = rows(&report);
    let alt = report["alt"].as_str().unwrap_or_default().to_string();
    let added = ttf::user_fonts();
    let t = Tokens::get();
    let mut act = None;
    let note = app.fontmgr.note.clone();
    let local_supported = app.fontmgr.local_supported;
    let local = app.fontmgr.local_fonts.clone();
    let can_pick = app.fontmgr.pick_file.is_some() || cfg!(target_arch = "wasm32");
    ui.label(RichText::new(crate::tl!("Fonts stay on this computer. They are not uploaded and never change the drawing.")).color(t.text_dim));
    ui.add_space(6.0);
    ui.heading(crate::tl!("In this drawing"));
    if rows.is_empty() {
        ui.label(RichText::new(crate::tl!("No drawing is open.")).color(t.text_dim));
    } else {
        egui::ScrollArea::vertical().max_height(260.0).auto_shrink([false, true]).id_salt("fonts-rows").show(ui, |ui| {
            egui::Grid::new("fonts-grid").num_columns(4).striped(true).spacing([12.0, 6.0]).show(ui, |ui| {
                for h in [crate::tl!("Font"), crate::tl!("Used by"), crate::tl!("Status"), crate::tl!("Draw with")] {
                    ui.label(RichText::new(h).color(t.text_dim));
                }
                ui.end_row();
                for r in &rows {
                    font_row(ui, r, &mut act);
                }
            });
        });
    }
    ui.add_space(8.0);
    ui.heading(crate::tl!("Any other missing font"));
    ui.horizontal(|ui| {
        ui.label(crate::tl!("Draw with"));
        let shown = if alt.is_empty() { crate::tl!("Built-in stroke font").to_string() } else { alt.clone() };
        egui::ComboBox::from_id_salt("fonts-alt").selected_text(shown).width(260.0).show_ui(ui, |ui| {
            if ui.selectable_label(alt.is_empty(), crate::tl!("Built-in stroke font")).clicked() {
                act = Some(Act::Alt(String::new()));
            }
            choices(ui, |ui, label, name| {
                if ui.selectable_label(alt.eq_ignore_ascii_case(name), label).clicked() {
                    act = Some(Act::Alt(name.to_string()));
                }
            });
        });
    });
    ui.add_space(8.0);
    ui.heading(crate::tf!("Fonts you added ({count})", count = added.len()));
    // Installed once for every drawing: the folders read at every start, to copy more font files
    // into (góp ý 16/11 mục 13).
    folders_section(ui, app, &mut act);
    if added.is_empty() {
        ui.label(RichText::new(crate::tl!("None yet. Add the font files a drawing needs (.ttf, .otf, .ttc, .shx).")).color(t.text_dim));
    } else {
        added_list(ui, &added, &mut act);
    }
    if let Some(list) = &local {
        ui.add_space(4.0);
        ui.label(RichText::new(crate::tl!("Fonts installed on this computer (click to add)")).color(t.text_dim));
        local_list(ui, list, &mut act);
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.add_enabled(can_pick, egui::Button::new(crate::tl!("Add font file..."))).clicked() {
            act = Some(Act::Add);
        }
        if local_supported && ui.button(crate::tl!("Add installed font...")).clicked() {
            act = Some(Act::ListLocal);
        }
        // The desktop reads a chosen folder at every start; the web copies its fonts.
        if (app.fontmgr.pick_search_folder.is_some() || app.fontmgr.pick_folder.is_some() || cfg!(target_arch = "wasm32"))
            && ui
                .button(crate::tl!("Add font folder..."))
                .on_hover_text(if app.fontmgr.pick_search_folder.is_some() {
                    crate::tl!("Read the fonts of a folder at every start, for every drawing")
                } else {
                    crate::tl!("Add the fonts of a folder")
                })
                .clicked()
        {
            act = Some(Act::AddFolder);
        }
        if let Some(n) = &note {
            ui.label(RichText::new(n).color(t.text_dim));
        }
    });

    match act {
        Some(Act::Map(font, to)) => apply(app, json!({ "map": { font: to } })),
        Some(Act::Alt(name)) => apply(app, json!({ "alt": name })),
        Some(Act::Add) => app.request_font_file(),
        Some(Act::AddFolder) => {
            let picked = app.fontmgr.pick_search_folder.as_ref().map(|pick| pick());
            match picked {
                #[cfg(not(target_arch = "wasm32"))]
                Some(Some(dir)) => app.add_font_search_folder(dir),
                Some(_) => {}
                None => app.request_font_folder(),
            }
        }
        Some(Act::Show(dir)) => {
            if let Err(e) = crate::folder::open(&dir) {
                app.font_add_failed(e);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        Some(Act::Search(dir)) => app.add_font_search_folder(dir),
        #[cfg(not(target_arch = "wasm32"))]
        Some(Act::Unsearch(dir)) => app.remove_font_search_folder(&dir),
        #[cfg(target_arch = "wasm32")]
        Some(Act::Search(_) | Act::Unsearch(_)) => {}
        Some(Act::Remove(stem)) => app.remove_font(&stem),
        Some(Act::ListLocal) => app.fontmgr.local_wanted = true,
        Some(Act::AddLocal(name)) => app.fontmgr.local_chosen.push(name),
        Some(Act::ReloadFolder) => app.reload_font_folder(),
        None => {}
    }
}

/// The folders fonts are read from at every start: open one to copy font files into, add or drop a
/// folder, and AutoCAD's Fonts folders offered with one click.
#[cfg(not(target_arch = "wasm32"))]
fn folders_section(ui: &mut egui::Ui, app: &CadApp, act: &mut Option<Act>) {
    let t = Tokens::get();
    let f = &app.fontmgr.folders;
    let mut rows: Vec<(std::path::PathBuf, bool)> = Vec::new();
    for d in f.program.iter().chain(f.settings.iter()) {
        rows.push((d.clone(), false));
    }
    for d in &f.extra {
        rows.push((d.clone(), true));
    }
    if rows.is_empty() {
        return;
    }
    ui.label(
        RichText::new(crate::tl!("Font folders (read at every start; files copied into them are read when UbotCAD comes back to the front):"))
            .color(t.text_dim),
    );
    for (dir, removable) in rows {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(dir.display().to_string()).color(t.text_dim));
            if ui.small_button(crate::tl!("Open folder")).on_hover_text(crate::tl!("Copy .ttf, .otf, .ttc or .shx files here")).clicked() {
                *act = Some(Act::Show(dir.clone()));
            }
            if removable && ui.small_button(crate::tl!("Stop reading")).clicked() {
                *act = Some(Act::Unsearch(dir.clone()));
            }
        });
    }
    ui.horizontal_wrapped(|ui| {
        for dir in f.autocad.iter().filter(|d| !f.contains(d)).take(4).cloned() {
            let label = crate::tf!("Use the fonts of {path}", path = dir.display().to_string());
            if ui.button(label).on_hover_text(crate::tl!("Read this folder at every start, for every drawing")).clicked() {
                *act = Some(Act::Search(dir));
            }
        }
        if ui.button(crate::tl!("Reload")).on_hover_text(crate::tl!("Read the folders again after copying files into them")).clicked() {
            *act = Some(Act::ReloadFolder);
        }
    });
}

#[cfg(target_arch = "wasm32")]
fn folders_section(_ui: &mut egui::Ui, _app: &CadApp, _act: &mut Option<Act>) {}

fn apply(app: &mut CadApp, params: Value) {
    if let Err(e) = app.run("fonts", params) {
        app.set_status(e);
    }
    app.fontmgr.report = None;
}

fn font_row(ui: &mut egui::Ui, r: &Row, act: &mut Option<Act>) {
    let t = Tokens::get();
    let dim = |text: String| if r.used { RichText::new(text) } else { RichText::new(text).color(t.text_dim) };
    let name = if r.font.is_empty() { BUILTIN_FONT } else { r.font.as_str() };
    ui.label(dim(name.to_string()));
    let styles = r.styles.join(", ");
    // A long list would widen the dialog past the screen: the first few, all of them on hover.
    let short = short_list(&r.styles);
    let shown = if r.used { short } else { crate::tf!("{styles} (unused)", styles = short) };
    let details =
        if r.object_ids.is_empty() { styles } else { crate::tf!("{styles}; object IDs: {ids}", styles = styles, ids = r.object_ids.join(", ")) };
    ui.label(dim(shown)).on_hover_text(details);
    let (text, color) = match r.state.as_str() {
        "found" => (crate::tl!("Found"), t.text),
        "stroke" => (crate::tl!("Stroke font"), t.text),
        _ => (crate::tl!("Missing"), t.warn),
    };
    let status = ui.label(RichText::new(text).color(color));
    if let Some(l) = &r.legacy {
        status.on_hover_text(crate::tf!("Text typed for this {font} font is shown as Unicode.", font = l));
    }
    if r.state == "found" {
        ui.label("");
    } else {
        let shown = match (&r.with, r.mapped) {
            (Some(w), _) => w.clone(),
            (None, true) => crate::tl!("Built-in stroke font").to_string(),
            (None, false) => crate::tl!("Default").to_string(),
        };
        egui::ComboBox::from_id_salt(("fonts-with", &r.font)).selected_text(shown).width(220.0).show_ui(ui, |ui| {
            if ui.selectable_label(!r.mapped, crate::tl!("Default")).clicked() {
                *act = Some(Act::Map(r.font.clone(), String::new()));
            }
            if ui.selectable_label(r.mapped && r.with.is_none(), crate::tl!("Built-in stroke font")).clicked() {
                *act = Some(Act::Map(r.font.clone(), BUILTIN_FONT.to_string()));
            }
            choices(ui, |ui, label, name| {
                if ui.selectable_label(r.mapped && r.with.as_deref() == Some(name), label).clicked() {
                    *act = Some(Act::Map(r.font.clone(), name.to_string()));
                }
            });
        });
    }
    ui.end_row();
}

/// Most style names the Used by column shows before "+N".
const USED_BY_SHOWN: usize = 3;

/// `names` as the Used by column shows them: the first [`USED_BY_SHOWN`], then how many more.
fn short_list(names: &[String]) -> String {
    let mut out = names.iter().take(USED_BY_SHOWN).map(String::as_str).collect::<Vec<_>>().join(", ");
    let more = names.len().saturating_sub(USED_BY_SHOWN);
    if more > 0 {
        out.push_str(&format!(" +{more}"));
    }
    out
}

/// The fonts the user added, as a table that scrolls and is narrowed by what the user types
/// (the name, family or file).
fn added_list(ui: &mut egui::Ui, added: &[ttf::UserFont], act: &mut Option<Act>) {
    let t = Tokens::get();
    let id = ui.id().with("fonts-added-filter");
    let mut filter = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
    ui.add(egui::TextEdit::singleline(&mut filter).hint_text(crate::tl!("Find a font")).desired_width(260.0));
    let needle = filter.trim().to_lowercase();
    ui.data_mut(|d| d.insert_temp(id, filter));
    let shown: Vec<&ttf::UserFont> = added
        .iter()
        .filter(|f| needle.is_empty() || f.stem.to_lowercase().contains(&needle) || f.families.iter().any(|n| n.to_lowercase().contains(&needle)))
        .collect();
    egui::ScrollArea::vertical().max_height(240.0).auto_shrink([false, true]).id_salt("fonts-added").show(ui, |ui| {
        egui::Grid::new("fonts-added-grid").num_columns(4).striped(true).spacing([12.0, 4.0]).show(ui, |ui| {
            for h in [crate::tl!("Font"), crate::tl!("File"), crate::tl!("Size"), ""] {
                ui.label(RichText::new(h).color(t.text_dim));
            }
            ui.end_row();
            for f in shown {
                ui.label(f.families.first().unwrap_or(&f.stem));
                ui.label(RichText::new(&f.stem).color(t.text_dim));
                ui.label(RichText::new(crate::tf!("{size} KB", size = f.bytes.div_ceil(1024))).color(t.text_dim));
                if ui.small_button(crate::tl!("Remove")).clicked() {
                    *act = Some(Act::Remove(f.stem.clone()));
                }
                ui.end_row();
            }
        });
    });
}

/// The installed fonts the browser listed, narrowed by what the user types; a click adds one.
fn local_list(ui: &mut egui::Ui, list: &[String], act: &mut Option<Act>) {
    let id = ui.id().with("fonts-local-filter");
    let mut filter = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
    ui.add(egui::TextEdit::singleline(&mut filter).hint_text(crate::tl!("Filter")).desired_width(f32::INFINITY));
    let needle = filter.trim().to_lowercase();
    ui.data_mut(|d| d.insert_temp(id, filter));
    egui::ScrollArea::vertical().max_height(160.0).id_salt("fonts-local").show(ui, |ui| {
        for name in list.iter().filter(|n| needle.is_empty() || n.to_lowercase().contains(&needle)) {
            if ui.selectable_label(false, name).clicked() {
                *act = Some(Act::AddLocal(name.clone()));
            }
        }
    });
}

/// The fonts to pick from, those added first, narrowed by what the user types. `item` gets the
/// label to show and the name to store (the name finds the font again).
fn choices(ui: &mut egui::Ui, mut item: impl FnMut(&mut egui::Ui, &str, &str)) {
    let id = ui.id().with("fonts-filter");
    let mut filter = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
    ui.add(egui::TextEdit::singleline(&mut filter).hint_text(crate::tl!("Filter")).desired_width(f32::INFINITY));
    let needle = filter.trim().to_lowercase();
    ui.data_mut(|d| d.insert_temp(id, filter));
    egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
        for c in ttf::font_choices() {
            if needle.is_empty() || c.name.to_lowercase().contains(&needle) {
                let label = if c.origin == FontOrigin::Added { crate::tf!("{font} (added)", font = c.name) } else { c.name.clone() };
                item(ui, &label, &c.name);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_used_by_list_is_cut_to_three_names() {
        let names: Vec<String> = ["VTK_Arial", "KCS_SMTEXT", "0.KC_ARIAL", "Arial", "ARIAL2"].map(String::from).to_vec();
        assert_eq!(short_list(&names), "VTK_Arial, KCS_SMTEXT, 0.KC_ARIAL +2");
        assert_eq!(short_list(&names[..2]), "VTK_Arial, KCS_SMTEXT");
        assert_eq!(short_list(&[]), "");
    }

    #[test]
    fn desktop_font_read_failure_is_reported_without_registering_a_font() {
        let mut app = CadApp::new(cadcraft_engine::Session::new(), crate::Services::default());
        app.fontmgr.pick_file = Some(Box::new(|| Err("hostile.shx is larger than 48 MB".into())));
        app.request_font_file();
        assert_eq!(app.fontmgr.note.as_deref(), Some("hostile.shx is larger than 48 MB"));
        assert_eq!(app.status.as_ref().map(|status| status.0.as_str()), Some("hostile.shx is larger than 48 MB"));
        assert!(app.take_font_changes().is_empty());
        assert!(!ttf::user_fonts().iter().any(|font| font.stem == "hostile.shx"));

        app.fontmgr.pick_file = Some(Box::new(|| Ok(None)));
        app.request_font_file();
        assert!(app.take_font_changes().is_empty());
    }

    #[test]
    fn fonts_are_grouped_with_missing_ones_in_use_first() {
        let report = json!({"styles": [
            {"style": "A", "font": "arial.ttf", "used": true, "state": "found"},
            {"style": "B", "font": "ROMANS.SHX", "used": false, "state": "stroke"},
            {"style": "C", "font": "vn.ttf", "used": true, "state": "missing", "legacy": "TCVN3"},
            {"style": "D", "font": "Arial.ttf", "used": true, "state": "found"},
        ]});
        let r = rows(&report);
        assert_eq!(r.iter().map(|r| r.font.as_str()).collect::<Vec<_>>(), ["vn.ttf", "arial.ttf", "ROMANS.SHX"]);
        assert_eq!(r[1].styles, ["A", "D"]);
        assert_eq!(r[0].legacy.as_deref(), Some("TCVN3"));
    }
}
