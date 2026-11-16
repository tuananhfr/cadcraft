//! Narrow screens (a phone, or a window squeezed below a tablet's width): the drawing takes the
//! whole content area. Docked palettes, the Tools rail and the side toolbars stay in the saved
//! workspace but are not drawn; the ribbon shows only its tabs; a palette the user opens appears
//! as one closable sheet over the drawing instead of a column that would leave no canvas.
//! Nothing here is written to the workspace profile, so a wide screen keeps its arrangement.

use serde_json::json;

use crate::CadApp;
use crate::docking::Panel;

/// Below this content width (points) the narrow layout starts.
pub const ENTER_BELOW: f32 = 700.0;
/// Above this width it ends; the gap keeps a resize across the threshold from flickering.
pub const LEAVE_ABOVE: f32 = 760.0;
/// Palettes offered by the "Panels" button, in menu order.
pub const LAUNCHER: &[Panel] = &[Panel::Layers, Panel::Properties, Panel::ToolSets, Panel::History, Panel::Blocks];

/// The ViewCube's size on a phone (about 80 pt across instead of 136).
pub const VIEWCUBE_SCALE: f32 = 0.6;

/// Status-bar toggles a phone keeps on the bar; the others go behind its "…" button.
pub const STATUS_PRIMARY: &[&str] = &["grid", "snap", "ortho", "polar", "otrack", "osnap", "dynmode"];

pub fn status_primary(command: &str) -> bool {
    STATUS_PRIMARY.contains(&command)
}

#[derive(Default)]
pub struct State {
    pub active: bool,
    /// The palette shown as a sheet over the drawing.
    pub sheet: Option<Panel>,
    /// The full ribbon for this session only (the saved preference is left alone).
    pub ribbon_full: bool,
    /// Palettes in the layout last frame: one that appears afterwards was opened by the user.
    seen: Vec<Panel>,
}

/// Whether the narrow layout applies at `width`, given whether it applied last frame.
pub fn next_active(active: bool, width: f32) -> bool {
    if !width.is_finite() || width <= 0.0 {
        return active;
    }
    if active { width <= LEAVE_ABOVE } else { width < ENTER_BELOW }
}

/// The sheet after a frame in which the layout holds `now` and held `before`: a newly added
/// palette is shown; a shown palette that left the layout closes the sheet.
pub fn next_sheet(sheet: Option<Panel>, before: &[Panel], now: &[Panel]) -> Option<Panel> {
    if let Some(added) = now.iter().rev().find(|panel| **panel != Panel::Canvas && !before.contains(panel)) {
        return Some(*added);
    }
    sheet.filter(|panel| now.contains(panel))
}

fn palettes(app: &CadApp) -> Vec<Panel> {
    let layout = &app.ui.docking.layout;
    Panel::ALL.iter().chain(Panel::ON_DEMAND).copied().filter(|panel| *panel != Panel::Canvas && layout.contains(panel)).collect()
}

/// Measures the screen once per frame, before anything is laid out.
pub fn begin_frame(app: &mut CadApp, ctx: &egui::Context) {
    let active = next_active(app.phone.active, ctx.content_rect().width());
    if active != app.phone.active {
        app.phone = State { active, seen: palettes(app), ..State::default() };
        ctx.request_repaint();
    }
    if !active {
        return;
    }
    // Menu switches (Layers, Properties…) still reach the layout while it is not drawn.
    crate::docking::sync_visibility(app);
    let now = palettes(app);
    app.phone.sheet = next_sheet(app.phone.sheet, &app.phone.seen, &now);
    app.phone.seen = now;
}

/// Called after a docking command ran: an explicit open shows that palette even when it was
/// already in the layout; closing the shown palette closes the sheet.
pub fn after_dock_command(app: &mut CadApp, operation: Option<&str>, panel: Option<Panel>) {
    if !app.phone.active {
        return;
    }
    match (operation, panel) {
        (Some("open"), Some(panel)) if panel != Panel::Canvas => app.phone.sheet = Some(panel),
        (Some("close"), Some(panel)) if app.phone.sheet == Some(panel) => app.phone.sheet = None,
        _ => {}
    }
    app.phone.seen = palettes(app);
}

/// The drawing, with the "Panels" button at its bottom right (the view cube holds the top right,
/// the UCS icon the bottom left).
pub fn canvas(app: &mut CadApp, ui: &mut egui::Ui) {
    let area = ui.available_rect_before_wrap();
    crate::docking::body(app, ui, Panel::Canvas);
    // The open sheet has its own × button; the launcher would sit on top of it.
    if app.phone.sheet.is_some() {
        return;
    }
    let t = crate::theme::Tokens::get();
    egui::Area::new(egui::Id::new("cc_phone_panels"))
        .order(egui::Order::Foreground)
        .fixed_pos(egui::pos2(area.right() - 8.0, area.bottom() - 8.0))
        .pivot(egui::Align2::RIGHT_BOTTOM)
        .show(ui.ctx(), |ui| {
            egui::Frame::NONE.fill(t.panel).stroke(egui::Stroke::new(1.0, t.cmd_border)).corner_radius(6.0).show(ui, |ui| {
                let label = crate::tl!("Panels");
                let response = ui.add(egui::Button::new(label).min_size(egui::vec2(64.0, 36.0)).frame(false));
                egui::Popup::menu(&response).id(response.id.with("menu")).show(|ui| {
                    for panel in LAUNCHER {
                        let text = crate::i18n::t(panel.label());
                        if ui.add(egui::Button::new(text).min_size(egui::vec2(180.0, 36.0))).clicked() {
                            if let Err(error) = app.run("ui.dock", json!({"operation": "open", "panel": panel.id()})) {
                                app.set_status(error);
                            }
                            ui.close();
                        }
                    }
                });
            });
        });
}

/// Room left under the sheet for the command line and the status bar.
const SHEET_BOTTOM_GAP: f32 = 84.0;

/// The open palette as a sheet across the lower part of the screen, above the command line,
/// closed with its × button.
pub fn sheet(app: &mut CadApp, ctx: &egui::Context) {
    let Some(panel) = app.phone.sheet else { return };
    let screen = ctx.content_rect();
    let top = screen.top() + (screen.height() * 0.32).max(96.0);
    let rect = egui::Rect::from_min_max(egui::pos2(screen.left() + 6.0, top), egui::pos2(screen.right() - 6.0, screen.bottom() - SHEET_BOTTOM_GAP));
    if rect.height() < 120.0 || rect.width() < 160.0 {
        return;
    }
    let mut open = true;
    egui::Window::new(crate::i18n::t(panel.label()))
        .id(egui::Id::new("cc_phone_sheet"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .movable(false)
        .fixed_rect(rect)
        .show(ctx, |ui| {
            ui.set_min_size(ui.available_size());
            crate::docking::body(app, ui, panel);
        });
    if !open {
        app.phone.sheet = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enters_below_and_leaves_above_the_gap() {
        assert!(next_active(false, 390.0));
        assert!(next_active(false, 699.0));
        assert!(!next_active(false, 700.0));
        assert!(!next_active(false, 1440.0));
        // Inside the gap the previous layout stays: no flicker while a window is dragged across.
        assert!(next_active(true, 720.0));
        assert!(!next_active(false, 720.0));
        assert!(next_active(true, 760.0));
        assert!(!next_active(true, 761.0));
    }

    #[test]
    fn unknown_width_keeps_the_layout() {
        assert!(next_active(true, 0.0));
        assert!(!next_active(false, f32::NAN));
        assert!(next_active(true, f32::INFINITY));
    }

    #[test]
    fn the_phone_status_bar_keeps_the_drafting_toggles() {
        for command in ["grid", "snap", "ortho", "polar", "osnap"] {
            assert!(status_primary(command), "{command}");
        }
        for command in ["isodraft", "lwdisplay", "transparencydisplay", "qpmode", "annovisible.toggle", "ui.workspace.select", "ui.dialog.dsettings"]
        {
            assert!(!status_primary(command), "{command}");
        }
        // The kept toggles, "…" and the AI button leave a 360-point screen room for the Model tab and "+".
        let buttons = STATUS_PRIMARY.len() + 2;
        assert!(8.0 + buttons as f32 * (22.0 + 4.0) <= 360.0 - 100.0);
    }

    #[test]
    fn a_newly_opened_palette_becomes_the_sheet() {
        let before = [Panel::Layers, Panel::Properties];
        assert_eq!(next_sheet(None, &before, &before), None);
        assert_eq!(next_sheet(None, &before, &[Panel::Layers, Panel::Properties, Panel::History]), Some(Panel::History));
        assert_eq!(next_sheet(Some(Panel::Layers), &before, &before), Some(Panel::Layers));
        // Closed by a command: the sheet goes too.
        assert_eq!(next_sheet(Some(Panel::History), &[Panel::History], &[]), None);
        assert_eq!(next_sheet(None, &[], &[Panel::Canvas]), None);
    }
}
