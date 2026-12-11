//! The Load/Unload Applications dialog: APPLOAD typed alone, from the Tools menu or from the LISP
//! panel. Browse… opens the host's file picker for an AutoLISP file instead of asking for a typed
//! path; the dialog also lists the files loaded in this session and, on the desktop, the files
//! loaded before (History), each loadable again with one click. `appload path` typed with its
//! path, scripts and JSON calls keep the command-line and JSON forms.
//!
//! The Startup Suite: files ticked "At startup" load each time the app starts. On the desktop
//! they are paths ([`crate::UiState::lisp_startup`]); in the browser, where a file has no path,
//! the host keeps a library instead ([`LispLibrary`]): the files loaded before (linked to the file
//! where the browser allows it, else a copy saved at that time), a LISP folder chosen once, and the
//! Startup Suite, which the browser may make wait until the user allows reading the files again.

use egui::{RichText, vec2};

use crate::CadApp;
use crate::theme::Tokens;

pub const DIALOG: &str = "appload";

/// Most files the History keeps.
pub const RECENT_LISP: usize = 20;

/// One file in the browser's library.
#[derive(Clone, Debug, PartialEq)]
pub struct LibraryFile {
    pub name: String,
    /// Loaded each time the app starts.
    pub startup: bool,
    /// `Some(ms)`: the browser keeps a copy of the file as it was then (it cannot link to the
    /// file itself: Firefox, Safari); `None`: linked to the file, read afresh when loaded.
    pub copy_saved_at: Option<f64>,
}

/// The browser's APPLOAD library (History, LISP folder, Startup Suite), kept by the host. Files it
/// loads arrive as any opened LISP file does (`open_bytes`); refusals are reported the same way.
pub trait LispLibrary {
    /// History, newest first.
    fn files(&self) -> Vec<LibraryFile>;
    /// Load a History file again (the browser may ask to allow reading it).
    fn load(&self, name: &str);
    fn forget(&self, name: &str);
    fn set_startup(&self, name: &str, on: bool);
    /// Whether the browser can keep a folder (Chrome, Edge).
    fn folders_supported(&self) -> bool;
    /// The chosen LISP folder: its name and its .lsp and .dcl files. `None`: none chosen yet.
    fn folder(&self) -> Option<(String, Vec<String>)>;
    /// Choose the LISP folder (once; it is remembered).
    fn choose_folder(&self);
    /// Load `name` from the LISP folder.
    fn load_from_folder(&self, name: &str);
    /// Startup Suite files the browser has not allowed reading yet this session.
    fn waiting(&self) -> Vec<String>;
    /// Ask the browser to allow reading the waiting files, and load them.
    fn allow_waiting(&self);
}

/// The first frame: load the Startup Suite (desktop paths; the browser's library loads its own).
pub fn startup_tick(app: &mut CadApp) {
    next_review(app);
    if app.startup_suite_ran {
        return;
    }
    app.startup_suite_ran = true;
    for path in app.ui.lisp_startup.clone() {
        load(app, &path);
    }
}

/// Most LISP files that wait for the review question at one time.
pub const MAX_QUEUED_REVIEWS: usize = 64;

/// The next file waiting for review, once no question or command is open.
fn next_review(app: &mut CadApp) {
    if app.session.lisp_review_pending() || app.session.running.is_some() {
        return;
    }
    if let Some((name, text)) = app.lisp_reviews.pop_front() {
        app.load_lisp(&name, &text);
    }
}

/// How an unreviewed LISP file was answered in [`review_prompt`]: the APPLOADTRUST keywords.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewAnswer {
    /// Load this time; ask again next time ("Yes").
    Once,
    /// Load, and trust these exact contents from now on ("Always").
    Always,
    /// Don't load ("No").
    No,
}

impl ReviewAnswer {
    pub fn keyword(self) -> &'static str {
        match self {
            ReviewAnswer::Once => "Yes",
            ReviewAnswer::Always => "Always",
            ReviewAnswer::No => "No",
        }
    }
}

/// Answer the open review question as the user (the dialog's buttons, the same keywords the
/// command line takes).
pub fn answer_review(app: &mut CadApp, answer: ReviewAnswer) {
    if app.session.lisp_review_pending() {
        let _ = app.cmdline(answer.keyword());
    }
}

/// The file name and short hash an open review question is about.
pub fn review_subject(app: &CadApp) -> Option<(String, String)> {
    if !app.session.lisp_review_pending() {
        return None;
    }
    let prompt = app.session.current_prompt()?;
    let arg = |key: &str| {
        prompt.template.as_ref().and_then(|t| t.args.iter().find(|(k, _)| *k == key)).and_then(|(_, a)| match a {
            cadcraft_engine::prompt::PromptArg::Text(text) => Some(text.clone()),
            cadcraft_engine::prompt::PromptArg::Key(_) => None,
        })
    };
    Some((arg("name").unwrap_or_default(), arg("sha").unwrap_or_default()))
}

/// The review question for an unreviewed LISP file as a dialog in the middle of the window, as
/// AutoCAD asks about an unsigned file. Before, the question was only a line at the command line
/// while the APPLOAD dialog stayed open and kept the keyboard, so engineers missed it, pressed
/// Enter (the default, No) and their routine "did not load" (Master V3, APPLOAD, V3-FI-09). The
/// command line still takes Y/N/A typed, and Esc does not load.
pub fn review_prompt(app: &mut CadApp, ctx: &egui::Context) {
    let Some((path, sha)) = review_subject(app) else { return };
    let file = std::path::Path::new(&path).file_name().and_then(|f| f.to_str()).unwrap_or(&path).to_string();
    let waiting = app.lisp_reviews.len();
    // The file and the first digits of its hash: data, not interface text.
    let detail = [path.as_str(), "sha256", sha.as_str()].join(" ");
    let t = Tokens::get();
    let mut answer = None;
    egui::Modal::new(egui::Id::new("cc_lisp_review")).show(ctx, |ui| {
        ui.set_width(440.0);
        ui.label(RichText::new(crate::tl!("Load an unreviewed LISP file?")).strong());
        ui.add_space(4.0);
        ui.label(crate::tf!("{name} has not been loaded in UbotCAD before, or it has changed since.", name = file));
        ui.label(
            RichText::new(crate::tl!(
                "A LISP routine can change your drawings and the files on this computer. Load it only if it comes from someone you trust."
            ))
            .color(t.text_dim),
        );
        ui.add_space(2.0);
        ui.label(RichText::new(&detail).small().color(t.text_dim)).on_hover_text(path.clone());
        if waiting > 0 {
            ui.label(RichText::new(crate::tf!("{count} more files are waiting.", count = waiting)).small().color(t.text_dim));
        }
        ui.add_space(10.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let size = vec2(96.0, 24.0);
            if ui.add(egui::Button::new(crate::tl!("Do Not Load")).min_size(size)).clicked() {
                answer = Some(ReviewAnswer::No);
            }
            if ui
                .add(egui::Button::new(crate::tl!("Always Load")).min_size(size))
                .on_hover_text(crate::tl!("Trust this file as it is now: it loads without asking until its contents change."))
                .clicked()
            {
                answer = Some(ReviewAnswer::Always);
            }
            let once = ui.add(egui::Button::new(RichText::new(crate::tl!("Load Once")).color(t.text)).fill(t.accent).min_size(size));
            if once.clicked() {
                answer = Some(ReviewAnswer::Once);
            }
        });
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            answer = Some(ReviewAnswer::No);
        }
    });
    if let Some(a) = answer {
        answer_review(app, a);
        ctx.request_repaint();
    }
}

pub fn open(app: &mut CadApp) {
    app.ui.dialog = Some(DIALOG.into());
}

/// Ask the host for an AutoLISP file and load it. Returns whether the picker was shown: `false`
/// when the host has none (the dialog's path field is the way then). On the web the picker
/// returns nothing and the file arrives through the host (`open_bytes`).
pub fn browse(app: &mut CadApp) -> bool {
    if app.services.pick_open_kind.is_none() && app.services.pick_open.is_none() {
        return false;
    }
    if let Some(path) = app.services.open_file(&crate::LISP_FILE) {
        load(app, &path);
    }
    true
}

/// NETLOAD typed alone or from the Tools menu: the host's picker for a .NET assembly, as AutoCAD's
/// "Choose .NET Assembly". Returns whether the picker was shown: `false` when the host has none
/// (NETLOAD then asks for the file name at the command line).
pub fn browse_netload(app: &mut CadApp) -> bool {
    if app.services.pick_open_kind.is_none() && app.services.pick_open.is_none() {
        return false;
    }
    if let Some(path) = app.services.open_file(&crate::NET_ASSEMBLY_FILE) {
        netload(app, &path);
    }
    true
}

/// Load a .NET assembly with NETLOAD: one of the LPC apps built in, or a clear refusal.
pub fn netload(app: &mut CadApp, path: &str) {
    match app.session.execute("netload", &serde_json::json!({ "path": path })) {
        Ok(r) => cadcraft_engine::cmd::netlpc::report(&mut app.session, &r),
        Err(e) => app.open_failed(e.to_string()),
    }
}

/// Load the file at `path` as APPLOAD does (the review prompt for unreviewed source).
fn load(app: &mut CadApp, path: &str) {
    let ext = std::path::Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    if crate::is_lisp_file(path) || crate::is_dcl_file(path) {
        app.open_path(path);
    } else if ext == "dvb" {
        app.open_failed(crate::tf!(
            "APPLOAD: {name} is a VBA project, which UbotCAD does not run. The LPC macros TUB and TKTHEP are built in: load TUB.lsp or TKTHEP.lsp, or use VBARUN",
            name = path
        ));
    } else if ext == "dll" {
        netload(app, path);
    } else if crate::cui::is_cui_file(path) {
        // A menu (.cuix/.cui) chosen here loads as CUILOAD loads it.
        crate::cui::load_path(app, path);
    } else if matches!(ext.as_str(), "arx" | "crx" | "dbx") {
        app.open_failed(crate::tf!("APPLOAD: {name} is an AutoCAD plug-in (ObjectARX or .NET), which UbotCAD cannot run", name = path));
    } else {
        app.open_failed(crate::tf!("APPLOAD: {name} is not an AutoLISP (.lsp) file", name = path));
    }
}

#[derive(Clone, Default)]
struct State {
    path: String,
}

pub fn dialog(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) {
    let t = Tokens::get();
    let id = egui::Id::new("cadcraft-appload-state");
    let mut state = ctx.data_mut(|d| d.get_temp::<State>(id)).unwrap_or_default();
    let files = cadcraft_engine::lisp::loaded_files(&app.session);
    let recent = app.ui.recent_lisp.clone();
    let has_picker = app.services.pick_open_kind.is_some() || app.services.pick_open.is_some();
    // What was clicked: a file to load, a History entry to forget, Browse.
    let mut load_path: Option<String> = None;
    let mut forget: Option<String> = None;
    let mut startup: Option<(String, bool)> = None;
    let library = app.services.lisp_library.clone();
    let mut pick = false;
    let mut close = false;
    egui::Window::new(crate::tl!("Load/Unload Applications"))
        .id(egui::Id::new("Load/Unload Applications"))
        .open(open)
        .collapsible(false)
        .resizable(true)
        .default_size(vec2(520.0, 380.0))
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .show(ctx, |ui| {
            ui.label(crate::tl!("Load an AutoLISP (.lsp) file into the current drawing."));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if has_picker
                    && ui
                        .add(egui::Button::new(RichText::new(crate::tl!("Browse...")).strong()).min_size(vec2(110.0, 26.0)))
                        .on_hover_text(crate::tl!("Choose a .lsp file to load"))
                        .clicked()
                {
                    pick = true;
                }
                // A path typed or pasted: where files have paths (not in the browser).
                if cfg!(not(target_arch = "wasm32")) {
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut state.path)
                            .hint_text(crate::tl!("File path"))
                            .desired_width((ui.available_width() - 70.0).max(80.0)),
                    );
                    let typed = state.path.trim().trim_matches('"').to_string();
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (ui.add_enabled(!typed.is_empty(), egui::Button::new(crate::tl!("Load"))).clicked() || enter) && !typed.is_empty() {
                        load_path = Some(typed);
                    }
                }
            });
            ui.separator();
            ui.strong(crate::tl!("Loaded applications"));
            egui::ScrollArea::vertical().id_salt("appload-loaded").max_height(120.0).auto_shrink([false, true]).show(ui, |ui| {
                if files.is_empty() {
                    ui.label(RichText::new(crate::tl!("No applications loaded in this session")).color(t.text_dim));
                }
                for name in &files {
                    ui.horizontal(|ui| {
                        ui.label(name);
                        if let Some(sha) = cadcraft_engine::lisp::loaded_file_sha(&app.session, name) {
                            let reviewed = cadcraft_engine::lisp::trust::is_approved(sha);
                            ui.label(RichText::new(if reviewed { crate::tl!("Reviewed") } else { crate::tl!("Unreviewed") }).color(t.text_dim));
                        }
                        // Loaded from a path: load it again (after editing it).
                        let from = recent.iter().find(|p| p.rsplit(['/', '\\']).next().is_some_and(|f| f.eq_ignore_ascii_case(name)));
                        if let Some(path) = from
                            && ui.small_button(crate::tl!("Reload")).on_hover_text(path.as_str()).clicked()
                        {
                            load_path = Some(path.clone());
                        }
                    });
                }
            });
            if cfg!(not(target_arch = "wasm32")) {
                ui.separator();
                ui.strong(crate::tl!("History"));
                egui::ScrollArea::vertical().id_salt("appload-history").max_height(140.0).auto_shrink([false, true]).show(ui, |ui| {
                    if recent.is_empty() {
                        ui.label(RichText::new(crate::tl!("Files you load appear here.")).color(t.text_dim));
                    }
                    for path in &recent {
                        ui.push_id(path, |ui| {
                            ui.horizontal(|ui| {
                                if ui.small_button(crate::tl!("Load")).clicked() {
                                    load_path = Some(path.clone());
                                }
                                if ui.small_button("×").on_hover_text(crate::tl!("Remove from History")).clicked() {
                                    forget = Some(path.clone());
                                }
                                let mut on = app.ui.lisp_startup.contains(path);
                                if ui
                                    .checkbox(&mut on, crate::tl!("At startup"))
                                    .on_hover_text(crate::tl!("Load this file each time the app starts (Startup Suite)"))
                                    .changed()
                                {
                                    startup = Some((path.clone(), on));
                                }
                                ui.label(path).on_hover_text(path);
                            });
                        });
                    }
                });
            }
            if let Some(library) = &library {
                library_sections(ui, library.as_ref(), &t);
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(RichText::new(crate::tl!("Unreviewed files ask before they run.")).color(t.text_dim));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(crate::tl!("Close")).clicked() {
                        close = true;
                    }
                });
            });
        });
    if let Some(path) = forget {
        app.ui.recent_lisp.retain(|p| *p != path);
        app.ui.lisp_startup.retain(|p| *p != path);
    }
    if let Some((path, on)) = startup {
        app.ui.lisp_startup.retain(|p| *p != path);
        if on {
            app.ui.lisp_startup.push(path);
        }
    }
    // On the web the picker returns nothing: the file arrives later and shows under Loaded.
    if pick && let Some(path) = app.services.open_file(&crate::LISP_FILE) {
        load_path = Some(path);
    }
    // Loading closes the dialog: the routine may prompt or wait for points on the drawing.
    if let Some(path) = load_path {
        load(app, &path);
        state.path.clear();
        close = true;
    }
    if close {
        *open = false;
    }
    ctx.data_mut(|d| d.insert_temp(id, state));
}

/// The browser's library in the dialog: files waiting for permission, the LISP folder, History.
fn library_sections(ui: &mut egui::Ui, library: &dyn LispLibrary, t: &Tokens) {
    let waiting = library.waiting();
    if !waiting.is_empty() {
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label(crate::tf!("Startup Suite: the browser needs your permission to read {n} file(s) again.", n = waiting.len()));
            if ui.button(RichText::new(crate::tl!("Allow and load")).strong()).on_hover_text(waiting.join(", ")).clicked() {
                library.allow_waiting();
            }
        });
    }
    ui.separator();
    let folder = library.folder();
    ui.horizontal(|ui| {
        ui.strong(crate::tl!("LISP folder"));
        if library.folders_supported() {
            let label = if folder.is_some() { crate::tl!("Change folder...") } else { crate::tl!("Choose folder...") };
            if ui.small_button(label).on_hover_text(crate::tl!("Choose the folder with your .lsp files once; it is remembered")).clicked() {
                library.choose_folder();
            }
        }
    });
    match (library.folders_supported(), folder) {
        (false, _) => {
            ui.label(RichText::new(crate::tl!("This browser cannot keep a folder: use Browse...; a copy of each file is kept.")).color(t.text_dim));
        }
        (true, None) => {
            ui.label(RichText::new(crate::tl!("No folder chosen yet.")).color(t.text_dim));
        }
        (true, Some((name, files))) => {
            ui.label(RichText::new(name).color(t.text_dim));
            egui::ScrollArea::vertical().id_salt("appload-folder").max_height(120.0).auto_shrink([false, true]).show(ui, |ui| {
                if files.is_empty() {
                    ui.label(RichText::new(crate::tl!("No .lsp or .dcl files in this folder")).color(t.text_dim));
                }
                for file in &files {
                    ui.push_id(file, |ui| {
                        ui.horizontal(|ui| {
                            // A DCL file is kept for the routines that call load_dialog.
                            let lisp = crate::is_lisp_file(file) || crate::is_dcl_file(file);
                            if ui.add_enabled(lisp, egui::Button::new(crate::tl!("Load")).small()).clicked() {
                                library.load_from_folder(file);
                            }
                            ui.label(file);
                        });
                    });
                }
            });
        }
    }
    ui.separator();
    ui.strong(crate::tl!("History"));
    let files = library.files();
    egui::ScrollArea::vertical().id_salt("appload-library").max_height(140.0).auto_shrink([false, true]).show(ui, |ui| {
        if files.is_empty() {
            ui.label(RichText::new(crate::tl!("Files you load appear here.")).color(t.text_dim));
        }
        for f in &files {
            ui.push_id(&f.name, |ui| {
                ui.horizontal(|ui| {
                    if ui.small_button(crate::tl!("Load")).clicked() {
                        library.load(&f.name);
                    }
                    if ui.small_button("×").on_hover_text(crate::tl!("Remove from History")).clicked() {
                        library.forget(&f.name);
                    }
                    let mut on = f.startup;
                    if ui
                        .checkbox(&mut on, crate::tl!("At startup"))
                        .on_hover_text(crate::tl!("Load this file each time the app starts (Startup Suite)"))
                        .changed()
                    {
                        library.set_startup(&f.name, on);
                    }
                    ui.label(&f.name);
                    if let Some(at) = f.copy_saved_at {
                        ui.label(RichText::new(crate::tf!("copy saved {when}", when = saved_at(at))).color(t.text_dim)).on_hover_text(crate::tl!(
                            "This browser cannot link to the file: the copy saved then is loaded. Browse... again to update it."
                        ));
                    }
                });
            });
        }
    });
}

/// `ms` since 1970 as "YYYY-MM-DD HH:MM" (UTC).
fn saved_at(ms: f64) -> String {
    let secs = (ms / 1000.0).max(0.0) as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // The civil date from days since 1970-01-01 (H. Hinnant's days_from_civil, inverted).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", rem / 3600, rem % 3600 / 60)
}

#[cfg(test)]
mod tests {
    use cadcraft_engine::Session;

    use crate::{CadApp, Services};

    #[test]
    fn saved_at_reads_as_a_date() {
        assert_eq!(super::saved_at(0.0), "1970-01-01 00:00");
        assert_eq!(super::saved_at(1_762_300_800_000.0), "2025-11-05 00:00");
    }

    #[test]
    fn startup_suite_is_kept_and_loads_once_at_the_first_frame() {
        let dir = std::env::temp_dir().join(format!("cadcraft-startup-suite-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("hello.lsp");
        std::fs::write(&path, "(setq startup-suite-loaded 42)").unwrap();
        let p = path.to_string_lossy().to_string();
        let mut app = CadApp::new(Session::empty(), Services::default());
        app.load_prefs(&serde_json::json!({ "startupLisp": [p] }).to_string());
        assert_eq!(app.ui.lisp_startup, vec![p.clone()]);
        assert!(app.prefs_json().contains("startupLisp"));
        super::startup_tick(&mut app);
        assert_eq!(app.ui.recent_lisp.first(), Some(&p), "loaded (and so in History)");
        app.ui.recent_lisp.clear();
        super::startup_tick(&mut app);
        assert!(app.ui.recent_lisp.is_empty(), "only once per run");
        let _ = std::fs::remove_dir_all(dir);
    }
}
