//! The app-drawn window frame of a host that opens its main window without the system's
//! decorations (UbotCAD on Windows): the title row is the window's only title bar ("One App
//! Identity / One Header"), so it carries the caption buttons, moves the window and, without a
//! system border, the window's outer edge resizes it.
//!
//! The host turns it on with [`State::enabled`] after creating the window undecorated; everything
//! here is a no-op otherwise (the browser build, macOS's integrated title bar, the native-title-bar
//! fallback).

use egui::viewport::ResizeDirection;
use egui::{Color32, CursorIcon, Id, LayerId, Order, Pos2, Rect, Sense, Stroke, Vec2, ViewportCommand, pos2, vec2};

use crate::CadApp;
use crate::theme::Tokens;

/// Width of one caption button (Windows' own buttons are 46 px wide).
pub(crate) const CAPTION_BUTTON_WIDTH: f32 = 46.0;
/// How far in from an edge a press resizes the window.
pub(crate) const EDGE: f32 = 6.0;
/// How far along an edge from a corner a press resizes both ways.
pub(crate) const CORNER: f32 = 12.0;
/// Windows' close-button hover red.
const CLOSE_HOVER: Color32 = Color32::from_rgb(0xc4, 0x2b, 0x1c);

#[derive(Default)]
pub struct State {
    /// The host opened the window without system decorations and the app draws them.
    pub enabled: bool,
    /// A press on the window's edge, turned into a system resize by [`logic`].
    pending_resize: Option<ResizeDirection>,
}

/// Which edge or corner `pos` resizes in a window `size` big (top-left at the origin), or `None`
/// away from the edges. `edge` is the depth of the band along each side, `corner` how far from a
/// corner along a side it still counts as the corner.
pub fn resize_zone(size: Vec2, pos: Pos2, edge: f32, corner: f32) -> Option<ResizeDirection> {
    if !(size.x > 0.0 && size.y > 0.0 && pos.x.is_finite() && pos.y.is_finite()) {
        return None;
    }
    if pos.x < 0.0 || pos.y < 0.0 || pos.x > size.x || pos.y > size.y {
        return None;
    }
    let (left, right) = (pos.x < edge, pos.x >= size.x - edge);
    let (top, bottom) = (pos.y < edge, pos.y >= size.y - edge);
    if !(left || right || top || bottom) {
        return None;
    }
    // Near a corner along either side counts as the corner, so the corner target is bigger than
    // the edge band's depth.
    let near_left = pos.x < corner;
    let near_right = pos.x >= size.x - corner;
    let near_top = pos.y < corner;
    let near_bottom = pos.y >= size.y - corner;
    Some(match () {
        _ if (top && near_left) || (left && near_top) => ResizeDirection::NorthWest,
        _ if (top && near_right) || (right && near_top) => ResizeDirection::NorthEast,
        _ if (bottom && near_left) || (left && near_bottom) => ResizeDirection::SouthWest,
        _ if (bottom && near_right) || (right && near_bottom) => ResizeDirection::SouthEast,
        _ if top => ResizeDirection::North,
        _ if bottom => ResizeDirection::South,
        _ if left => ResizeDirection::West,
        _ => ResizeDirection::East,
    })
}

fn cursor(direction: ResizeDirection) -> CursorIcon {
    match direction {
        ResizeDirection::North => CursorIcon::ResizeNorth,
        ResizeDirection::South => CursorIcon::ResizeSouth,
        ResizeDirection::East => CursorIcon::ResizeEast,
        ResizeDirection::West => CursorIcon::ResizeWest,
        ResizeDirection::NorthEast => CursorIcon::ResizeNorthEast,
        ResizeDirection::SouthEast => CursorIcon::ResizeSouthEast,
        ResizeDirection::NorthWest => CursorIcon::ResizeNorthWest,
        ResizeDirection::SouthWest => CursorIcon::ResizeSouthWest,
    }
}

/// Whether the window has an edge to drag: neither maximized nor full screen.
fn resizable(info: &egui::ViewportInfo) -> bool {
    !info.maximized.unwrap_or(false) && !info.fullscreen.unwrap_or(false)
}

/// Before egui sees the input: a primary press on the window's edge becomes a system resize and
/// never reaches the widget under it (the scroll bar or panel splitter there). Only the main
/// window: eframe runs this hook for the app's other windows too, which keep their own frames.
pub(crate) fn input_hook(app: &mut CadApp, raw: &mut egui::RawInput) {
    if !app.window_frame.enabled || raw.viewport_id != egui::ViewportId::ROOT || !resizable(raw.viewport()) {
        return;
    }
    let Some(screen) = raw.screen_rect else { return };
    let mut zone = None;
    raw.events.retain(|event| match event {
        egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, .. } => {
            match resize_zone(screen.size(), (*pos - screen.min).to_pos2(), EDGE, CORNER) {
                Some(direction) => {
                    zone = Some(direction);
                    false
                }
                None => true,
            }
        }
        _ => true,
    });
    if zone.is_some() {
        app.window_frame.pending_resize = zone;
    }
}

/// Hands a press on the edge to the system, which resizes the window until the button is released.
pub(crate) fn logic(app: &mut CadApp, ctx: &egui::Context) {
    if let Some(direction) = app.window_frame.pending_resize.take() {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
    }
}

/// After the window is laid out: the resize cursor on its edge and the 1 px outline that stands in
/// for the system border.
pub(crate) fn overlay(app: &CadApp, ctx: &egui::Context) {
    if !app.window_frame.enabled || !ctx.input(|i| resizable(i.viewport())) {
        return;
    }
    let screen = ctx.content_rect();
    let (hover, down) = ctx.input(|i| (i.pointer.hover_pos(), i.pointer.any_down()));
    if !down
        && let Some(pos) = hover
        && let Some(direction) = resize_zone(screen.size(), (pos - screen.min).to_pos2(), EDGE, CORNER)
    {
        ctx.set_cursor_icon(cursor(direction));
    }
    // Lighter than the chrome in the dark theme and darker in the light one, so the window's edge
    // reads against both the desktop and the window's own panels.
    let painter = ctx.layer_painter(LayerId::new(Order::Debug, Id::new("cc_window_outline")));
    let ppp = ctx.pixels_per_point();
    let half = 0.5 / ppp;
    painter.rect_stroke(screen.shrink(half), 0.0, Stroke::new(1.0 / ppp, Tokens::get().cmd_border), egui::StrokeKind::Middle);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Caption {
    Minimize,
    Maximize,
    Restore,
    Close,
}

/// Paints one caption glyph, 10 px across, centred on `c`, with pixel-sharp 1 px lines.
fn glyph(painter: &egui::Painter, c: Pos2, kind: Caption, color: Color32) {
    let ppp = painter.pixels_per_point();
    let px = 1.0 / ppp;
    let stroke = Stroke::new(px, color);
    // Snap to the pixel grid so the lines stay one device pixel wide.
    let snap = |v: f32| (v * ppp).round() / ppp + px / 2.0;
    let half = (5.0 * ppp).round() / ppp;
    let (cx, cy) = (snap(c.x), snap(c.y));
    match kind {
        Caption::Minimize => {
            painter.line_segment([pos2(cx - half, cy), pos2(cx + half, cy)], stroke);
        }
        Caption::Maximize => {
            let r = Rect::from_min_max(pos2(cx - half, cy - half), pos2(cx + half, cy + half));
            painter.rect_stroke(r, 0.0, stroke, egui::StrokeKind::Middle);
        }
        Caption::Restore => {
            let step = (2.0 * ppp).round() / ppp;
            let front = Rect::from_min_max(pos2(cx - half, cy - half + step), pos2(cx + half - step, cy + half));
            painter.rect_stroke(front, 0.0, stroke, egui::StrokeKind::Middle);
            // The window behind: only its top and right edges show.
            let (l, t, r, b) = (cx - half + step, cy - half, cx + half, cy + half - step);
            painter.line_segment([pos2(l, front.top()), pos2(l, t)], stroke);
            painter.line_segment([pos2(l, t), pos2(r, t)], stroke);
            painter.line_segment([pos2(r, t), pos2(r, b)], stroke);
            painter.line_segment([pos2(r, b), pos2(front.right(), b)], stroke);
        }
        Caption::Close => {
            painter.line_segment([pos2(cx - half, cy - half), pos2(cx + half, cy + half)], stroke);
            painter.line_segment([pos2(cx - half, cy + half), pos2(cx + half, cy - half)], stroke);
        }
    }
}

/// Minimize, Maximize/Restore Down and Close at the right end of the title row `row`; returns the
/// left edge they leave free (the row's right edge when the window has system decorations).
pub(crate) fn caption_buttons(app: &mut CadApp, ui: &mut egui::Ui, row: Rect) -> f32 {
    if !app.window_frame.enabled {
        return row.right();
    }
    let t = Tokens::get();
    let ctx = ui.ctx().clone();
    let (maximized, fullscreen) = ctx.input(|i| (i.viewport().maximized.unwrap_or(false), i.viewport().fullscreen.unwrap_or(false)));
    let expanded = maximized || fullscreen;
    let buttons = [
        (Caption::Minimize, crate::tl!("Minimize"), "Minimize"),
        if expanded {
            (Caption::Restore, crate::tl!("Restore Down"), "Restore Down")
        } else {
            (Caption::Maximize, crate::tl!("Maximize"), "Maximize")
        },
        (Caption::Close, crate::tl!("Close"), "Close"),
    ];
    let mut left = row.right() - CAPTION_BUTTON_WIDTH * buttons.len() as f32;
    let free = left;
    for (kind, tip, source) in buttons {
        let r = Rect::from_min_size(pos2(left, row.top()), vec2(CAPTION_BUTTON_WIDTH, row.height()));
        left += CAPTION_BUTTON_WIDTH;
        let resp = ui.interact(r, ui.id().with(("cc_caption", source)), Sense::click());
        crate::icons::describe_control(ui, &resp, source, None, false);
        let hot = resp.hovered() || resp.has_focus();
        let (fill, ink) = match kind {
            Caption::Close if hot => (if resp.is_pointer_button_down_on() { CLOSE_HOVER.gamma_multiply(0.85) } else { CLOSE_HOVER }, Color32::WHITE),
            _ if resp.is_pointer_button_down_on() => (t.control_hover, t.text),
            _ if hot => (t.control_hover.gamma_multiply(0.6), t.text),
            _ => (Color32::TRANSPARENT, t.text),
        };
        if fill != Color32::TRANSPARENT {
            ui.painter().rect_filled(r, 0.0, fill);
        }
        glyph(ui.painter(), r.center(), kind, ink);
        if resp.on_hover_text(tip).clicked() {
            match kind {
                Caption::Minimize => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
                Caption::Maximize => ctx.send_viewport_cmd(ViewportCommand::Maximized(true)),
                Caption::Restore if fullscreen => {
                    let _ = crate::fullscreen::toggle(app, &ctx, true);
                }
                Caption::Restore => ctx.send_viewport_cmd(ViewportCommand::Maximized(false)),
                // The same request as the system's close button: `close_requested` reaches
                // [`CadApp::logic`], which asks about unsaved drawings first.
                Caption::Close => ctx.send_viewport_cmd(ViewportCommand::Close),
            }
        }
    }
    free
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Vec2 = vec2(1000.0, 600.0);

    fn zone(x: f32, y: f32) -> Option<ResizeDirection> {
        resize_zone(SIZE, pos2(x, y), EDGE, CORNER)
    }

    #[test]
    fn inside_the_window_is_not_an_edge() {
        assert_eq!(zone(500.0, 300.0), None);
        assert_eq!(zone(EDGE, 300.0), None);
        assert_eq!(zone(500.0, EDGE), None);
        assert_eq!(zone(SIZE.x - EDGE - 0.5, 300.0), None);
        assert_eq!(zone(500.0, SIZE.y - EDGE - 0.5), None);
    }

    #[test]
    fn edges_resize_their_own_side() {
        assert_eq!(zone(0.0, 300.0), Some(ResizeDirection::West));
        assert_eq!(zone(EDGE - 0.5, 300.0), Some(ResizeDirection::West));
        assert_eq!(zone(SIZE.x - 1.0, 300.0), Some(ResizeDirection::East));
        assert_eq!(zone(500.0, 0.0), Some(ResizeDirection::North));
        assert_eq!(zone(500.0, SIZE.y - 1.0), Some(ResizeDirection::South));
    }

    #[test]
    fn corners_reach_further_along_the_edges() {
        assert_eq!(zone(0.0, 0.0), Some(ResizeDirection::NorthWest));
        assert_eq!(zone(CORNER - 1.0, 1.0), Some(ResizeDirection::NorthWest));
        assert_eq!(zone(1.0, CORNER - 1.0), Some(ResizeDirection::NorthWest));
        assert_eq!(zone(SIZE.x - 1.0, 0.0), Some(ResizeDirection::NorthEast));
        assert_eq!(zone(SIZE.x - CORNER + 1.0, 1.0), Some(ResizeDirection::NorthEast));
        assert_eq!(zone(0.0, SIZE.y - 1.0), Some(ResizeDirection::SouthWest));
        assert_eq!(zone(SIZE.x - 1.0, SIZE.y - CORNER + 1.0), Some(ResizeDirection::SouthEast));
        // Past the corner reach the edge resizes one way only.
        assert_eq!(zone(CORNER + 1.0, 1.0), Some(ResizeDirection::North));
        assert_eq!(zone(1.0, CORNER + 1.0), Some(ResizeDirection::West));
        // A corner's reach is along an edge, not into the window.
        assert_eq!(zone(CORNER - 1.0, CORNER - 1.0), None);
    }

    #[test]
    fn outside_or_degenerate_input_is_not_an_edge() {
        assert_eq!(zone(-1.0, 300.0), None);
        assert_eq!(zone(500.0, SIZE.y + 1.0), None);
        assert_eq!(zone(f32::NAN, 0.0), None);
        assert_eq!(resize_zone(Vec2::ZERO, pos2(0.0, 0.0), EDGE, CORNER), None);
        assert_eq!(resize_zone(vec2(f32::NAN, 10.0), pos2(0.0, 0.0), EDGE, CORNER), None);
    }

    #[test]
    fn edge_presses_become_a_resize_and_never_reach_the_widgets() {
        let mut app = CadApp::new(cadcraft_engine::Session::empty(), crate::Services::default());
        let press =
            |pos| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::default() };
        let raw = |events| egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)), events, ..Default::default() };
        // Off: the press stays.
        let mut input = raw(vec![press(pos2(0.0, 300.0))]);
        input_hook(&mut app, &mut input);
        assert_eq!(input.events.len(), 1);
        app.window_frame.enabled = true;
        let mut input = raw(vec![press(pos2(0.0, 300.0)), press(pos2(500.0, 300.0))]);
        input_hook(&mut app, &mut input);
        assert_eq!(input.events, vec![press(pos2(500.0, 300.0))]);
        assert_eq!(app.window_frame.pending_resize, Some(ResizeDirection::West));
        // Another window of the app: its own frame.
        let mut input = raw(vec![press(pos2(0.0, 300.0))]);
        input.viewport_id = egui::ViewportId::from_hash_of("other");
        input_hook(&mut app, &mut input);
        assert_eq!(input.events.len(), 1);
        // Maximized: no edge to drag.
        app.window_frame.pending_resize = None;
        let mut input = raw(vec![press(pos2(0.0, 300.0))]);
        input.viewports.insert(input.viewport_id, egui::ViewportInfo { maximized: Some(true), ..Default::default() });
        input_hook(&mut app, &mut input);
        assert_eq!(input.events.len(), 1);
        assert_eq!(app.window_frame.pending_resize, None);
    }
}
