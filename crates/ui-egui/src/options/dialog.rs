//! The Options dialog. It reads the engine's settings and the interface state, and changes them
//! only through the OPTIONS JSON form (`app.run("options", …)`), so the dialog, scripts and the
//! control channel share one path. Changes apply at once.
//!
//! The open tab is part of the dialog name (`"options:selection"`), so `ui.set` can show any tab.

use egui::{Color32, RichText, Sense, Stroke, vec2};
use serde_json::{Map, Value, json};

use crate::CadApp;
use crate::animation::AnimationPref;
use crate::theme::{ThemePref, Tokens};
use crate::wsprofile::schema::Density;

/// The tabs: (id in the dialog name, label).
pub(super) fn tabs() -> [(&'static str, &'static str); 9] {
    [
        ("paths", crate::tl!("Files")),
        ("display", crate::tl!("Display")),
        ("files", crate::tl!("Open and Save")),
        ("plot", crate::tl!("Plot and Publish")),
        ("system", crate::tl!("System")),
        ("drafting", crate::tl!("Drafting")),
        ("selection", crate::tl!("Selection")),
        ("preferences", crate::tl!("User Preferences")),
        ("profiles", crate::tl!("Profiles")),
    ]
}

const WIDTH: f32 = 580.0;
const MIN_TAB_HEIGHT: f32 = 200.0;

/// Show the Options dialog (`name` is `"options"` or `"options:<tab>"`).
pub fn dialog(app: &mut CadApp, ctx: &egui::Context, name: &str, open: &mut bool) {
    if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        *open = false;
        return;
    }
    let tabs = tabs();
    let tab = name.strip_prefix("options:").and_then(|t| tabs.iter().find(|(id, _)| *id == t)).map_or("display", |(id, _)| *id);
    let mut changes = Map::new();
    let mut next_tab = None;
    let mut start = None;
    let mut close = false;
    let center = ctx.content_rect().center();
    egui::Window::new(crate::tl!("Options"))
        .id(egui::Id::new("cc_options"))
        .open(open)
        .resizable(false)
        .collapsible(false)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(center)
        .show(ctx, |ui| {
            ui.set_width(WIDTH);
            ui.horizontal_wrapped(|ui| {
                for (id, label) in tabs {
                    if ui.selectable_label(tab == id, crate::i18n::t(label)).clicked() {
                        next_tab = Some(id);
                    }
                }
            });
            ui.separator();
            ui.add_space(4.0);
            let top = ui.cursor().top();
            match tab {
                "paths" => paths(app, ui, &mut changes, &mut start),
                "files" => files(app, ui, &mut changes),
                "plot" => plot_publish(app, ui, &mut changes, &mut start),
                "system" => system(app, ui, &mut changes, &mut start),
                "drafting" => drafting(app, ui, &mut changes, &mut start),
                "selection" => selection(app, ui, &mut changes),
                "preferences" => preferences(app, ui, &mut changes),
                "profiles" => profiles(app, ui, &mut changes),
                _ => display(app, ui, &mut changes),
            }
            // The same height on every tab, so switching tabs doesn't move the buttons.
            ui.add_space((MIN_TAB_HEIGHT - (ui.cursor().top() - top)).max(8.0));
            ui.separator();
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(crate::tl!("Close")).clicked() {
                        close = true;
                    }
                    ui.label(RichText::new(crate::tl!("Changes apply at once and are kept for next time.")).small().color(Tokens::get().text_faint));
                });
            });
        });
    if close {
        *open = false;
    }
    if let Some(t) = next_tab {
        app.ui.dialog = Some(format!("options:{t}"));
    }
    if !changes.is_empty() {
        let _ = app.run("options", Value::Object(changes));
    }
    if let Some(id) = start {
        app.start(id);
    }
}

fn grid(ui: &mut egui::Ui, id: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Grid::new(id).num_columns(2).spacing(vec2(14.0, 8.0)).show(ui, add);
}

fn hint(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).small().color(Tokens::get().text_dim));
}

fn theme_label(t: ThemePref) -> &'static str {
    match t {
        ThemePref::System => crate::tl!("Use System Setting"),
        ThemePref::Light => crate::tl!("Light"),
        ThemePref::Dark => crate::tl!("Dark"),
    }
}

fn animations_label(a: AnimationPref) -> &'static str {
    match a {
        AnimationPref::System => crate::tl!("Use System Setting"),
        AnimationPref::On => crate::tl!("On"),
        AnimationPref::Off => crate::tl!("Off"),
    }
}

fn density_label(d: Density) -> &'static str {
    match d {
        Density::Compact => crate::tl!("Compact"),
        Density::Normal => crate::tl!("Normal"),
        Density::Comfortable => crate::tl!("Comfortable"),
    }
}

/// A colour button, its hex value and a Default button; a change goes into `changes` under `key`.
fn color_row(ui: &mut egui::Ui, current: Option<Color32>, default: Color32, key: &str, changes: &mut Map<String, Value>) {
    ui.horizontal(|ui| {
        let shown = current.unwrap_or(default);
        let mut rgb = [shown.r(), shown.g(), shown.b()];
        if ui.color_edit_button_srgb(&mut rgb).changed() {
            changes.insert(key.into(), json!(super::hex(Color32::from_rgb(rgb[0], rgb[1], rgb[2]))));
        }
        ui.monospace(super::hex(shown));
        if ui.add_enabled(current.is_some(), egui::Button::new(crate::tl!("Default"))).clicked() {
            changes.insert(key.into(), Value::Null);
        }
    });
}

/// A square of `side` points in `color` on the drawing-area background (marker and pickbox
/// previews).
fn preview_square(ui: &mut egui::Ui, side: f32, color: Color32) {
    let t = Tokens::get();
    let (rect, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 3.0, t.canvas);
    let side = side.clamp(1.0, 32.0);
    p.rect_stroke(egui::Rect::from_center_size(rect.center(), vec2(side, side)), 0.0, Stroke::new(2.0, color), egui::StrokeKind::Middle);
}

fn display(app: &mut CadApp, ui: &mut egui::Ui, changes: &mut Map<String, Value>) {
    grid(ui, "options_display", |ui| {
        ui.label(crate::tl!("Interface theme"));
        let mut theme = app.ui.theme;
        egui::ComboBox::from_id_salt("options_theme").selected_text(theme_label(theme)).show_ui(ui, |ui| {
            for t in ThemePref::ALL {
                ui.selectable_value(&mut theme, t, theme_label(t));
            }
        });
        if theme != app.ui.theme {
            changes.insert("theme".into(), json!(theme.as_str()));
        }
        ui.end_row();

        ui.label(crate::tl!("Interface density"));
        let mut density = app.ws.effective.layout.density;
        egui::ComboBox::from_id_salt("options_density").selected_text(density_label(density)).show_ui(ui, |ui| {
            for value in [Density::Compact, Density::Normal, Density::Comfortable] {
                ui.selectable_value(&mut density, value, density_label(value));
            }
        });
        if density != app.ws.effective.layout.density
            && let Err(error) = app.run("ui.density", json!({"density": density}))
        {
            app.set_status(error);
        }
        ui.end_row();

        ui.label(crate::tl!("Interface scale"));
        let preview_id = ui.id().with("interface_scale_preview");
        let preview = ui.ctx().data(|data| data.get_temp::<f32>(preview_id));
        let mut scale = preview.unwrap_or(app.ws.device.ui_scale);
        let response = ui.add(egui::Slider::new(&mut scale, 0.75..=2.0).step_by(0.05));
        response.widget_info(|| egui::WidgetInfo::slider(true, f64::from(scale), crate::tl!("Interface scale")));
        if response.is_pointer_button_down_on() {
            ui.ctx().data_mut(|data| data.insert_temp(preview_id, scale));
        } else if response.drag_stopped() || response.changed() || preview.is_some() {
            ui.ctx().data_mut(|data| data.remove::<f32>(preview_id));
            if scale != app.ws.device.ui_scale {
                changes.insert("uiScale".into(), json!(scale));
            }
        }
        ui.end_row();

        ui.label(crate::tl!("Animation effects"));
        let mut animations = app.ui.animations;
        egui::ComboBox::from_id_salt("options_animations").selected_text(animations_label(animations)).show_ui(ui, |ui| {
            for a in AnimationPref::ALL {
                ui.selectable_value(&mut animations, a, animations_label(a));
            }
        });
        if animations != app.ui.animations {
            changes.insert("animations".into(), json!(animations.as_str()));
        }
        ui.end_row();

        ui.label(crate::tl!("File tabs above ribbon"));
        let mut top = app.ui.file_tabs_at_top;
        if ui.checkbox(&mut top, crate::tl!("On")).changed() {
            changes.insert("fileTabsAtTop".into(), json!(top));
        }
        ui.end_row();

        ui.label(crate::tl!("Restore detail after navigation"));
        let mut settled = app.ui.coalesce_navigation;
        if ui.checkbox(&mut settled, crate::tl!("On")).changed() {
            changes.insert("coalesceNavigation".into(), json!(settled));
        }
        ui.end_row();

        ui.label(crate::tl!("Previous views to keep"));
        let mut limit = app.ui.view_history_limit;
        if ui.add(egui::Slider::new(&mut limit, 1..=100)).changed() {
            changes.insert("viewHistoryLimit".into(), json!(limit));
        }
        ui.end_row();

        ui.label(crate::tl!("Interface scale"));
        let scale = app.options.interface_scale;
        let percent = |s: f32| format!("{} %", (s * 100.0).round());
        egui::ComboBox::from_id_salt("options_interface_scale").selected_text(percent(scale)).show_ui(ui, |ui| {
            for n in [75u16, 100, 125, 150, 175, 200, 250, 300] {
                let s = f32::from(n) / 100.0;
                if ui.selectable_label((scale - s).abs() < 1e-4, format!("{n} %")).clicked() && (scale - s).abs() >= 1e-4 {
                    changes.insert("interfaceScale".into(), json!(s));
                }
            }
        });
        ui.end_row();

        ui.label(crate::tl!("Model background"));
        color_row(ui, app.options.model_background, Tokens::DARK.canvas, "modelBackground", changes);
        ui.end_row();

        ui.label(crate::tl!("Layout paper"));
        color_row(ui, app.options.paper_background, Tokens::DARK.paper, "paperBackground", changes);
        ui.end_row();

        ui.label(crate::tl!("Crosshair size"));
        let mut size = app.session.settings.cursorsize;
        if ui.add(egui::Slider::new(&mut size, 1.0..=100.0).integer().suffix(" %")).changed() {
            changes.insert("CURSORSIZE".into(), json!(size));
        }
        ui.end_row();

        ui.label(crate::tl!("Command line history"));
        let mut lines = app.ui.history_lines;
        if ui.add(egui::DragValue::new(&mut lines).range(0..=crate::cmdline::MAX_LINES)).changed() {
            changes.insert("historyLines".into(), json!(lines));
        }
        ui.end_row();
    });
    ui.add_space(6.0);
    let mut system_cursor = app.ui.system_cursor;
    if ui.checkbox(&mut system_cursor, crate::tl!("Keep the system cursor visible over the drawing area")).changed() {
        changes.insert("systemCursor".into(), json!(system_cursor));
    }
    hint(ui, crate::tl!("Screen magnifiers, screen readers and recorders follow the system cursor."));
}

fn files(app: &CadApp, ui: &mut egui::Ui, changes: &mut Map<String, Value>) {
    grid(ui, "options_files", |ui| {
        ui.label(crate::tl!("Save new drawings as"));
        ui.horizontal(|ui| {
            for f in crate::SaveFormat::ALL {
                let label = match f {
                    crate::SaveFormat::Dxf => crate::tl!("DXF"),
                    crate::SaveFormat::Dwg => crate::tl!("DWG"),
                };
                if ui.radio(app.ui.save_format == f, label).clicked() && app.ui.save_format != f {
                    changes.insert("saveFormat".into(), json!(f.as_str()));
                }
            }
        });
        ui.end_row();

        ui.label(crate::tl!("Default save version"));
        let current = crate::SaveVersion::parse(&app.ui.save_version).unwrap_or_default();
        let mut version = current;
        egui::ComboBox::from_id_salt("options_save_version").selected_text(version.year()).show_ui(ui, |ui| {
            for v in crate::SaveVersion::ALL {
                ui.selectable_value(&mut version, v, v.year());
            }
        });
        if version != current {
            changes.insert("saveVersion".into(), json!(version.year()));
        }
        ui.end_row();

        ui.label(crate::tl!("Automatic save every"));
        let mut minutes = cadcraft_engine::autosave::savetime();
        let max = cadcraft_engine::autosave::MAX_SAVETIME;
        if ui.add(egui::DragValue::new(&mut minutes).range(0..=max).suffix(format!(" {}", crate::tl!("min")))).changed() {
            changes.insert("SAVETIME".into(), json!(minutes));
        }
        ui.end_row();

        // Off (0) unless the user turns it on: it overwrites the drawing's own file.
        ui.label(crate::tl!("Save to the drawing's own file every"));
        let mut minutes = app.ui.save_to_file_minutes;
        let max = crate::save_to_file::MAX_MINUTES;
        ui.horizontal(|ui| {
            if ui.add(egui::DragValue::new(&mut minutes).range(0..=max).suffix(format!(" {}", crate::tl!("min")))).changed() {
                changes.insert("saveToFileMinutes".into(), json!(minutes));
            }
            let hint = if minutes == 0 { crate::tl!("Off") } else { crate::tl!("Overwrites the opened file") };
            ui.label(egui::RichText::new(hint).weak())
                .on_hover_text(crate::tl!("Saves drawings with changes back to the file they were opened from. 0 turns it off."));
        });
        ui.end_row();

        ui.label(crate::tl!("Automatic save file location"));
        // Edited as text; the folder changes when the field loses focus.
        let id = egui::Id::new("cc_options_savefilepath");
        let current = cadcraft_engine::autosave::savefilepath();
        let mut path = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| current.clone());
        let r = ui.add(egui::TextEdit::singleline(&mut path).desired_width(330.0));
        if r.changed() {
            ui.data_mut(|d| d.insert_temp(id, path.clone()));
        }
        if r.lost_focus() {
            ui.data_mut(|d| d.remove::<String>(id));
            if path.trim() != current {
                changes.insert("SAVEFILEPATH".into(), json!(path.trim()));
            }
        }
        ui.end_row();

        // Where plotted PDFs are saved (UBOT CAD góp ý 09/11 #3). The browser downloads files
        // instead, with no folder to choose.
        if cfg!(not(target_arch = "wasm32")) {
            ui.label(crate::tl!("PDF and plot file location"));
            ui.horizontal(|ui| {
                let current = &app.options.plot_folder;
                if let Some(path) = text_setting(ui, "cc_options_plotfolder", current, 260.0) {
                    changes.insert("plotFolder".into(), json!(path));
                }
                if let Some(pick) = &app.services.pick_folder
                    && ui.button(crate::tl!("Browse...")).clicked()
                    && let Some(path) = pick()
                {
                    changes.insert("plotFolder".into(), json!(path));
                }
                if !current.is_empty() && ui.button(crate::tl!("None")).clicked() {
                    changes.insert("plotFolder".into(), json!(""));
                }
            });
            ui.end_row();
        }
    });
    hint(ui, crate::tl!("A drawing opened from a file keeps that file's format."));
    hint(ui, crate::tl!("Save and Save As write DWG and DXF files in the default version. 0 minutes turns automatic save off."));
    if cfg!(not(target_arch = "wasm32")) {
        hint(ui, crate::tl!("Plot, Export PDF and Publish open their save dialog in the PDF folder; empty: the dialog's own choice."));
    }
}

/// Files: where CADCraft finds the template QNEW starts from and the fonts drawn for missing ones.
fn paths(app: &mut CadApp, ui: &mut egui::Ui, changes: &mut Map<String, Value>, start: &mut Option<&'static str>) {
    let mut fonts = Map::new();
    grid(ui, "options_paths", |ui| {
        // A template is a file on this computer; the browser has no lasting file paths.
        if cfg!(not(target_arch = "wasm32")) {
            ui.label(crate::tl!("Default template for QNEW"));
            ui.horizontal(|ui| {
                let current = cadcraft_engine::cmd::file::qnew_template();
                if let Some(path) = text_setting(ui, "cc_options_qnew", &current, 260.0) {
                    changes.insert("QNEWTEMPLATE".into(), json!(path));
                }
                if ui.button(crate::tl!("Browse...")).clicked()
                    && let Some(path) = app.services.open_file(&crate::LAYOUT_TEMPLATE_FILE)
                {
                    changes.insert("QNEWTEMPLATE".into(), json!(path));
                }
                if !current.is_empty() && ui.button(crate::tl!("None")).clicked() {
                    changes.insert("QNEWTEMPLATE".into(), json!(""));
                }
            });
            ui.end_row();
        }

        ui.label(crate::tl!("Alternate font (FONTALT)"));
        let alt = cadcraft_fonts::ttf::font_alt();
        if let Some(v) = text_setting(ui, "cc_options_fontalt", &alt, 260.0) {
            fonts.insert("alt".into(), json!(v));
        }
        ui.end_row();

        ui.label(crate::tl!("Fallback fonts (FONTFALLBACK)"));
        let fallback = cadcraft_fonts::ttf::fallback_fonts();
        if let Some(v) = text_setting(ui, "cc_options_fontfallback", &fallback, 330.0) {
            fonts.insert("fallback".into(), json!(v));
        }
        ui.end_row();

        ui.label("");
        if ui.button(crate::tl!("Font Mapping...")).on_hover_text(crate::tl!("Which fonts are drawn for the ones this computer lacks")).clicked() {
            *start = Some("fonts");
        }
        ui.end_row();
    });
    hint(ui, crate::tl!("The alternate font draws SHX fonts that can't be found; fallback fonts draw characters a font lacks."));
    if !fonts.is_empty() {
        // Errors are echoed on the command line by `run`.
        let _ = app.run("fonts", Value::Object(fonts));
    }
}

/// A text setting edited in place and committed when the field loses focus: the new text, if it
/// changed.
fn text_setting(ui: &mut egui::Ui, id: &str, current: &str, width: f32) -> Option<String> {
    let id = egui::Id::new(id);
    let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| current.to_string());
    let r = ui.add(egui::TextEdit::singleline(&mut text).desired_width(width).char_limit(1024));
    if r.changed() {
        ui.data_mut(|d| d.insert_temp(id, text.clone()));
    }
    if r.lost_focus() {
        ui.data_mut(|d| d.remove::<String>(id));
        if text.trim() != current {
            return Some(text.trim().to_string());
        }
    }
    None
}

/// Plot and Publish: plot transparency and the plotting managers.
fn plot_publish(app: &CadApp, ui: &mut egui::Ui, changes: &mut Map<String, Value>, start: &mut Option<&'static str>) {
    grid(ui, "options_plot", |ui| {
        ui.label(crate::tl!("Plot transparency (PLOTTRANSPARENCYOVERRIDE)"));
        ui.vertical(|ui| {
            let current = app.session.settings.plot_transparency_override;
            for (v, label) in [(0, crate::tl!("Never")), (1, crate::tl!("As each page setup says")), (2, crate::tl!("Always"))] {
                if ui.radio(current == v, label).clicked() && current != v {
                    changes.insert("PLOTTRANSPARENCYOVERRIDE".into(), json!(v));
                }
            }
        });
        ui.end_row();

        ui.label(crate::tl!("Plotters"));
        if ui.button(crate::tl!("Plotter Manager...")).clicked() {
            *start = Some("plottermanager");
        }
        ui.end_row();

        ui.label(crate::tl!("Plot style tables"));
        if ui.button(crate::tl!("Plot Style Table Settings...")).clicked() {
            *start = Some("stylesmanager");
        }
        ui.end_row();

        ui.label(crate::tl!("Page setups"));
        if ui.button(crate::tl!("Page Setup Manager...")).clicked() {
            *start = Some("pagesetup");
        }
        ui.end_row();
    });
    hint(ui, crate::tl!("A plot uses its layout's page setup: the device, paper, plot style table and scale."));
}

/// System: how the view and the selection behave, and the drawing safety tools.
fn system(app: &CadApp, ui: &mut egui::Ui, changes: &mut Map<String, Value>, start: &mut Option<&'static str>) {
    let st = &app.session.settings;
    grid(ui, "options_system", |ui| {
        ui.label(crate::tl!("Mouse wheel zoom factor (ZOOMFACTOR)"));
        let mut zoom = st.zoomfactor;
        if ui.add(egui::Slider::new(&mut zoom, 3..=100)).changed() {
            changes.insert("ZOOMFACTOR".into(), json!(zoom));
        }
        ui.end_row();

        ui.label(crate::tl!("Graphics"));
        let mut on = app.options.hardware_acceleration;
        let r = ui
            .add_enabled(app.canvas.gpu_target.is_some(), egui::Checkbox::new(&mut on, crate::tl!("Hardware acceleration")))
            .on_hover_text(crate::tl!(
                "Draws the drawing area with the graphics card. Turn it off only if objects you draw don't show (their grips still do) or the drawing looks garbled: large drawings are much slower without it."
            ))
            .on_disabled_hover_text(crate::tl!("This window draws without the graphics card"));
        if r.changed() {
            changes.insert("hardwareAcceleration".into(), json!(on));
        }
        ui.end_row();
        if app.canvas.gpu_failed {
            ui.label("");
            ui.label(egui::RichText::new(crate::tl!("A graphics error turned it off until UbotCAD restarts")).weak());
            ui.end_row();
        }

        ui.label("");
        let mut every = st.acadlspasdoc;
        if ui.checkbox(&mut every, crate::tl!("Load acad.lsp with every drawing (ACADLSPASDOC)")).changed() {
            changes.insert("ACADLSPASDOC".into(), json!(i32::from(every)));
        }
        ui.end_row();

        ui.label(crate::tl!("Drawing recovery"));
        if ui.button(crate::tl!("Drawing Recovery Manager...")).clicked() {
            *start = Some("drawingrecovery");
        }
        ui.end_row();

        ui.label(crate::tl!("LISP security"));
        if ui.button(crate::tl!("Trusted LISP files...")).clicked() {
            *start = Some("lisptrust");
        }
        ui.end_row();
    });
}

fn drafting(app: &CadApp, ui: &mut egui::Ui, changes: &mut Map<String, Value>, start: &mut Option<&'static str>) {
    let t = Tokens::get();
    grid(ui, "options_drafting", |ui| {
        ui.label(crate::tl!("Object snap marker size"));
        ui.horizontal(|ui| {
            let mut size = app.options.snap_marker_size;
            if ui.add(egui::Slider::new(&mut size, super::SNAP_MARKER_SIZES).integer()).changed() {
                changes.insert("snapMarkerSize".into(), json!(size));
            }
            preview_square(ui, size, t.snap);
        });
        ui.end_row();

        ui.label(crate::tl!("Object snap aperture"));
        ui.horizontal(|ui| {
            let mut aperture = app.session.settings.aperture;
            if ui.add(egui::Slider::new(&mut aperture, 1.0..=50.0).integer().suffix(" px")).changed() {
                changes.insert("APERTURE".into(), json!(aperture));
            }
            preview_square(ui, aperture as f32, t.crosshair);
        });
        ui.end_row();
    });
    hint(ui, crate::tl!("The aperture is how near the cursor must come to a point for an object snap to find it."));
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label(crate::tl!("Snap, grid, polar tracking and Dynamic Input:"));
        if ui.button(crate::tl!("Drafting Settings...")).clicked() {
            *start = Some("dsettings");
        }
    });
}

fn selection(app: &CadApp, ui: &mut egui::Ui, changes: &mut Map<String, Value>) {
    let t = Tokens::get();
    let st = &app.session.settings;
    let mut effects = ui.ctx().data(|d| d.get_temp::<bool>(egui::Id::new(VISUAL_EFFECTS)).unwrap_or(false));
    ui.columns(2, |cols| {
        let [left, right] = cols else { return };
        // Left: how objects are picked.
        heading(left, crate::tl!("Pickbox size"));
        left.horizontal(|ui| {
            let mut pickbox = st.pickbox;
            if ui.add(egui::Slider::new(&mut pickbox, 0.0..=50.0).integer().suffix(" px")).changed() {
                changes.insert("PICKBOX".into(), json!(pickbox));
            }
            preview_square(ui, (pickbox * 3.0) as f32, t.crosshair);
        });
        left.add_space(8.0);
        heading(left, crate::tl!("Selection modes"));
        let mut pickfirst = st.pickfirst;
        if left.checkbox(&mut pickfirst, crate::tl!("Select objects first, then choose a command")).changed() {
            changes.insert("PICKFIRST".into(), json!(i32::from(pickfirst)));
        }
        let mut shift_adds = !st.pickadd;
        if left.checkbox(&mut shift_adds, crate::tl!("Hold Shift to add to the selection")).changed() {
            changes.insert("PICKADD".into(), json!(i32::from(!shift_adds)));
        }
        let mut grouping = st.pickstyle & 1 != 0;
        let mut two_clicks = !st.pickdrag;
        if left
            .checkbox(&mut two_clicks, crate::tl!("Select using two clicks only"))
            .on_hover_text(crate::tl!("Define each corner of the selection window with a separate click."))
            .changed()
        {
            changes.insert("PICKDRAG".into(), json!(if two_clicks { 0 } else { 2 }));
        }
        if left.checkbox(&mut grouping, crate::tl!("Object grouping")).changed() {
            changes.insert("PICKSTYLE".into(), json!((st.pickstyle & !1) | u8::from(grouping)));
        }
        let mut qp = st.qpmode;
        if left.checkbox(&mut qp, crate::tl!("Show Quick Properties for selected objects")).changed() {
            changes.insert("QPMODE".into(), json!(i32::from(qp)));
        }
        left.add_space(4.0);
        left.label(crate::tl!("Selection effect color"));
        color_row(left, app.options.selection_color, crate::theme::Tokens::of(crate::theme::active()).selection, "selectionColor", changes);

        // Right: grips and the preview under the cursor.
        heading(right, crate::tl!("Grip size"));
        right.horizontal(|ui| {
            let mut grip = st.gripsize;
            if ui.add(egui::Slider::new(&mut grip, 1.0..=20.0).integer().suffix(" px")).changed() {
                changes.insert("GRIPSIZE".into(), json!(grip));
            }
            preview_square(ui, (grip * 2.0) as f32, t.grip);
        });
        right.add_space(8.0);
        heading(right, crate::tl!("Grips"));
        let mut grips = st.grips > 0;
        if right.checkbox(&mut grips, crate::tl!("Show grips")).changed() {
            changes.insert("GRIPS".into(), json!(u8::from(grips)));
        }
        right.horizontal(|ui| {
            let mut limit = st.gripobjlimit;
            if ui.add_enabled(st.grips > 0, egui::DragValue::new(&mut limit).range(0..=32_767)).changed() {
                changes.insert("GRIPOBJLIMIT".into(), json!(limit));
            }
            ui.label(crate::tl!("Object selection limit for display of grips"));
        });
        right.add_space(8.0);
        heading(right, crate::tl!("Preview"));
        right.label(crate::tl!("Selection preview"));
        let (mut asking, mut idle) = (st.selectionpreview & 2 != 0, st.selectionpreview & 1 != 0);
        let a = right.checkbox(&mut asking, crate::tl!("When a command is active")).changed();
        let b = right.checkbox(&mut idle, crate::tl!("When no command is active")).changed();
        if a || b {
            changes.insert("SELECTIONPREVIEW".into(), json!(u8::from(idle) | (u8::from(asking) << 1)));
        }
        if right.button(crate::tl!("Visual Effect Settings...")).clicked() {
            effects = true;
        }
    });
    if effects {
        visual_effects(ui.ctx(), st, &mut effects, changes);
    }
    ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(VISUAL_EFFECTS), effects));
}

/// Whether the Visual Effect Settings window is open (egui temp data).
const VISUAL_EFFECTS: &str = "cc_options_visual_effects";

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).strong());
}

/// Visual Effect Settings: the selection area (window and crossing fills) and the objects the
/// cursor never highlights (PREVIEWFILTER). Changes apply at once, as on the Options tabs.
fn visual_effects(ctx: &egui::Context, st: &cadcraft_engine::Settings, open: &mut bool, changes: &mut Map<String, Value>) {
    let mut close = false;
    egui::Window::new(crate::tl!("Visual Effect Settings"))
        .id(egui::Id::new("cc_visual_effects"))
        .open(open)
        .resizable(false)
        .collapsible(false)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .show(ctx, |ui| {
            ui.columns(2, |cols| {
                let [left, right] = cols else { return };
                heading(left, crate::tl!("Selection Area Effect"));
                let mut area = st.selectionarea;
                if left.checkbox(&mut area, crate::tl!("Indicate selection area")).changed() {
                    changes.insert("SELECTIONAREA".into(), json!(i32::from(area)));
                }
                left.add_enabled_ui(st.selectionarea, |ui| {
                    ui.label(crate::tl!("Window selection color:"));
                    aci_row(ui, st.windowareacolor, "WINDOWAREACOLOR", changes);
                    ui.label(crate::tl!("Crossing selection color:"));
                    aci_row(ui, st.crossingareacolor, "CROSSINGAREACOLOR", changes);
                    ui.label(crate::tl!("Selection area opacity:"));
                    let mut opacity = st.selectionareaopacity;
                    if ui.add(egui::Slider::new(&mut opacity, 0..=100)).changed() {
                        changes.insert("SELECTIONAREAOPACITY".into(), json!(opacity));
                    }
                });

                heading(right, crate::tl!("Selection Preview Filter"));
                right.label(crate::tl!("Exclude:"));
                for (bit, label) in [
                    (1u8, crate::tl!("Objects on locked layers")),
                    (2, crate::tl!("Xrefs")),
                    (4, crate::tl!("Tables")),
                    (32, crate::tl!("Groups")),
                    (8, crate::tl!("Multiline text")),
                    (16, crate::tl!("Hatches")),
                ] {
                    let mut on = st.previewfilter & bit != 0;
                    if right.checkbox(&mut on, label).changed() {
                        changes.insert("PREVIEWFILTER".into(), json!(if on { st.previewfilter | bit } else { st.previewfilter & !bit }));
                    }
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(crate::tl!("Close")).clicked() {
                        close = true;
                    }
                });
            });
        });
    if close {
        *open = false;
    }
}

/// A colour by its index (ACI 1-255): a swatch and the number; a change goes into `changes`.
fn aci_row(ui: &mut egui::Ui, current: u8, key: &str, changes: &mut Map<String, Value>) {
    ui.horizontal(|ui| {
        let c = cadcraft_color::aci_rgb(current);
        let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
        ui.painter().rect_filled(r, 2.0, Color32::from_rgb(c.0, c.1, c.2));
        let mut v = current;
        if ui.add(egui::DragValue::new(&mut v).range(1..=255).prefix(format!("{} ", crate::tl!("Color")))).changed() {
            changes.insert(key.into(), json!(v));
        }
    });
}

fn preferences(app: &CadApp, ui: &mut egui::Ui, changes: &mut Map<String, Value>) {
    grid(ui, "options_preferences", |ui| {
        ui.label(crate::tl!("Interface language"));
        let mut lang = app.ui.interface_language;
        egui::ComboBox::from_id_salt("options_language").selected_text(lang.name()).show_ui(ui, |ui| {
            for p in crate::i18n::Preference::ALL {
                ui.selectable_value(&mut lang, p, p.name());
            }
        });
        if lang != app.ui.interface_language {
            changes.insert("interfaceLanguage".into(), json!(lang.code()));
        }
        ui.end_row();

        ui.label(crate::tl!("Largest array"));
        let mut max = app.session.settings.maxarray;
        if ui.add(egui::DragValue::new(&mut max).range(100..=10_000_000).speed(1000.0).suffix(format!(" {}", crate::tl!("objects")))).changed() {
            changes.insert("MAXARRAY".into(), json!(max));
        }
        ui.end_row();
    });
    hint(ui, crate::tl!("An array that would create more objects than this is refused."));
    ui.add_space(6.0);
    let mut timed = app.options.time_sensitive_right_click;
    if ui.checkbox(&mut timed, crate::tl!("Time-sensitive right-click: a quick click is Enter, holding opens the menu")).changed() {
        changes.insert("timeSensitiveRightClick".into(), json!(timed));
    }
    hint(ui, crate::tl!("Turned off, a right-click while a command runs always opens the shortcut menu."));
}

fn profiles(app: &CadApp, ui: &mut egui::Ui, changes: &mut Map<String, Value>) {
    ui.label(crate::tl!(
        "UbotCAD keeps these preferences, object snap modes and drafting toggles for your user account and restores them when it starts."
    ));
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if ui.button(crate::tl!("Reset to Defaults")).clicked() {
            changes.insert("reset".into(), json!(true));
        }
        if ui.button(crate::tl!("Copy as JSON")).clicked() {
            ui.ctx().copy_text(serde_json::to_string_pretty(&super::report(app)).unwrap_or_default());
        }
    });
    hint(ui, crate::tl!("Reset keeps the interface language."));
}
