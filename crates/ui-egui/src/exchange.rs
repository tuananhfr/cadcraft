//! EXPORT, IMPORT, PUBLISH and PREVIEW from a menu, the tool bar or the command line: the first
//! three ask for a file, PREVIEW shows the plot in a window. Calls with parameters (scripts, the
//! control channel, MCP) never get here and never open a dialog: they run the engine commands.

use crate::popup::Centered as _;
use std::sync::atomic::{AtomicU32, Ordering};

use egui::TextureHandle;
use serde_json::{Value, json};

use crate::CadApp;

/// Bumped each time PREVIEW is started, so the window renders the drawing as it is now.
static PREVIEW_GEN: AtomicU32 = AtomicU32::new(0);

/// Pixels on the preview's long side: enough to zoom in and check lineweights and plot colours.
pub(crate) const PREVIEW_PX: f64 = 3200.0;

/// Handle a typed or menu-invoked file exchange command (`id` may be an alias).
pub fn route(app: &mut CadApp, id: &str) -> Result<Value, String> {
    let title = app.session.state().map(|s| s.title.clone()).unwrap_or_default();
    let stem = std::path::Path::new(&title).file_stem().map(|s| s.to_string_lossy().to_string()).filter(|s| !s.is_empty());
    let stem = stem.unwrap_or_else(|| "Drawing".into());
    match id {
        "preview" | "pre" => {
            PREVIEW_GEN.fetch_add(1, Ordering::Relaxed);
            app.ui.dialog = Some("preview".into());
            Ok(Value::Null)
        }
        "import" | "imp" => {
            let Some(pick) = app.services.pick_open.as_ref() else { return no_picker(app, "IMPORT", r#"import {"path": "parts.dxf"}"#) };
            match pick() {
                Some(path) => app.run("import", json!({ "path": path })),
                None => Ok(Value::Null),
            }
        }
        // The selected objects, or with nothing selected the entire drawing, to a new drawing file.
        "wblock" | "w" => {
            let Some(pick) = app.services.pick_save.as_ref() else { return no_picker(app, "WBLOCK", r#"wblock {"path": "part.dwg"}"#) };
            let Some(path) = pick(&format!("{stem}-wblock.dwg")) else { return Ok(Value::Null) };
            let mut handles: Vec<String> = app.session.selection().iter().map(|h| h.hex()).collect();
            if handles.is_empty() {
                handles = app.session.doc().map(|d| d.model.iter().map(|e| e.handle.hex()).collect()).unwrap_or_default();
            }
            let done = app.run("wblock", json!({ "path": path, "handles": handles }));
            if let Ok(v) = &done {
                app.session.echo(format!("WBLOCK: {}", v.get("path").and_then(Value::as_str).unwrap_or_default()));
                app.saved_file(&path);
            }
            done
        }
        "publish" | "pdfbook" => {
            let Some(pick) = app.services.pick_save.as_ref() else {
                return no_picker(app, &id.to_ascii_uppercase(), &format!("{id} {{}}"));
            };
            match pick(&app.plot_file_name(&format!("{stem}.pdf"))) {
                Some(path) => {
                    let result = app.run(id, json!({ "path": path }));
                    saved(app, result, &path)
                }
                None => Ok(Value::Null),
            }
        }
        _ => {
            let Some(pick) = app.services.pick_save.as_ref() else { return no_picker(app, "EXPORT", r#"export {"format": "svg"}"#) };
            match pick(&format!("{stem}.svg")) {
                Some(path) => {
                    let result = app.run("export", json!({ "path": path }));
                    saved(app, result, &path)
                }
                None => Ok(Value::Null),
            }
        }
    }
}

/// The card offering to open `path` once the command wrote it.
fn saved(app: &mut CadApp, result: Result<Value, String>, path: &str) -> Result<Value, String> {
    if result.is_ok() {
        app.saved_file(path);
    }
    result
}

fn no_picker(app: &mut CadApp, name: &str, example: &str) -> Result<Value, String> {
    let msg = crate::tf!("{name}: there is no file dialog here; run it with parameters, e.g. {example}", name = name, example = example);
    app.session.echo(msg.clone());
    Err(msg)
}

#[derive(Clone)]
struct Preview {
    generation: u32,
    shown: Result<(TextureHandle, String), String>,
}

/// A preview the Plot dialog asked for: its PLOT parameters (PNG output) and a caption.
#[derive(Clone)]
struct FromPlot {
    params: Value,
    info: String,
}

const FROM_PLOT: &str = "cc_plot_preview_from_plot";

/// Show the Plot dialog's settings as they plot (PLOT with `params`, a PNG); Print... and Close
/// return to the dialog.
pub(crate) fn preview_plot(app: &mut CadApp, ctx: &egui::Context, params: Value, info: String) {
    PREVIEW_GEN.fetch_add(1, Ordering::Relaxed);
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(FROM_PLOT), FromPlot { params, info }));
    app.ui.dialog = Some("preview".into());
}

/// Render the plot preview of the current layout (or model), or of the Plot dialog's settings,
/// as a texture.
fn render(app: &mut CadApp, ctx: &egui::Context) -> Result<(TextureHandle, String), String> {
    if let Some(f) = ctx.data(|d| d.get_temp::<FromPlot>(egui::Id::new(FROM_PLOT))) {
        let r = app.session.execute("plot", &f.params).map_err(|e| e.to_string())?;
        let png = r["data"].as_str().and_then(cadcraft_engine::cmd::file::base64_decode).ok_or("the preview has no image")?;
        let img = image::load_from_memory_with_format(&png, image::ImageFormat::Png).map_err(|e| e.to_string())?.to_rgba8();
        let size = [img.width() as usize, img.height() as usize];
        let tex = ctx.load_texture("plot-preview", egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()), egui::TextureOptions::LINEAR);
        return Ok((tex, f.info));
    }
    let r = app.session.execute("preview", &json!({ "width": PREVIEW_PX })).map_err(|e| e.to_string())?;
    let png = r["data"].as_str().and_then(cadcraft_engine::cmd::file::base64_decode).ok_or("the preview has no image")?;
    let img = image::load_from_memory_with_format(&png, image::ImageFormat::Png).map_err(|e| e.to_string())?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let tex = ctx.load_texture("plot-preview", egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()), egui::TextureOptions::LINEAR);
    let mut info = format!("{} · {}", r["layout"].as_str().unwrap_or(""), r["paper"].as_str().unwrap_or(""));
    if r["landscape"].as_bool() == Some(true) {
        info.push_str(" · landscape");
    }
    Ok((tex, info))
}

/// How the preview is zoomed: `zoom` 1 fits the sheet in the window (0: one texture pixel per
/// screen pixel, resolved on the next frame) and `pan` moves the sheet's centre, in screen points.
#[derive(Clone, Copy)]
struct PreviewView {
    zoom: f32,
    pan: egui::Vec2,
}

impl Default for PreviewView {
    fn default() -> Self {
        PreviewView { zoom: 1.0, pan: egui::Vec2::ZERO }
    }
}

/// Paint the sheet in `rect`, zoomed about the pointer by the wheel, panned by dragging and
/// fitted again by a double click.
fn paint_preview(ui: &egui::Ui, tex: &TextureHandle, rect: egui::Rect, resp: &egui::Response, view: &mut PreviewView) {
    let size = tex.size_vec2();
    let fit = (rect.width() / size.x).min(rect.height() / size.y);
    if !(fit.is_finite() && fit > 0.0) {
        return;
    }
    if view.zoom <= 0.0 {
        view.zoom = 1.0 / fit;
    }
    if resp.double_clicked() {
        *view = PreviewView::default();
    }
    if resp.dragged() {
        view.pan += resp.drag_delta();
    }
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y + i.zoom_delta().ln() * 200.0);
        if scroll != 0.0 {
            let old = view.zoom;
            // Up to 8 screen points per preview pixel; never smaller than half the fitted sheet.
            view.zoom = (old * (scroll / 200.0).exp()).clamp(0.5, 8.0 / fit);
            if let Some(p) = resp.hover_pos() {
                // Keep the sheet point under the pointer where it is.
                let c = rect.center() + view.pan;
                view.pan += (p - c) * (1.0 - view.zoom / old);
            }
        }
    }
    let shown = size * fit * view.zoom;
    let at = egui::Rect::from_center_size(rect.center() + view.pan, shown);
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, crate::theme::Tokens::get().chrome_dark);
    painter.image(tex.id(), at, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
    if resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
}

/// The Plot Preview window: the sheet as it plots, zoomable and pannable, with Print and Close.
pub fn dialog(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) {
    let id = egui::Id::new("cc_plot_preview");
    let generation = PREVIEW_GEN.load(Ordering::Relaxed);
    let cached = ctx.data(|d| d.get_temp::<Preview>(id)).filter(|p| p.generation == generation);
    let preview = match cached {
        Some(p) => p,
        None => {
            let p = Preview { generation, shown: render(app, ctx) };
            ctx.data_mut(|d| d.insert_temp(id, p.clone()));
            p
        }
    };
    let (mut close, mut print) = (false, false);
    let screen = ctx.content_rect();
    let view_id = id.with("view");
    egui::Window::new(crate::tl!("Plot Preview"))
        .open(open)
        .collapsible(false)
        .resizable(true)
        .default_size(egui::vec2(screen.width() * 0.8, screen.height() * 0.8))
        .centered(ctx)
        .show(ctx, |ui| {
            let mut view = ctx.data(|d| d.get_temp::<PreviewView>(view_id)).unwrap_or_default();
            match &preview.shown {
                Ok((tex, info)) => {
                    ui.horizontal(|ui| {
                        ui.label(info);
                        ui.separator();
                        if ui.button(crate::tl!("Fit")).clicked() {
                            view = PreviewView::default();
                        }
                        if ui.button("100%").on_hover_text(crate::tl!("One preview pixel per screen pixel")).clicked() {
                            view.zoom = 0.0;
                        }
                        ui.weak(crate::tl!("Wheel: zoom · drag: pan · double-click: fit"));
                    });
                    let avail = ui.available_size() - egui::vec2(0.0, 32.0);
                    let (rect, resp) = ui.allocate_exact_size(avail.max(egui::vec2(200.0, 150.0)), egui::Sense::click_and_drag());
                    paint_preview(ui, tex, rect, &resp, &mut view);
                }
                Err(e) => {
                    ui.label(e);
                }
            }
            ctx.data_mut(|d| d.insert_temp(view_id, view));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                print = ui.button(crate::tl!("Print...")).clicked();
                close = ui.button(crate::tl!("Close")).clicked();
            });
        });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        close = true;
    }
    if close || print {
        *open = false;
    }
    let from_plot = ctx.data(|d| d.get_temp::<FromPlot>(egui::Id::new(FROM_PLOT))).is_some();
    if !*open {
        ctx.data_mut(|d| {
            d.remove::<Preview>(id);
            d.remove::<PreviewView>(view_id);
            d.remove::<FromPlot>(egui::Id::new(FROM_PLOT));
        });
    }
    if from_plot && !*open {
        // Back to the Plot dialog with its settings; Print... plots them.
        crate::managers::set_flag(ctx, crate::managers::PLOT_NOW, print);
        app.ui.dialog = Some("plot".into());
    } else if print {
        app.start("plot");
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use cadcraft_engine::Session;
    use serde_json::json;

    use crate::{CadApp, Services};

    /// An app whose file dialogs record what they were asked and cancel.
    fn app() -> (CadApp, Rc<RefCell<Vec<String>>>) {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let (a, b) = (asked.clone(), asked.clone());
        let services = Services {
            pick_open: Some(Box::new(move || {
                a.borrow_mut().push("open".into());
                None
            })),
            pick_save: Some(Box::new(move |name: &str| {
                b.borrow_mut().push(name.to_string());
                None
            })),
            ..Services::default()
        };
        (CadApp::new(Session::new(), services), asked)
    }

    #[test]
    fn pdfbook_asks_for_a_pdf_only_when_started_interactively() {
        let (mut app, asked) = app();
        app.start("pdfbook");
        app.cmdline("PDFBOOK");
        assert_eq!(*asked.borrow(), ["Drawing1.pdf", "Drawing1.pdf"]);
        assert!(app.ui.dialog.is_none());

        let _ = app.run("pdfbook", json!({}));
        assert_eq!(asked.borrow().len(), 2, "JSON calls never open a file dialog");
        assert!(app.ui.dialog.is_none());
    }

    #[test]
    fn typed_and_menu_commands_ask_json_calls_never_do() {
        let (mut app, asked) = app();
        app.start("export");
        app.cmdline("PUBLISH");
        app.start("imp");
        assert_eq!(*asked.borrow(), ["Drawing1.svg", "Drawing1.pdf", "open"]);
        assert!(app.ui.dialog.is_none());
        app.cmdline("pre");
        assert_eq!(app.ui.dialog.as_deref(), Some("preview"));
        app.ui.dialog = None;
        app.start("preview");
        assert_eq!(app.ui.dialog.as_deref(), Some("preview"));
        app.ui.dialog = None;

        let _ = app.run("export", json!({ "format": "svg" }));
        let _ = app.run("import", json!({}));
        let _ = app.run("publish", json!({ "layouts": [] }));
        let r = app.run("preview", json!({ "width": 64 })).unwrap();
        assert!(r["data"].is_string());
        assert_eq!(asked.borrow().len(), 3, "JSON calls never open a file dialog");
        assert!(app.ui.dialog.is_none(), "nor the preview window");

        let e = app.run("share", json!({})).unwrap_err();
        assert!(e.contains("not available yet"), "{e}");
    }
}
