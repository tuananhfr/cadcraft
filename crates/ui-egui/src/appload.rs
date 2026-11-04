//! The Load/Unload Applications dialog: APPLOAD typed alone, from the Tools menu or from the LISP
//! panel. Browse… opens the host's file picker for an AutoLISP file instead of asking for a typed
//! path; the dialog also lists the files loaded in this session and, on the desktop, the files
//! loaded before (History), each loadable again with one click. `appload path` typed with its
//! path, scripts and JSON calls keep the command-line and JSON forms.

use egui::{RichText, vec2};

use crate::CadApp;
use crate::theme::Tokens;

pub const DIALOG: &str = "appload";

/// Most files the History keeps.
pub const RECENT_LISP: usize = 20;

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

/// Load the file at `path` as APPLOAD does (the review prompt for unreviewed source).
fn load(app: &mut CadApp, path: &str) {
    if crate::is_lisp_file(path) {
        app.open_path(path);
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
                                ui.label(path).on_hover_text(path);
                            });
                        });
                    }
                });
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
