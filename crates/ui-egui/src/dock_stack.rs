//! The bar between two sections of a docked stack (Layers over Properties): a wide grab zone
//! that follows the pointer, not the sum of frame deltas, so the bar stays under the pointer
//! after it meets a limit. Dragged above the upper section's smallest height, the section snaps
//! closed to its title bar; dragged down again, it opens at the pointer.

use craft_ui::docking::{Action, Layout, Node, StackEntry};

use crate::docking::{MIN_PANE, Panel, panel_limits};

/// Grab zone above and below the bar, in points.
pub const GRAB: f32 = 5.0;

/// A drag in progress, measured when it started.
#[derive(Clone, Debug)]
struct Drag {
    upper: Panel,
    /// Top of the upper section's body (its title bar's bottom).
    base: f32,
    /// Body height the two sections share.
    pool: f32,
    /// Pointer distance from the bar.
    offset: f32,
    /// Body heights of the stack's other open sections.
    others: Vec<(Panel, f32)>,
}

fn drag_id() -> egui::Id {
    egui::Id::new("cadcraft-stack-divider-drag")
}

/// Whether a bar is being dragged: the renderer's own stack resizes are dropped meanwhile.
pub fn dragging(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<Drag>(drag_id()).is_some())
}

/// Shows the bars over the rendered layout (`bodies`: each open section's body rect, `header`:
/// the title bar height) and returns the layout changes a drag asks for.
pub fn show(ui: &mut egui::Ui, layout: &Layout<Panel>, bodies: &[(Panel, egui::Rect)], header: f32, accent: egui::Color32) -> Vec<Action<Panel>> {
    let body = |panel: Panel| bodies.iter().find(|(p, _)| *p == panel).map(|(_, rect)| *rect);
    let mut actions = Vec::new();
    let mut active = false;
    for entries in stacks(layout) {
        for pair in entries.windows(2) {
            let [upper, lower] = pair else { continue };
            // Only a shown lower section has a known place; the bar is its title bar's top.
            let Some(lower_body) = body(lower.panel).filter(|_| lower.open) else { continue };
            let upper_body = body(upper.panel).filter(|_| upper.open);
            if upper.open && upper_body.is_none() {
                continue;
            }
            let bar = upper_body.map_or(lower_body.top() - header, |rect| rect.bottom());
            // A point short of each end of the renderer's own bar: egui gives a drag to a small handle
            // lying wholly inside a larger one, so the larger zone must not contain it.
            let band = egui::Rect::from_x_y_ranges(lower_body.x_range().shrink(1.0), bar - GRAB..=bar + GRAB);
            if !band.is_finite() || band.width() <= 0.0 {
                continue;
            }
            let id = egui::Id::new("cadcraft-stack-divider").with(upper.panel);
            let response = ui.interact(band, id, egui::Sense::drag());
            if response.hovered() || response.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
                let line = egui::Rect::from_x_y_ranges(lower_body.x_range(), bar - 1.0..=bar + 1.0);
                ui.painter().rect_filled(line, 0.0, accent);
            }
            let Some(pointer) = response.interact_pointer_pos() else { continue };
            if response.drag_started() {
                let others = entries
                    .iter()
                    .filter(|e| e.open && e.panel != upper.panel && e.panel != lower.panel)
                    .filter_map(|e| body(e.panel).map(|rect| (e.panel, rect.height())))
                    .collect();
                let drag = Drag {
                    upper: upper.panel,
                    base: upper_body.map_or(bar, |rect| rect.top()),
                    pool: upper_body.map_or(0.0, |rect| rect.height()) + lower_body.height(),
                    // From where the button went down: the drag starts a few points later.
                    offset: ui.input(|i| i.pointer.press_origin()).unwrap_or(pointer).y - bar,
                    others,
                };
                ui.ctx().data_mut(|d| d.insert_temp(drag_id(), drag));
            }
            if !response.dragged() {
                continue;
            }
            let Some(drag) = ui.ctx().data(|d| d.get_temp::<Drag>(drag_id())).filter(|d| d.upper == upper.panel) else { continue };
            active = true;
            let current = upper_body.map(|rect| rect.height());
            actions.extend(resize(entries, upper.panel, lower.panel, &drag, pointer.y - drag.offset - drag.base, current));
        }
    }
    if !active {
        ui.ctx().data_mut(|d| d.remove::<Drag>(drag_id()));
    }
    // Changes apply after this frame: draw the next one now, not at the next pointer event.
    if !actions.is_empty() {
        ui.ctx().request_repaint();
    }
    actions
}

/// What dragging the bar to give the upper body `wanted` points asks for; nothing when the
/// layout already shows it (`current`: the upper body's height, `None` when closed).
fn resize(entries: &[StackEntry<Panel>], upper: Panel, lower: Panel, drag: &Drag, wanted: f32, current: Option<f32>) -> Vec<Action<Panel>> {
    let min = |panel: Panel| panel_limits(&panel).min.y.max(MIN_PANE);
    let (min_upper, min_lower) = (min(upper), min(lower));
    // Past half the smallest height the section closes to its title bar.
    if wanted < min_upper * 0.5 {
        return if current.is_some() { vec![Action::SetStackOpen { panel: upper, open: false }] } else { Vec::new() };
    }
    let most = drag.pool - min_lower;
    if most < min_upper {
        return Vec::new();
    }
    let height = wanted.clamp(min_upper, most);
    if current.is_some_and(|now| (now - height).abs() < 0.5) {
        return Vec::new();
    }
    let mut actions = Vec::new();
    if current.is_none() {
        actions.push(Action::SetStackOpen { panel: upper, open: true });
    }
    // Every open section in points, so the shares add up to what the stack shows.
    for entry in entries {
        let points = if entry.panel == upper {
            Some(height)
        } else if entry.panel == lower {
            Some(drag.pool - height)
        } else {
            drag.others.iter().find(|(p, _)| *p == entry.panel).map(|(_, h)| *h)
        };
        if let Some(points) = points {
            actions.push(Action::ResizeStack { panel: entry.panel, height: Some(points.max(1.0)) });
        }
    }
    actions
}

fn stacks(layout: &Layout<Panel>) -> Vec<&[StackEntry<Panel>]> {
    let mut out = Vec::new();
    let mut todo: Vec<&Node<Panel>> = layout.root.iter().collect();
    while let Some(node) = todo.pop() {
        match node {
            Node::Split { first, second, .. } => {
                todo.push(first);
                todo.push(second);
            }
            Node::Stack { entries } => out.push(entries.as_slice()),
            Node::Tabs { .. } => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(open: bool) -> Vec<StackEntry<Panel>> {
        vec![StackEntry { panel: Panel::Layers, open, height: Some(280.0) }, StackEntry { panel: Panel::Properties, open: true, height: None }]
    }

    fn drag(pool: f32) -> Drag {
        Drag { upper: Panel::Layers, base: 0.0, pool, offset: 0.0, others: Vec::new() }
    }

    #[test]
    fn the_bar_resizes_both_sections_in_points_and_keeps_their_minimums() {
        let actions = resize(&entries(true), Panel::Layers, Panel::Properties, &drag(600.0), 250.0, Some(300.0));
        assert_eq!(
            actions,
            vec![
                Action::ResizeStack { panel: Panel::Layers, height: Some(250.0) },
                Action::ResizeStack { panel: Panel::Properties, height: Some(350.0) },
            ]
        );
        // Past the lower minimum the bar stops; the pointer is not lost (no delta to drift).
        let actions = resize(&entries(true), Panel::Layers, Panel::Properties, &drag(600.0), 590.0, Some(300.0));
        assert_eq!(actions.first(), Some(&Action::ResizeStack { panel: Panel::Layers, height: Some(500.0) }));
        // Already there: nothing to do.
        assert!(resize(&entries(true), Panel::Layers, Panel::Properties, &drag(600.0), 590.0, Some(500.0)).is_empty());
    }

    #[test]
    fn dragged_above_half_its_minimum_the_upper_section_closes_and_opens_again_below() {
        let close = resize(&entries(true), Panel::Layers, Panel::Properties, &drag(600.0), 30.0, Some(120.0));
        assert_eq!(close, vec![Action::SetStackOpen { panel: Panel::Layers, open: false }]);
        // Between half and the minimum it holds at the minimum.
        let hold = resize(&entries(true), Panel::Layers, Panel::Properties, &drag(600.0), 70.0, Some(120.0));
        assert_eq!(hold.first(), Some(&Action::ResizeStack { panel: Panel::Layers, height: Some(100.0) }));
        // Closed: nothing until the pointer comes back down, then it opens at the pointer.
        assert!(resize(&entries(false), Panel::Layers, Panel::Properties, &drag(600.0), 20.0, None).is_empty());
        let open = resize(&entries(false), Panel::Layers, Panel::Properties, &drag(600.0), 200.0, None);
        assert_eq!(
            open,
            vec![
                Action::SetStackOpen { panel: Panel::Layers, open: true },
                Action::ResizeStack { panel: Panel::Layers, height: Some(200.0) },
                Action::ResizeStack { panel: Panel::Properties, height: Some(400.0) },
            ]
        );
    }
}
