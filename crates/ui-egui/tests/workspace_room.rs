//! Room for the drawing: Ctrl+1 hides and shows the Properties palette, Ctrl+Shift+H all the
//! palettes, each saying which key brings them back; colours show as swatches in the palette;
//! the bar between Layers and Properties drags Layers closed and open again.

use cadcraft_engine::Session;
use cadcraft_ui_egui::docking::{Panel, showing};
use cadcraft_ui_egui::{CadApp, Services, menus};
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::json;

fn app() -> CadApp {
    CadApp::new(Session::new(), Services::default())
}

fn status(app: &CadApp) -> String {
    app.status.as_ref().map(|s| s.0.clone()).unwrap_or_default()
}

#[test]
fn ctrl_1_hides_the_properties_palette_and_shows_it_again() {
    let mut app = app();
    app.run("ui.panel.properties", json!({})).unwrap();
    assert!(showing(&app.ui.docking.layout, Panel::Properties));
    assert_eq!(cadcraft_ui_egui::shortcuts::defaults().get("ui.panel.properties").map(String::as_str), Some("Ctrl+1"));
    menus::activate(&mut app, "ui.panel.properties");
    assert!(!app.ui.docking.layout.contains(&Panel::Properties));
    assert!(status(&app).contains("Ctrl+1"), "{}", status(&app));
    menus::activate(&mut app, "ui.panel.properties");
    assert!(showing(&app.ui.docking.layout, Panel::Properties));
    // JSON calls only open it.
    app.run("ui.panel.properties", json!({})).unwrap();
    assert!(showing(&app.ui.docking.layout, Panel::Properties));
}

#[test]
fn ctrl_1_brings_forward_a_properties_tab_behind_another() {
    let mut app = app();
    app.run("ui.panel.properties", json!({})).unwrap();
    app.run("ui.dock", json!({"operation":"float","panel":"layers","rect":[400,250,300,350]})).unwrap();
    app.run("ui.dock", json!({"operation":"move","panel":"properties","target":"layers","zone":"center"})).unwrap();
    app.run("ui.dock", json!({"operation":"activate","panel":"layers"})).unwrap();
    assert!(!showing(&app.ui.docking.layout, Panel::Properties));
    menus::activate(&mut app, "ui.panel.properties");
    assert!(showing(&app.ui.docking.layout, Panel::Properties), "shown, not closed");
}

#[test]
fn ctrl_shift_h_hides_every_palette_and_says_how_to_get_them_back() {
    let mut app = app();
    assert_eq!(cadcraft_ui_egui::shortcuts::defaults().get("ui.toggle.palettes").map(String::as_str), Some("Ctrl+Shift+H"));
    assert!(app.ui.show_palettes);
    menus::activate(&mut app, "ui.toggle.palettes");
    assert!(!app.ui.show_palettes);
    assert!(status(&app).contains("Ctrl+Shift+H"), "{}", status(&app));
    menus::activate(&mut app, "ui.toggle.palettes");
    assert!(app.ui.show_palettes);
}

#[test]
fn the_properties_palette_shows_the_current_colour_as_a_swatch_with_the_full_palette() {
    let mut app = app();
    app.run("layer", json!({ "name": "TUONG", "color": 34 })).unwrap();
    app.run("color", json!({ "color": 34 })).unwrap();
    app.run("ui.panel.properties", json!({})).unwrap();
    let mut h = Harness::builder().with_size(vec2(1366.0, 768.0)).build_ui_state(
        |ui, app: &mut CadApp| {
            app.logic(&ui.ctx().clone());
            app.ui(ui);
        },
        app,
    );
    h.run_steps(5);
    assert!(h.query_by_label("■ Color 34").is_none(), "no text square in place of the colour");
    h.get_by_label("Color 34").click();
    h.run_steps(3);
    // The colour palette opens on it, ByLayer and ByBlock included.
    assert!(h.query_by_label("Index Color").is_some());
    // The palette's own ByLayer button (the Linetype row also says ByLayer).
    h.get_all_by_role_and_label(egui::accesskit::Role::Button, "ByLayer").last().unwrap().click();
    h.run_steps(3);
    assert_eq!(h.state().session.doc().unwrap().header.i64("CECOLOR", 0), 256);
}

fn layers_entry(app: &CadApp) -> (bool, Option<f32>) {
    let mut todo: Vec<&craft_ui::docking::Node<Panel>> = app.ui.docking.layout.root.iter().collect();
    while let Some(node) = todo.pop() {
        match node {
            craft_ui::docking::Node::Split { first, second, .. } => {
                todo.push(first);
                todo.push(second);
            }
            craft_ui::docking::Node::Stack { entries } => {
                if let Some(e) = entries.iter().find(|e| e.panel == Panel::Layers) {
                    return (e.open, e.height);
                }
            }
            craft_ui::docking::Node::Tabs { .. } => {}
        }
    }
    panic!("Layers is not in a stack")
}

#[test]
fn dragging_the_bar_up_closes_the_layers_section_and_dragging_it_down_opens_it_again() {
    let mut h = Harness::builder().with_size(vec2(1366.0, 768.0)).build_ui_state(
        |ui, app: &mut CadApp| {
            app.logic(&ui.ctx().clone());
            app.ui(ui);
        },
        app(),
    );
    h.run_steps(5);
    let id = egui::Id::new("cadcraft-stack-divider").with(Panel::Layers);
    let bar = h.ctx.read_response(id).expect("the bar between Layers and Properties").rect.center();
    let pointer = |h: &mut Harness<CadApp>, pos: egui::Pos2| h.event(egui::Event::PointerMoved(pos));
    let button = |h: &mut Harness<CadApp>, pos: egui::Pos2, pressed: bool| {
        h.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE })
    };
    pointer(&mut h, bar);
    h.run_steps(2);
    button(&mut h, bar, true);
    h.run_steps(1);
    // Smaller by the distance moved, and the bar follows the pointer.
    for step in 1..=4 {
        pointer(&mut h, bar - vec2(0.0, 10.0 * step as f32));
        h.run_steps(1);
    }
    h.run_steps(2);
    let moved = h.ctx.read_response(id).unwrap().rect.center();
    assert!((moved.y - (bar.y - 40.0)).abs() < 2.0, "bar at {moved:?}, pointer at {}", bar.y - 40.0);
    assert!(layers_entry(h.state()).0);
    // Far above its smallest height: Layers closes to its title bar.
    pointer(&mut h, egui::pos2(bar.x, 5.0));
    h.run_steps(3);
    assert!(!layers_entry(h.state()).0, "closed");
    assert!(showing(&h.state().ui.docking.layout, Panel::Properties));
    // Back down where it started: open again at the pointer.
    pointer(&mut h, bar);
    h.run_steps(3);
    assert!(layers_entry(h.state()).0, "open again");
    let back = h.ctx.read_response(id).unwrap().rect.center();
    assert!((back.y - bar.y).abs() < 2.0, "bar at {back:?}, started at {bar:?}");
    button(&mut h, bar, false);
    h.run_steps(2);
    assert!(!cadcraft_ui_egui::dock_stack::dragging(&h.ctx));
    // A closed section's bar still drags it open.
    h.state_mut().run("ui.dock", json!({"operation":"setStackOpen","panel":"layers","open":false})).unwrap();
    h.run_steps(3);
    let closed = h.ctx.read_response(id).expect("bar under the closed Layers title").rect.center();
    pointer(&mut h, closed);
    h.run_steps(2);
    button(&mut h, closed, true);
    h.run_steps(1);
    for step in 1..=6 {
        pointer(&mut h, closed + vec2(0.0, 40.0 * step as f32));
        h.run_steps(1);
    }
    button(&mut h, closed + vec2(0.0, 240.0), false);
    h.run_steps(2);
    let (open, height) = layers_entry(h.state());
    assert!(open);
    assert!(height.is_some_and(|h| (h - 240.0).abs() < 3.0), "{height:?}");
}
