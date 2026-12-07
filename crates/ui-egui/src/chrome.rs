//! Window chrome: title and tool bar, file tabs, status bar and the Start page.

use egui::{Rect, Sense, Stroke, pos2, vec2};
use serde_json::json;

use crate::CadApp;
use crate::icons::{self, Icon};
use crate::quick_access::{QuickAccessRow, quick_access_row};
use crate::theme::Tokens;
use crate::wsprofile::schema::{Density, Dock};

pub mod annoscale;
pub mod title_bar;
pub mod window_frame;

pub(crate) const FILE_TABS_HEIGHT: f32 = 26.0;
pub(crate) const STATUS_BAR_HEIGHT: f32 = 26.0;

pub(crate) fn file_tabs_height(density: Density) -> f32 {
    match density {
        Density::Compact => 24.0,
        Density::Normal => FILE_TABS_HEIGHT,
        Density::Comfortable => 40.0,
    }
}

pub(crate) fn quick_access(app: &mut CadApp, ui: &mut egui::Ui, row: QuickAccessRow) {
    if crate::focus::hides(app, crate::focus::Chrome::QuickAccess) || quick_access_row(app) != row || app.ws.effective.layout.quick_access.is_empty()
    {
        return;
    }
    egui::Panel::top("cc_quick_access_row")
        .exact_size(if app.ws.effective.layout.density == Density::Comfortable { 40.0 } else { 28.0 })
        .frame(egui::Frame::NONE.fill(Tokens::get().chrome).inner_margin(egui::Margin::symmetric(6, 4)))
        .show(ui, |ui| {
            egui::ScrollArea::horizontal().id_salt("cc_quick_access_scroll").show(ui, |ui| {
                ui.horizontal(|ui| crate::quick_access::show(app, ui));
            });
        });
}

/// Height of the macOS integrated title row (#161). AppKit draws the traffic lights itself,
/// centred in the standard 28 pt title-bar band at the top of the window; moving them would take
/// AppKit calls (`unsafe`, which the workspace forbids). So the title row is that band, and what
/// it holds is centred on the same line as the lights.
const MAC_TITLE_BAR: f32 = 28.0;
/// The traffic lights as AppKit lays them out: button diameter, centre-to-centre pitch and the
/// first button's left edge (8–10 pt depending on the macOS version; the larger value keeps the
/// gap after them from shrinking).
const MAC_LIGHT: f32 = 12.0;
const MAC_LIGHT_PITCH: f32 = 20.0;
const MAC_LIGHTS_LEFT: f32 = 10.0;
/// Where title-row content may start to the right of the traffic lights: the end of the three
/// lights plus the same gap the lights keep from the top of the window.
const MAC_CONTENT_LEFT: f32 = MAC_LIGHTS_LEFT + 2.0 * MAC_LIGHT_PITCH + MAC_LIGHT + (MAC_TITLE_BAR - MAC_LIGHT) / 2.0;

/// Left edge of the window title in a title row starting at `left`, `width` wide: centred, but
/// never under the traffic lights (a long drawing name in a narrow window slides right instead).
fn title_left(left: f32, width: f32, text_w: f32) -> f32 {
    (left + (width - text_w) / 2.0).max(left + MAC_CONTENT_LEFT)
}

/// Title row (with the integrated macOS title bar), then the tool bars docked to the top edge.
pub fn title_and_toolbar(app: &mut CadApp, ui: &mut egui::Ui) {
    let t = Tokens::get();
    let ribbon_hidden = app.ws.effective.layout.ribbon.effective_mode() == crate::wsprofile::schema::RibbonMode::Hidden
        && !crate::ribbon::visible_tabs(app).is_empty();
    let integrated = app.integrated_titlebar;
    let title_height = if integrated {
        if app.ws.effective.layout.density == Density::Comfortable { 40.0 } else { MAC_TITLE_BAR }
    } else {
        title_bar::height(app.ws.effective.layout.density, ui.ctx().content_rect().height())
    };
    let qat_in_title = !crate::focus::hides(app, crate::focus::Chrome::QuickAccess)
        && quick_access_row(app) == QuickAccessRow::TitleBar
        && !app.ws.effective.layout.quick_access.is_empty();
    // Without system decorations the title row is the window's title bar, so it is always there.
    let frame = app.window_frame.enabled;
    if integrated || frame || ribbon_hidden || qat_in_title || title_bar::menu_bar_hidden(app, ui.ctx()) || crate::account::enabled(app) {
        egui::Panel::top("cc_title_toolbar").exact_size(title_height).show_separator_line(false).frame(egui::Frame::NONE.fill(t.title_bar)).show(
            ui,
            |ui| {
                let r = ui.max_rect();
                // Caption buttons (an undecorated window) at the far right, the app's own buttons before them.
                let captions = window_frame::caption_buttons(app, ui, r);
                let buttons_row = Rect::from_min_max(r.min, pos2(captions.max(r.left()), r.bottom()));
                let mut title_right = if integrated { r.right() } else { title_bar::trailing(app, ui, buttons_row) };
                if integrated && crate::account::enabled(app) {
                    let mut account = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::right_to_left(egui::Align::Center)));
                    crate::account::toolbar_button(app, &mut account);
                    title_right = account.min_rect().left() - 8.0;
                }
                if ribbon_hidden {
                    let restore_rect = Rect::from_min_max(r.min, pos2(title_right.max(r.left()), r.bottom()));
                    let mut restore =
                        ui.new_child(egui::UiBuilder::new().max_rect(restore_rect).layout(egui::Layout::right_to_left(egui::Align::Center)));
                    let button = restore.button(crate::tl!("Show ribbon"));
                    title_right = button.rect.left() - 8.0;
                    if button.clicked()
                        && let Err(error) = app.run("ui.ribbon.mode", json!({"mode": "expanded"}))
                    {
                        app.set_status(error);
                    }
                }
                // Outside the macOS title bar the product mark already names the app.
                let product = if integrated { "UbotCAD      " } else { "" };
                let title = match app.session.state() {
                    Ok(st) if !app.ui.start_tab => format!("{product}{}{}", st.title, if st.title.contains('.') { "" } else { ".dwg" }),
                    _ => format!("{product}{}", crate::tl!("Start")),
                };
                // Centred on the traffic lights' centre line (the row's middle): with the system font
                // the capitals' middle is the text box's middle, so no optical nudge.
                let galley = ui.painter().layout_no_wrap(title, egui::FontId::proportional(13.0), t.text_dim);
                let title_width = galley.size().x;
                // Allow dragging the window by the title row.
                let tr = Rect::from_min_size(r.min, vec2((title_right - r.left()).max(0.0), title_height));
                let resp = ui.interact(tr, ui.id().with("titledrag"), Sense::CLICK | Sense::DRAG);
                if resp.drag_started() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                if resp.double_clicked() {
                    let max = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
                }
                let lead = if integrated { MAC_CONTENT_LEFT } else { title_bar::brand(ui, r, r.left() + 10.0) - r.left() + 16.0 };
                let mut content_left = r.left() + lead;
                if qat_in_title {
                    let inner =
                        egui::ScrollArea::horizontal().id_salt("cc_title_quick_access").max_width((title_right - r.left()).max(1.0)).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.add_space(lead);
                                crate::quick_access::show(app, ui);
                            })
                        });
                    content_left = inner.inner.response.rect.right() + 8.0;
                }
                let x = if integrated { title_left(r.left(), r.width(), title_width) } else { r.left() + (r.width() - title_width) / 2.0 }
                    .max(content_left);
                if x + title_width <= title_right {
                    ui.painter().galley(pos2(x, r.top() + (title_height - galley.size().y) / 2.0), galley, t.text_dim);
                }
            },
        );
    }
    crate::toolbars::show_docked(ui, app, Dock::Top);
}

/// File tabs: switcher, "+", Start, open drawings.
pub fn file_tabs(app: &mut CadApp, ui: &mut egui::Ui) {
    let t = Tokens::get();
    let density = app.ws.effective.layout.density;
    let comfortable = density == Density::Comfortable;
    let target = if comfortable { 32.0 } else { 18.0 };
    let height = file_tabs_height(density);
    egui::Panel::top("cc_file_tabs").exact_size(height).frame(egui::Frame::NONE.fill(t.chrome_dark)).show(ui, |ui| {
        let r = ui.max_rect();
        let mut x = r.left() + 4.0;
        let ib = Rect::from_min_size(pos2(x, r.top() + 4.0), vec2(target, target));
        icons::paint(ui.painter(), ib.shrink(1.0), Icon::Switcher, false);
        x += target + 6.0;
        let plus = Rect::from_min_size(pos2(x, r.top() + 4.0), vec2(target, target));
        let presp = ui.interact(plus, ui.id().with("tab+"), Sense::click());
        icons::paint(ui.painter(), plus.shrink(2.0), Icon::Plus, false);
        icons::describe_control(ui, &presp, "New Drawing", None, false);
        if presp.on_hover_text(crate::tl!("New Drawing")).clicked() {
            app.start("new");
            app.ui.start_tab = false;
        }
        x += target + 6.0;
        // `label` is the drawing's name; `dirty` adds the unsaved-changes mark, kept visible when a
        // long name is cut short.
        let mut tab =
            |ui: &mut egui::Ui, label: &str, dirty: bool, active: bool, closable: bool, w: f32, id: egui::Id| -> (bool, bool, egui::Response) {
                let tr = Rect::from_min_size(pos2(x, r.top()), vec2(w, r.height()));
                let resp = ui.interact(tr, id, Sense::click());
                ui.painter().rect_filled(
                    tr,
                    0.0,
                    if active {
                        t.tab_active
                    } else if resp.hovered() {
                        t.chrome
                    } else {
                        t.chrome_dark
                    },
                );
                // The name ends in "…" when it doesn't fit before the close button (#513).
                let color = if active { t.text } else { t.text_dim };
                let mark = if dirty { "*" } else { "" };
                let text_w = (w - 8.0 - if closable { if comfortable { 44.0 } else { 24.0 } } else { 8.0 }).max(0.0);
                let mark_w = ui.painter().layout_no_wrap(mark.to_string(), crate::theme::body(), color).size().x;
                let (galley, cut) = elided(ui.painter(), label, crate::theme::body(), color, text_w - mark_w);
                let pos = pos2(tr.left() + 8.0, tr.center().y - galley.size().y / 2.0);
                let name_w = galley.size().x;
                ui.painter().galley(pos, galley, color);
                if dirty {
                    ui.painter().text(pos2(pos.x + name_w, tr.center().y), egui::Align2::LEFT_CENTER, mark, crate::theme::body(), color);
                }
                let resp = if cut { resp.on_hover_text(format!("{label}{mark}")) } else { resp };
                let mut close = false;
                if closable && (active || resp.hovered()) {
                    let size = match density {
                        Density::Compact => 18.0,
                        Density::Normal => 12.0,
                        Density::Comfortable => 32.0,
                    };
                    let cr = Rect::from_center_size(pos2(tr.right() - size / 2.0 - 5.0, tr.center().y), vec2(size, size));
                    let cresp = ui.interact(cr, id.with("x"), Sense::click());
                    icons::paint(ui.painter(), cr.shrink(if comfortable { 8.0 } else { 0.0 }), Icon::Close, false);
                    icons::describe_control(ui, &cresp, &crate::tf!("Close {label}", label = label), None, false);
                    close = cresp.clicked();
                }
                icons::describe_control(ui, &resp, label, Some(active), true);
                ui.painter().vline(tr.right(), tr.y_range(), Stroke::new(1.0, t.border));
                x += w;
                (resp.clicked(), close, resp)
            };
        let (c, _, _) = tab(ui, crate::tl!("Start"), false, app.ui.start_tab || app.session.docs.is_empty(), false, 110.0, ui.id().with("tab_start"));
        if c {
            app.ui.start_tab = true;
        }
        let mut switch_to = None;
        let mut close = None;
        let titles: Vec<(usize, u64, String, bool, bool)> =
            app.session.docs.iter().enumerate().map(|(i, d)| (i, d.uid, d.title.clone(), d.is_dirty(), i == app.session.active)).collect();
        let chats = app.services.assistant.as_ref().map(|host| host.tab_chats()).unwrap_or_default();
        for (i, uid, title, dirty, active) in titles {
            let (c, x, resp) = tab(ui, &title, dirty, active && !app.ui.start_tab, true, 170.0, ui.id().with(("tab", i)));
            if let Some((_, chat)) = chats.iter().find(|(tab, _)| *tab == uid) {
                chat_dot(ui, resp.rect, *chat, resp.id.with("chat"));
            }
            crate::shortcut_menus::attach(app, &resp, |app| crate::shortcut_menus::drawing_tab_entries(app, i));
            if c {
                switch_to = Some(i);
            }
            if x {
                close = Some(i);
            }
        }
        if let Some(i) = switch_to {
            let _ = app.run("document.switch", json!({ "index": i }));
            app.ui.start_tab = false;
        }
        if let Some(i) = close {
            app.request_close(Some(i));
        }
    });
}

/// The dot in a drawing tab's corner while the assistant works in that drawing's chat, or has
/// answered there while another tab was in view.
fn chat_dot(ui: &mut egui::Ui, tab: Rect, chat: crate::assistant::TabChat, id: egui::Id) {
    let t = Tokens::get();
    let (color, tip) = match chat {
        crate::assistant::TabChat::Running => (t.ai_highlight, crate::tl!("Trợ lý đang làm việc ở bản vẽ này")),
        crate::assistant::TabChat::Unread => (t.accent, crate::tl!("Trợ lý đã trả lời")),
        crate::assistant::TabChat::Idle => return,
    };
    let at = pos2(tab.left() + 4.0, tab.top() + 5.0);
    ui.painter().circle_filled(at, 2.5, color);
    let resp = ui.interact(Rect::from_center_size(at, vec2(8.0, 8.0)), id, Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, tip));
    resp.on_hover_text(tip);
}

/// `text` laid out on one line no wider than `max_width`, ending in "…" when it had to be cut;
/// and whether it was.
fn elided(p: &egui::Painter, text: &str, font: egui::FontId, color: egui::Color32, max_width: f32) -> (std::sync::Arc<egui::Galley>, bool) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping { max_width: max_width.max(0.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let galley = p.layout_job(job);
    let cut = galley.elided;
    (galley, cut)
}

/// Widest layout tab name before it is cut with "…".
const LAYOUT_TAB_TEXT: f32 = 150.0;
/// Room the layout tabs leave for the coordinates and messages.
const STATUS_READOUT_MIN: f32 = 150.0;

/// The layouts (in tab order) selected after Ctrl+click on `clicked` (`range` false: it joins or
/// leaves the selection) or Shift+click (`range`: the layouts from the current one through it), as
/// on AutoCAD's layout tabs. The current layout stays selected.
fn select_layout_tabs(layouts: &[String], selected: &[String], current: Option<&str>, clicked: &str, range: bool) -> Vec<String> {
    let at = |name: &str| layouts.iter().position(|l| l == name);
    let Some(c) = at(clicked) else { return selected.to_vec() };
    let anchor = current.and_then(at);
    let mut picked = vec![false; layouts.len()];
    if range {
        let a = anchor.or_else(|| selected.first().and_then(|s| at(s))).unwrap_or(c);
        picked[a.min(c)..=a.max(c)].fill(true);
    } else {
        for i in selected.iter().filter_map(|s| at(s)).chain(anchor) {
            picked[i] = true;
        }
        if anchor != Some(c) {
            picked[c] = !picked[c];
        }
    }
    layouts.iter().zip(picked).filter(|(_, p)| *p).map(|(l, _)| l.clone()).collect()
}

/// Which of the tabs with these `widths` to show in `room`: all of them when they fit, else a run
/// that holds the `active` one (shown even when it alone is too wide), starting as early as it can.
fn visible_tabs(widths: &[f32], active: Option<usize>, room: f32) -> std::ops::Range<usize> {
    let fits = |range: std::ops::Range<usize>| widths.get(range).is_some_and(|w| w.iter().sum::<f32>() <= room);
    let mut end = 0;
    while end < widths.len() && fits(0..end + 1) {
        end += 1;
    }
    let Some(active) = active.filter(|a| *a >= end && *a < widths.len()) else { return 0..end };
    let mut start = active;
    while start > 0 && fits(start - 1..active + 1) {
        start -= 1;
    }
    start..active + 1
}

fn status_item_visible(app: &CadApp, id: &str) -> bool {
    app.ws.effective.layout.status_bar.items.get(id).copied().unwrap_or(true)
}

fn status_item_label(id: &str) -> Option<&'static str> {
    match id {
        "annotation" => Some(crate::tl!("Annotation Visibility")),
        "coordinates" => Some(crate::tl!("Coordinates")),
        "dynmode" => Some(crate::tl!("Dynamic Input (F12)")),
        "grid" => Some(crate::tl!("Grid (F7)")),
        "isodraft" => Some(crate::tl!("Isometric Drafting")),
        "layouts" => Some(crate::tl!("Layout tabs")),
        "lineweight" => Some(crate::tl!("Show/Hide Lineweight")),
        "ortho" => Some(crate::tl!("Ortho Mode (F8)")),
        "osnap" => Some(crate::tl!("Object Snap (F3)")),
        "otrack" => Some(crate::tl!("Object Snap Tracking (F11)")),
        "polar" => Some(crate::tl!("Polar Tracking (F10)")),
        "quickprops" => Some(crate::tl!("Quick Properties")),
        "settings" => Some(crate::tl!("Drafting Settings")),
        "snap" => Some(crate::tl!("Snap Mode (F9)")),
        "transparency" => Some(crate::tl!("Show/Hide Transparency")),
        "workspace" => Some(crate::tl!("Workspace Switching")),
        _ => None,
    }
}

fn status_command_item(command: &str) -> &str {
    match command {
        "lwdisplay" => "lineweight",
        "transparencydisplay" => "transparency",
        "qpmode" => "quickprops",
        "annovisible.toggle" => "annotation",
        "ui.workspace.select" => "workspace",
        "ui.dialog.dsettings" => "settings",
        other => other,
    }
}

/// Status bar: layout tabs on the left, coordinates and drafting toggles on the right.
pub fn status_bar(app: &mut CadApp, ui: &mut egui::Ui) {
    let t = Tokens::get();
    let panel = egui::Panel::bottom("cc_status").exact_size(STATUS_BAR_HEIGHT).frame(egui::Frame::NONE.fill(t.chrome)).show(ui, |ui| {
        let r = ui.max_rect();
        let body = ui.interact(r, ui.id().with("status_bar"), Sense::click());
        body.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Panel, true, crate::tl!("Status bar")));
        let p = ui.painter().clone();
        p.hline(r.x_range(), r.top() + 0.5, Stroke::new(1.0, t.cmd_border));
        let mut x = r.left() + 8.0;
        // Clear the status message on time even when no input arrives (the app only repaints on input).
        if let Some((_, at)) = &app.status
            && crate::now_ms() - at < 5000.0
        {
            let left = std::time::Duration::try_from_secs_f64((5000.0 - (crate::now_ms() - at)) / 1000.0).unwrap_or_default();
            ui.ctx().request_repaint_after(left);
        }
        let layouts_visible = status_item_visible(app, "layouts");
        let mut list_button = None;
        // A phone has no room for these; the Model tab, its "+" and the overflow list stay.
        let narrow = app.phone.active;
        for (icon, tip) in [(Icon::Plus, "New layout"), (Icon::Menu, "Layout list")].into_iter().filter(|_| layouts_visible && !narrow) {
            let br = Rect::from_min_size(pos2(x, r.top() + 4.0), vec2(18.0, 18.0));
            let resp = ui.interact(br, ui.id().with(("sb", tip)), Sense::click());
            icons::paint(&p, br.shrink(2.0), icon, false);
            icons::describe_control(ui, &resp, tip, None, false);
            let resp = resp.on_hover_text(crate::i18n::t(tip));
            if icon == Icon::Plus {
                if resp.clicked() {
                    let _ = app.run("layout.new", json!({}));
                }
            } else {
                list_button = Some(resp);
            }
            x += 22.0;
        }
        if layouts_visible && !narrow {
            x = x.max(r.left() + if app.ui.show_toolsets { 232.0 } else { 60.0 });
        }
        // Right side: toggles, right-aligned.
        let s = app.session.settings.clone();
        let anno_all = app.session.doc().is_ok_and(|d| d.anno_all_visible());
        use cadcraft_engine::snap::mode;
        let toggles: Vec<(Icon, bool, &str, &str)> = vec![
            (Icon::Grid, s.gridmode, "grid", "Grid (F7)"),
            (Icon::Snap, s.snapmode, "snap", "Snap Mode (F9)"),
            (Icon::Ortho, s.orthomode, "ortho", "Ortho Mode (F8)"),
            (Icon::Polar, s.polarmode, "polar", "Polar Tracking (F10)"),
            (Icon::Isodraft, s.isodraft, "isodraft", "Isometric Drafting"),
            (Icon::OTrack, s.otrack, "otrack", "Object Snap Tracking (F11)"),
            (Icon::Osnap, s.osmode & mode::OFF == 0 && s.osmode != 0, "osnap", "Object Snap (F3)"),
            (Icon::Lineweight, s.lwdisplay, "lwdisplay", "Show/Hide Lineweight"),
            (Icon::Transparency, s.transparency_display, "transparencydisplay", "Show/Hide Transparency"),
            (Icon::DynInput, s.dynmode, "dynmode", "Dynamic Input (F12)"),
            (Icon::QuickProps, s.qpmode, "qpmode", "Quick Properties"),
            (Icon::Annotation, anno_all, "annovisible.toggle", "Annotation Visibility"),
            (Icon::Workspace, false, "ui.workspace.select", "Workspace Switching"),
            (Icon::Gear, false, "ui.dialog.dsettings", "Drafting Settings"),
        ];
        let toggles: Vec<_> = toggles.into_iter().filter(|(_, _, command, _)| status_item_visible(app, status_command_item(command))).collect();
        // A phone keeps the drafting toggles; the rest wait behind "…" so nothing is cut at the left edge.
        let phone = app.phone.active;
        let (toggles, overflow): (Vec<_>, Vec<_>) =
            if phone { toggles.into_iter().partition(|(_, _, command, _)| crate::phone::status_primary(command)) } else { (toggles, Vec::new()) };
        let size = if phone { 22.0 } else { 20.0 };
        let assistant = crate::assistant::panel::enabled(app);
        let buttons = toggles.len() + usize::from(assistant) + usize::from(!overflow.is_empty());
        let mut rx = r.right() - 8.0 - buttons as f32 * (size + 4.0);
        // Coordinates.
        // In the current UCS, as AutoCAD's status bar.
        let coord = app.canvas.cursor.filter(|_| status_item_visible(app, "coordinates")).map(|c| {
            let c = app.session.ucs().to_local(c);
            let (lu, lp) = app.session.doc().map(|d| (d.header.i64("LUNITS", 2), d.header.i64("LUPREC", 4))).unwrap_or((2, 4));
            format!(
                "{}, {}, {}",
                cadcraft_engine::units::format_distance(c.x, lu, lp),
                cadcraft_engine::units::format_distance(c.y, lu, lp),
                cadcraft_engine::units::format_distance(0.0, lu, lp)
            )
        });
        // An ended AI turn waits for Keep or Discard on its card; with the panel hidden, say so here.
        let review_waits = assistant
            && !crate::docking::showing(&app.ui.docking.layout, crate::docking::Panel::Assistant)
            && app.ai_turns.iter().any(|turn| turn.status != crate::AiTurnStatus::Open);
        let mut open_review = false;
        let chip_left = if review_waits {
            let text = crate::tl!("AI: chờ Giữ/Bỏ");
            let galley = p.layout_no_wrap(text.to_owned(), crate::theme::body(), t.accent);
            let cr = Rect::from_min_max(pos2(rx - galley.size().x - 12.0, r.top() + 3.0), pos2(rx - 4.0, r.bottom() - 3.0));
            let resp = ui.interact(cr, ui.id().with("ai_review_chip"), Sense::click());
            if resp.hovered() {
                p.rect_filled(cr, 3.0, t.control_hover.gamma_multiply(0.5));
            }
            p.galley(pos2(cr.left() + 4.0, cr.center().y - galley.size().y / 2.0), galley, t.accent);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, text));
            open_review = resp.clicked();
            cr.left()
        } else {
            rx
        };
        // The workspace save state ("Layout saved") has no room on a phone.
        let content_right = if phone { chip_left } else { crate::wsprofile::picker::status(app, ui, chip_left, r.center().y) };
        let mut coord_right = content_right - 8.0;
        // MODEL / PAPER (layouts only): toggles MSPACE and PSPACE like AutoCAD's status button.
        // The annotation scale list (model space).
        if !phone && status_item_visible(app, "annotation") {
            coord_right = annoscale::status(app, ui, coord_right, r.center().y);
        }
        if matches!(app.session.layout_space(), cadcraft_doc::Space::Paper(_)) {
            let model = app.session.state().is_ok_and(|st| st.mspace.is_some());
            let label = if model { "MODEL" } else { "PAPER" };
            let br = Rect::from_min_max(pos2(content_right - 60.0, r.center().y - 9.0), pos2(content_right - 6.0, r.center().y + 9.0));
            let resp = ui.interact(br, ui.id().with("mspace_toggle"), Sense::click());
            p.rect_filled(br, 3.0, if resp.hovered() { t.control_hover } else { t.toggle_on.gamma_multiply(0.25) });
            p.text(br.center(), egui::Align2::CENTER_CENTER, crate::i18n::t(label), crate::theme::small(), t.text);
            icons::describe_control(ui, &resp, label, None, false);
            if resp.on_hover_text(crate::tl!("Switch between model space in a viewport and paper space")).clicked() {
                let _ = app.run(if model { "pspace" } else { "mspace" }, json!({}));
                app.canvas.list = None;
            }
            coord_right = br.left() - 10.0;
            // Scale and lock of the active or selected viewport.
            coord_right = crate::vpscale::status(app, ui, coord_right + 4.0, r.center().y) - 10.0;
        }
        // Layout tabs: Model, "+", then the layouts that fit before the right-hand controls (the
        // current one always); the layout list reaches the rest.
        if layouts_visible {
            let mut tabs: Vec<String> = vec!["Model".into()];
            let cur = app.session.state().map(|s| match &s.space {
                cadcraft_doc::Space::Model => "Model".to_string(),
                cadcraft_doc::Space::Paper(n) => n.clone(),
            });
            if let Ok(st) = app.session.state() {
                let mut ls: Vec<_> = st.doc.layouts.iter().collect();
                ls.sort_by_key(|l| l.tab_order);
                tabs.extend(ls.iter().map(|l| l.name.clone()));
            }
            let shown_name = |i: usize, name: &str| if i == 0 { crate::tl!("Model").to_string() } else { name.to_string() };
            // A phone gives the readout's room to the layout tabs (the cursor is under a finger anyway).
            let limit = if narrow { coord_right.max(x) } else { (coord_right - STATUS_READOUT_MIN).max(x) };
            let labels: Vec<_> =
                tabs.iter().enumerate().map(|(i, n)| elided(&p, &shown_name(i, n), crate::theme::body(), t.text, LAYOUT_TAB_TEXT)).collect();
            let widths: Vec<f32> = labels.iter().map(|(g, _)| g.size().x + 26.0 + 2.0).collect();
            let active_tab = tabs.iter().position(|n| cur.as_deref().is_ok_and(|c| c == n));
            // Model and "+" stay; the layouts share what is left.
            let layouts = widths.get(1..).unwrap_or_default();
            let room = limit - x - widths.first().copied().unwrap_or(0.0) - 22.0;
            let active_layout = active_tab.and_then(|a| a.checked_sub(1));
            let mut shown = visible_tabs(layouts, active_layout, room);
            let hidden = shown.len() < layouts.len();
            if hidden {
                shown = visible_tabs(layouts, active_layout, room - 22.0);
            }
            let clip = Rect::from_min_max(r.min, pos2(limit.max(r.left()), r.bottom()));
            let tp = p.with_clip_rect(clip);
            let mut switch = None;
            // Layouts deleted or renamed meanwhile leave the selection.
            app.ui.layout_selection.retain(|n| tabs[1..].contains(n));
            let current_layout = cur.as_deref().ok().filter(|c| *c != "Model").map(str::to_string);
            for (i, (name, (g, cut))) in tabs.iter().zip(labels).enumerate() {
                if i > 0 && !shown.contains(&(i - 1)) {
                    continue;
                }
                let w = g.size().x + 26.0;
                let tr = Rect::from_min_size(pos2(x, r.top() + 1.0), vec2(w, r.height() - 2.0)).intersect(clip);
                let active = active_tab == Some(i);
                let selected = !active && app.ui.layout_selection.contains(name);
                let resp = ui.interact(tr, ui.id().with(("lt", i)), Sense::click());
                if active {
                    tp.rect_filled(tr, 2.0, t.tab_active);
                } else if selected {
                    tp.rect_filled(tr, 2.0, t.tab_active.gamma_multiply(0.55));
                } else if resp.hovered() {
                    tp.rect_filled(tr, 2.0, t.control.gamma_multiply(0.5));
                }
                tp.galley(pos2(tr.left() + 13.0, tr.center().y - g.size().y / 2.0), g, if active || selected { t.text } else { t.text_dim });
                icons::describe_control(ui, &resp, name, Some(active || selected), true);
                let resp = if cut { resp.on_hover_text(shown_name(i, name)) } else { resp };
                let mods = ui.input(|inp| inp.modifiers);
                if resp.clicked() && i > 0 && (mods.command || mods.shift) {
                    app.ui.layout_selection = select_layout_tabs(&tabs[1..], &app.ui.layout_selection, current_layout.as_deref(), name, mods.shift);
                } else if resp.clicked() {
                    app.ui.layout_selection.clear();
                    switch = Some(name.clone());
                } else if resp.secondary_clicked() && !app.ui.layout_selection.contains(name) {
                    // A menu on a tab outside the selection is for that tab alone.
                    app.ui.layout_selection.clear();
                }
                crate::shortcut_menus::attach(app, &resp, |app| crate::shortcut_menus::layout_tab_entries(app, name));
                x += w + 2.0;
                if i == 0 {
                    let pr = Rect::from_min_size(pos2(x, r.top() + 5.0), vec2(16.0, 16.0));
                    let presp = ui.interact(pr, ui.id().with("layout_plus"), Sense::click());
                    icons::paint(&p, pr.shrink(2.0), Icon::Plus, false);
                    icons::describe_control(ui, &presp, "New layout", None, false);
                    if presp.on_hover_text(crate::tl!("New layout")).clicked()
                        && let Ok(v) = app.run("layout.new", json!({}))
                        && let Some(n) = v.get("name").and_then(serde_json::Value::as_str)
                    {
                        switch = Some(n.to_string());
                    }
                    x += 22.0;
                }
            }
            // The layouts that didn't fit, behind a button after the last tab shown.
            let more = hidden.then(|| {
                let mr = Rect::from_min_size(pos2(x + 2.0, r.top() + 5.0), vec2(16.0, 16.0));
                let resp = ui.interact(mr, ui.id().with("layout_more"), Sense::click());
                if resp.hovered() {
                    p.rect_filled(mr, 3.0, t.control_hover.gamma_multiply(0.5));
                }
                icons::paint(&p, mr.shrink(2.0), Icon::ChevronDown, false);
                icons::describe_control(ui, &resp, "Layout list", None, false);
                x += 22.0;
                resp.on_hover_text(crate::tl!("Layout list"))
            });
            for resp in list_button.iter().chain(&more) {
                egui::Popup::from_toggle_button_response(resp).width(200.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(
                    |ui| {
                        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                            for (i, name) in tabs.iter().enumerate() {
                                if ui.add(egui::Button::selectable(active_tab == Some(i), shown_name(i, name)).truncate()).clicked() {
                                    app.ui.layout_selection.clear();
                                    switch = Some(name.clone());
                                    ui.close();
                                }
                            }
                        });
                    },
                );
            }
            if let Some(n) = switch {
                let _ = app.run("layout.set", json!({ "name": n }));
            }
        }
        // A transient message occupies the same bounded readout slot as coordinates.
        // Ellipsis and a tooltip keep either value readable without covering layout tabs.
        let message = app.status.as_ref().filter(|(_, at)| crate::now_ms() - at < 5000.0).map(|(message, _)| message);
        // While an agent draws, the readout says where: the user may be looking at another tab.
        let ai_tab = crate::canvas::ai_highlight::group_tab_title(app).map(|title| crate::tf!("AI đang vẽ ở {tab}", tab = title));
        let ai_drawing = ai_tab.is_some() && message.is_none();
        let readout = message.map(|text| crate::i18n::echo(text).into_owned()).or(ai_tab).or(coord);
        if let Some(text) = readout {
            let left = x + 8.0;
            let width = (coord_right - left).max(0.0);
            if width > 4.0 {
                let color = if message.is_some() {
                    t.warn
                } else if ai_drawing {
                    t.accent
                } else {
                    t.text
                };
                let mut job = egui::text::LayoutJob::simple_singleline(text.clone(), crate::theme::body(), color);
                job.wrap.max_width = width;
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                let galley = p.layout_job(job);
                let rect = Rect::from_min_max(pos2(left, r.top()), pos2(coord_right, r.bottom()));
                let text_x = if message.is_some() || ai_drawing { left } else { coord_right - galley.size().x };
                p.with_clip_rect(rect).galley(pos2(text_x, r.center().y - galley.size().y / 2.0), galley, color);
                let resp = ui.interact(rect, ui.id().with("status_readout"), Sense::hover());
                if ai_drawing {
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &text));
                }
                resp.on_hover_text(text);
            }
        }
        let mut toggle_cmd = None;
        let mut workspace_button = None;
        for (icon, on, cmd, tip) in toggles {
            let br = Rect::from_min_size(pos2(rx, r.center().y - size / 2.0), vec2(size, size));
            let resp = ui.interact(br, ui.id().with(("tg", tip)), Sense::click());
            if on {
                p.rect_filled(br, 3.0, t.toggle_on.gamma_multiply(0.35));
            } else if resp.hovered() {
                p.rect_filled(br, 3.0, t.control_hover.gamma_multiply(0.5));
            }
            icons::paint(&p, br.shrink(2.5), icon, false);
            if on {
                // Re-tint the icon blue-ish by an underline.
                p.hline(br.x_range().shrink(4.0), br.bottom() - 1.0, Stroke::new(1.5, t.toggle_on));
            }
            icons::describe_control(ui, &resp, tip, Some(on), false);
            let resp = resp.on_hover_text(crate::i18n::t(tip));
            if icon == Icon::Workspace {
                workspace_button = Some(resp);
            } else if resp.clicked() {
                toggle_cmd = Some(cmd);
            }
            rx += size + 4.0;
        }
        if !overflow.is_empty() {
            let br = Rect::from_min_size(pos2(rx, r.center().y - size / 2.0), vec2(size, size));
            let resp = ui.interact(br, ui.id().with("status_more"), Sense::click());
            if resp.hovered() {
                p.rect_filled(br, 3.0, t.control_hover.gamma_multiply(0.5));
            }
            p.text(br.center(), egui::Align2::CENTER_CENTER, "…", crate::theme::body(), t.text);
            icons::describe_control(ui, &resp, "More status bar items", None, false);
            let resp = resp.on_hover_text(crate::tl!("More status bar items"));
            egui::Popup::from_toggle_button_response(&resp).width(240.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                for (_, on, cmd, tip) in &overflow {
                    if ui.add(egui::Button::selectable(*on, crate::i18n::t(tip)).min_size(vec2(220.0, 32.0))).clicked() {
                        toggle_cmd = Some(*cmd);
                        ui.close();
                    }
                }
            });
            rx += size + 4.0;
        }
        if assistant {
            let br = Rect::from_min_size(pos2(rx, r.center().y - size / 2.0), vec2(size, size));
            let resp = ui.interact(br, ui.id().with("assistant_panel"), Sense::click());
            let open = crate::docking::showing(&app.ui.docking.layout, crate::docking::Panel::Assistant);
            if open {
                p.rect_filled(br, 3.0, t.toggle_on.gamma_multiply(0.35));
            } else if resp.hovered() {
                p.rect_filled(br, 3.0, t.control_hover.gamma_multiply(0.5));
            }
            p.text(br.center(), egui::Align2::CENTER_CENTER, crate::tl!("AI"), crate::theme::small(), t.text);
            let name = crate::assistant::name::name(app);
            icons::describe_control(ui, &resp, &name, Some(open), false);
            if resp.on_hover_text(name).clicked() {
                toggle_cmd = Some(crate::assistant::panel::COMMAND);
            }
        }
        // `{}` only opens the panel; a null would toggle it.
        if open_review && let Err(error) = app.run(crate::assistant::panel::COMMAND, json!({})) {
            app.set_status(error);
        }
        // The toggles don't cancel the active command (#1108); the dialog buttons start theirs.
        match toggle_cmd {
            Some(c) if c.starts_with("ui.") => app.start(c),
            Some(c) => crate::menus::run_transparent(app, c),
            None => {}
        }
        if let Some(button) = workspace_button {
            let mut action = None;
            egui::Popup::from_toggle_button_response(&button)
                .width(240.0)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| action = crate::wsprofile::picker::menu(ui, &app.ws));
            if let Some(action) = action {
                crate::wsprofile::picker::run_menu_action(app, action);
            }
        }
        body
    });
    let open = if panel.inner.secondary_clicked() { Some(egui::SetOpenCommand::Bool(true)) } else { None };
    egui::Popup::menu(&panel.inner).open_memory(open).show(|ui| {
        for &id in crate::wsprofile::schema::STATUS_BAR_ITEMS {
            let Some(label) = status_item_label(id) else { continue };
            let mut visible = status_item_visible(app, id);
            if ui.checkbox(&mut visible, crate::i18n::t(label)).changed() {
                let pointer = format!("/status_bar/items/{id}");
                if let Err(error) = app.run("ui.workspace.set", json!({"pointer": pointer, "value": visible})) {
                    app.set_status(error);
                }
            }
        }
    });
}

/// The Start page (no drawing open, or the Start tab).
pub fn start_page(app: &mut CadApp, ui: &mut egui::Ui) {
    let t = Tokens::get();
    let r = ui.available_rect_before_wrap();
    let p = ui.painter().clone();
    p.rect_filled(r, 0.0, t.chrome);
    let left = r.left() + 32.0;
    let mut y = r.top() + 32.0;
    p.text(pos2(left, y), egui::Align2::LEFT_TOP, crate::tl!("Start"), egui::FontId::proportional(28.0), t.text);
    y += 42.0;
    p.text(pos2(left, y), egui::Align2::LEFT_TOP, crate::tl!("Create a new drawing or continue recent work."), crate::theme::body(), t.text_dim);
    p.text(
        pos2(r.right() - 24.0, y),
        egui::Align2::RIGHT_TOP,
        crate::tf!("Version {version}", version = env!("CARGO_PKG_VERSION")),
        crate::theme::small(),
        t.text_faint,
    );
    y += 34.0;
    let mut action = None;
    let mut x = left;
    for (index, (label, cmd)) in [
        (crate::tl!("New Drawing"), "new"),
        ("Open...", "open"),
        (crate::tl!("New (inch)"), "new.imperial"),
        (crate::tl!("Open sample drawing"), "sample"),
    ]
    .into_iter()
    .enumerate()
    {
        let text = crate::i18n::t(label);
        let width = (p.layout_no_wrap(text.to_string(), crate::theme::body(), t.text).size().x + 48.0).max(150.0);
        let br = Rect::from_min_size(pos2(x, y), vec2(width, 46.0));
        let resp = ui.interact(br, ui.id().with(("start", cmd)), Sense::click());
        // The first action is the one most people want, as on the ribbon's Home tab.
        let fill = match (index == 0, resp.hovered()) {
            (true, false) => t.select_bg,
            (true, true) => t.accent,
            (false, false) => t.control,
            (false, true) => t.control_hover,
        };
        p.rect_filled(br, 3.0, fill);
        p.rect_stroke(br, 3.0, Stroke::new(1.0, if index == 0 { t.accent } else { t.cmd_border }), egui::StrokeKind::Inside);
        p.text(br.center(), egui::Align2::CENTER_CENTER, text, crate::theme::body(), t.text);
        icons::describe_control(ui, &resp, label, None, false);
        if resp.clicked() {
            action = Some(cmd);
        }
        x = br.right() + 14.0;
    }
    y += 46.0 + 36.0;
    p.text(pos2(left, y), egui::Align2::LEFT_TOP, crate::tl!("Recent"), egui::FontId::proportional(20.0), t.text);
    y += 36.0;
    let card = vec2(300.0, 64.0);
    let gap = 14.0;
    let columns = (((r.right() - 24.0 - left + gap) / (card.x + gap)).floor() as usize).max(1);
    let mut recent = None;
    for (i, path) in app.ui.recent_files.iter().enumerate() {
        let at = pos2(left + (i % columns) as f32 * (card.x + gap), y + (i / columns) as f32 * (card.y + gap));
        let row = Rect::from_min_size(at, card);
        if row.top() > r.bottom() {
            break;
        }
        let resp = ui.interact(row, ui.id().with(("recent", i)), Sense::click());
        p.rect_filled(row, 3.0, if resp.hovered() { t.control_hover } else { t.panel });
        p.rect_stroke(row, 3.0, Stroke::new(1.0, t.cmd_border), egui::StrokeKind::Inside);
        let icon = Rect::from_center_size(pos2(row.left() + 26.0, row.center().y), vec2(24.0, 24.0));
        icons::paint(&p, icon, Icon::Open, false);
        let dir = std::path::Path::new(path).parent().map(|d| d.display().to_string()).unwrap_or_default();
        let clip = p.with_clip_rect(row.shrink(2.0));
        clip.text(
            pos2(icon.right() + 14.0, row.top() + 22.0),
            egui::Align2::LEFT_CENTER,
            crate::menus::file_name(path),
            crate::theme::body(),
            t.text,
        );
        clip.text(pos2(icon.right() + 14.0, row.top() + 43.0), egui::Align2::LEFT_CENTER, dir, crate::theme::small(), t.text_faint);
        if resp.on_hover_text(path).clicked() {
            recent = Some(path.clone());
        }
    }
    if let Some(path) = recent {
        app.open_path(&path);
    } else if app.ui.recent_files.is_empty() {
        p.text(pos2(left, y), egui::Align2::LEFT_TOP, crate::tl!("There is nothing here yet."), egui::FontId::proportional(16.0), t.text);
        p.text(
            pos2(left, y + 26.0),
            egui::Align2::LEFT_TOP,
            crate::tl!("To get started, create or open a drawing."),
            crate::theme::body(),
            t.text_dim,
        );
    }
    match action {
        Some("open") => app.start("ui.open"),
        Some("new") => {
            app.start("new");
            app.ui.start_tab = false;
        }
        Some("new.imperial") => {
            let _ = app.run("new", json!({ "metric": false }));
            app.ui.start_tab = false;
        }
        Some("sample") => {
            app.start("ui.sample");
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_title_row_centres_and_clears_the_traffic_lights() {
        // The lights are centred in the row, and content keeps the same gap after them.
        let margin = (MAC_TITLE_BAR - MAC_LIGHT) / 2.0;
        let lights_end = MAC_LIGHTS_LEFT + 2.0 * MAC_LIGHT_PITCH + MAC_LIGHT;
        assert_eq!(MAC_CONTENT_LEFT - lights_end, margin);
        // A short title is centred; one too wide for that starts after the lights.
        assert_eq!(title_left(100.0, 1000.0, 200.0), 500.0);
        assert_eq!(title_left(100.0, 900.0, 800.0), 100.0 + MAC_CONTENT_LEFT);
    }

    #[test]
    fn ctrl_and_shift_click_select_several_layout_tabs() {
        let ls: Vec<String> = ["A", "B", "C", "D"].map(String::from).to_vec();
        let sel = |s: &[&str]| s.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        // Ctrl+click adds to the current layout, and again takes it out; the current one stays.
        let s = select_layout_tabs(&ls, &[], Some("B"), "D", false);
        assert_eq!(s, sel(&["B", "D"]));
        assert_eq!(select_layout_tabs(&ls, &s, Some("B"), "A", false), sel(&["A", "B", "D"]));
        assert_eq!(select_layout_tabs(&ls, &s, Some("B"), "D", false), sel(&["B"]));
        assert_eq!(select_layout_tabs(&ls, &s, Some("B"), "B", false), s);
        // From the Model tab nothing is current.
        assert_eq!(select_layout_tabs(&ls, &[], None, "C", false), sel(&["C"]));
        // Shift+click: the current layout through the clicked one, either way.
        assert_eq!(select_layout_tabs(&ls, &sel(&["A"]), Some("B"), "D", true), sel(&["B", "C", "D"]));
        assert_eq!(select_layout_tabs(&ls, &[], Some("C"), "A", true), sel(&["A", "B", "C"]));
        assert_eq!(select_layout_tabs(&ls, &sel(&["D"]), None, "B", true), sel(&["B", "C", "D"]));
        // A name that is no longer a tab changes nothing.
        assert_eq!(select_layout_tabs(&ls, &sel(&["A"]), None, "Z", true), sel(&["A"]));
    }

    #[test]
    fn layout_tabs_that_do_not_fit_keep_the_current_one() {
        let w = [50.0; 6];
        // All fit, with or without a current tab.
        assert_eq!(visible_tabs(&w, None, 300.0), 0..6);
        assert_eq!(visible_tabs(&w, Some(5), 300.0), 0..6);
        // Too many: the first ones, unless the current one is further on.
        assert_eq!(visible_tabs(&w, None, 170.0), 0..3);
        assert_eq!(visible_tabs(&w, Some(1), 170.0), 0..3);
        assert_eq!(visible_tabs(&w, Some(4), 170.0), 2..5);
        // No room at all: nothing but the current tab; hostile numbers don't panic.
        assert_eq!(visible_tabs(&w, None, -10.0), 0..0);
        assert_eq!(visible_tabs(&w, Some(3), 0.0), 3..4);
        assert_eq!(visible_tabs(&w, Some(9), f32::NAN), 0..0);
        assert_eq!(visible_tabs(&[], Some(0), 100.0), 0..0);
    }
}
