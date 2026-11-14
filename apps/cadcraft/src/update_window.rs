//! The update window: what the copy that finishes an update shows, in UbotCAD's own look, instead of Windows Installer's grey
//! box. It waits for UbotCAD to close, checks the installer, has Windows ask for permission (the prompt names Windows Installer),
//! installs with a progress bar read from the installer's log, then opens the new version. When it does not go in, it says why
//! in Vietnamese and offers to try again or to open the old version, which is still installed. The same window as UbotBIM's
//! (`bimcraft/apps/bimcraft/src/update_window.rs`), drawn with egui.
//!
//! It is drawn with Microsoft's software renderer (WARP, on DirectX 12): a window this small needs no graphics card, and a card
//! whose driver UbotCAD's main window has to work around ("máy yếu") cannot keep it from opening. When no window can open at
//! all, the update still runs, behind Windows Installer's own progress bar, as before ([`self_update::finish_passive`]). When
//! the window goes away while Windows Installer runs, the copy waits for it and opens UbotCAD all the same.
//!
//! The uninstall window (`uninstall_window.rs`) is drawn with the same pieces: [`palette`], [`title_bar`], [`word_mark`],
//! [`heading`], [`progress_bar`] and [`button`].

use crate::self_update::{self, Finish};
use crate::update_progress::{Failure, Stage, version_of};
use eframe::egui::{self, Align, Color32, CornerRadius, FontId, Layout, Margin, RichText, Sense, Stroke, Vec2, ViewportCommand};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// How long "Đã cập nhật xong" stays before the new version opens and the window goes.
const DONE_PAUSE: Duration = Duration::from_millis(1200);

/// The product as the window shows it.
pub struct Brand {
    pub name: &'static str,
    /// The two halves of the word mark: "Ubot" in ink, the rest in the accent.
    pub head: &'static str,
    pub tail: &'static str,
    pub icon_png: &'static [u8],
    pub primary: Color32,
    pub primary_dark: Color32,
    pub accent: Color32,
    pub ink: Color32,
    /// The version still installed (this copy's).
    pub version: &'static str,
}

/// UbotCAD's word mark colours are the setup wizard's (`packaging/windows/installer/art.py`, "cad"): navy ink, red accent. The
/// brand names no colour for buttons and bars, so those are UbotBIM's update window's blue.
pub const UBOTCAD: Brand = Brand {
    name: "UbotCAD",
    head: "Ubot",
    tail: "CAD",
    icon_png: include_bytes!("../../../assets/app-icon/cadcraft-256.png"),
    primary: Color32::from_rgb(0x25, 0x63, 0xEB),
    primary_dark: Color32::from_rgb(0x7E, 0xA6, 0xFF),
    accent: Color32::from_rgb(0xD5, 0x23, 0x28),
    ink: Color32::from_rgb(0x03, 0x25, 0x4A),
    version: env!("CARGO_PKG_VERSION"),
};

/// What the window and the thread that installs share.
struct Shared {
    stage: Mutex<Stage>,
    /// Set once UbotCAD has been opened again: it happens once, whoever gets there first.
    left: AtomicBool,
    /// The thread that installs (the latest attempt's).
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl Shared {
    fn stage(&self) -> Stage {
        self.stage.lock().map(|s| s.clone()).unwrap_or(Stage::Checking)
    }

    fn set(&self, stage: Stage) {
        if let Ok(mut now) = self.stage.lock() {
            *now = stage;
        }
    }

    /// Opens UbotCAD again (the new version, or the old one after a failure) and says how it went, once.
    fn leave(&self, finish: &Finish, result: &Result<(), Failure>) {
        if !self.left.swap(true, Ordering::SeqCst) {
            self_update::report(finish, result);
        }
    }

    /// Starts an attempt on a thread of its own, which first waits for UbotCAD to exit when `wait` (the first attempt).
    fn start(self: &Arc<Self>, finish: &Arc<Finish>, ctx: &egui::Context, wait: bool) -> bool {
        let (shared, finish, ctx) = (Arc::clone(self), Arc::clone(finish), ctx.clone());
        let spawned = std::thread::Builder::new().name("ubotcad-update-install".into()).spawn(move || {
            if wait {
                self_update::wait_for_app(&mut std::io::stdin());
            }
            attempt(&shared, &finish, &ctx);
        });
        match spawned {
            Ok(handle) => {
                if let Ok(mut worker) = self.worker.lock() {
                    *worker = Some(handle);
                }
                true
            }
            Err(_) => false,
        }
    }
}

/// Runs the update window for `finish`, which [`self_update::parse_finish`] accepted, and returns once UbotCAD has been opened
/// again (or would have been: the update is over either way).
pub fn run(brand: &'static Brand, finish: Finish) {
    let shared = Arc::new(Shared { stage: Mutex::new(Stage::Closing), left: AtomicBool::new(false), worker: Mutex::new(None) });
    let finish = Arc::new(finish);
    let icon = eframe::icon_data::from_png_bytes(brand.icon_png).ok();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(format!("Cập nhật {}", brand.name))
        .with_inner_size([500.0, 330.0])
        .with_resizable(false)
        .with_maximize_button(false)
        .with_decorations(false);
    if let Some(icon) = icon.clone() {
        viewport = viewport.with_icon(icon);
    }
    let mut options = eframe::NativeOptions {
        viewport,
        centered: true,
        persist_window: false,
        // Whatever eframe keeps goes in the update's own folder, which the next start of UbotCAD clears, not among UbotCAD's settings.
        persistence_path: Some(finish.msi.with_file_name("update-window.ron")),
        ..Default::default()
    };
    // DirectX 12 with the Windows shader compiler, as the main window, and its software renderer (see the module's notes).
    #[cfg(target_os = "windows")]
    {
        crate::graphics::configure(&mut options, None, None);
        crate::graphics::use_software_renderer(&mut options);
    }
    let (app_shared, app_finish) = (Arc::clone(&shared), Arc::clone(&finish));
    let opened = eframe::run_native(
        &format!("{} update", brand.name),
        options,
        Box::new(move |cc| {
            let ctx = cc.egui_ctx.clone();
            // egui's own fonts lack most Vietnamese letters (ạ, ầ, ơ…) and "→": the main window's fonts.
            cadcraft_ui_egui::theme::install_fonts(&ctx, "vi");
            if !app_shared.start(&app_finish, &ctx, true) {
                return Err("no thread for the update".into());
            }
            let logo = icon.map(|icon| {
                let image = egui::ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba);
                ctx.load_texture("brand", image, egui::TextureOptions::LINEAR)
            });
            Ok(Box::new(Window { brand, shared: app_shared, finish: app_finish, logo }))
        }),
    );
    if shared.left.load(Ordering::SeqCst) {
        return;
    }
    let worker = shared.worker.lock().ok().and_then(|mut w| w.take());
    match worker {
        // No window, so nothing started: the old way, which still installs and opens UbotCAD again.
        None => {
            if let Err(e) = &opened {
                eprintln!("UbotCAD update window: {e}");
            }
            self_update::finish_passive(&finish);
        }
        // The window went while the installer ran (or before it was answered): wait for it, then open UbotCAD as it would have.
        Some(worker) => {
            let _ = worker.join();
            let result = match shared.stage() {
                Stage::Done => Ok(()),
                Stage::Failed(failure) => Err(failure),
                _ => Err(Failure::NotStarted("cửa sổ cập nhật đã đóng".into())),
            };
            shared.leave(&finish, &result);
        }
    }
}

/// One attempt: check, ask, install. Once it is in, the window says so for a moment, UbotCAD opens again and the window goes;
/// after a failure the window waits for the user.
fn attempt(shared: &Shared, finish: &Finish, ctx: &egui::Context) {
    let set = |stage: Stage| {
        shared.set(stage);
        ctx.request_repaint();
    };
    match self_update::install_with(finish, &set, &mut |msi, log| self_update::run_elevated(msi, log, &set)) {
        Ok(()) => {
            std::thread::sleep(DONE_PAUSE);
            shared.leave(finish, &Ok(()));
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        Err(failure) => set(Stage::Failed(failure)),
    }
}

struct Window {
    brand: &'static Brand,
    shared: Arc<Shared>,
    finish: Arc<Finish>,
    logo: Option<egui::TextureHandle>,
}

/// The window's colours, light or dark.
pub struct Palette {
    pub bg: Color32,
    pub soft: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub line: Color32,
    pub track: Color32,
    pub primary: Color32,
    pub on_primary: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub ink: Color32,
}

/// `brand`'s window colours, for a dark or a light theme.
pub fn palette(brand: &Brand, dark: bool) -> Palette {
    if dark {
        Palette {
            bg: Color32::from_rgb(0x0F, 0x17, 0x26),
            soft: Color32::from_rgb(0x15, 0x20, 0x36),
            text: Color32::from_rgb(0xE8, 0xEE, 0xFC),
            muted: Color32::from_rgb(0x9A, 0xA8, 0xBF),
            line: Color32::from_rgb(0x23, 0x30, 0x4A),
            track: Color32::from_rgb(0x1D, 0x2A, 0x44),
            primary: brand.primary_dark,
            on_primary: Color32::from_rgb(0x06, 0x10, 0x1F),
            ok: Color32::from_rgb(0x4A, 0xDE, 0x80),
            warn: Color32::from_rgb(0xF5, 0xB0, 0x4C),
            ink: Color32::from_rgb(0xE8, 0xEE, 0xFC),
        }
    } else {
        Palette {
            bg: Color32::WHITE,
            soft: Color32::from_rgb(0xF1, 0xF5, 0xFB),
            text: Color32::from_rgb(0x11, 0x18, 0x27),
            muted: Color32::from_rgb(0x5B, 0x65, 0x77),
            line: Color32::from_rgb(0xDD, 0xE3, 0xEC),
            track: Color32::from_rgb(0xE6, 0xEB, 0xF3),
            primary: brand.primary,
            on_primary: Color32::WHITE,
            ok: Color32::from_rgb(0x15, 0x80, 0x3D),
            warn: Color32::from_rgb(0xB4, 0x53, 0x09),
            ink: brand.ink,
        }
    }
}

/// The title bar of a window without Windows' frame: `title`, drag to move, minimize, and close when `closable` (greyed out
/// otherwise). Whether close was clicked.
pub fn title_bar(ui: &mut egui::Ui, title: &str, p: &Palette, closable: bool) -> bool {
    let ctx = ui.ctx().clone();
    let bar = ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::click_and_drag());
    if bar.1.drag_started() {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
    let painter = ui.painter_at(bar.0);
    painter.text(bar.0.left_center() + Vec2::new(14.0, 0.0), egui::Align2::LEFT_CENTER, title, FontId::proportional(12.5), p.muted);
    let close = egui::Rect::from_min_size(bar.0.right_top() - Vec2::new(46.0, 0.0), Vec2::new(46.0, 36.0));
    let minimize = close.translate(Vec2::new(-46.0, 0.0));
    let min_r = ui.interact(minimize, ui.id().with("min"), Sense::click());
    if min_r.hovered() {
        painter.rect_filled(minimize, 0.0, p.soft);
    }
    painter.line_segment([minimize.center() - Vec2::new(5.0, 0.0), minimize.center() + Vec2::new(5.0, 0.0)], Stroke::new(1.0, p.text));
    if min_r.clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
    }
    let close_r = ui.interact(close, ui.id().with("close"), if closable { Sense::click() } else { Sense::hover() });
    let close_color = if closable { if close_r.hovered() { Color32::WHITE } else { p.text } } else { p.line };
    if closable && close_r.hovered() {
        painter.rect_filled(close, 0.0, Color32::from_rgb(0xC4, 0x2B, 0x1C));
    }
    let c = close.center();
    painter.line_segment([c - Vec2::splat(5.0), c + Vec2::splat(5.0)], Stroke::new(1.0, close_color));
    painter.line_segment([c + Vec2::new(-5.0, 5.0), c + Vec2::new(5.0, -5.0)], Stroke::new(1.0, close_color));
    closable && close_r.clicked()
}

/// The product's word mark: its icon, "Ubot" in ink and the rest in the accent.
pub fn word_mark(ui: &mut egui::Ui, brand: &Brand, logo: Option<&egui::TextureHandle>, p: &Palette) {
    ui.horizontal(|ui| {
        if let Some(logo) = logo {
            ui.add(egui::Image::new((logo.id(), Vec2::splat(40.0))));
        }
        ui.label(RichText::new(brand.head).font(FontId::proportional(24.0)).strong().color(p.ink));
        ui.add_space(-8.0);
        ui.label(RichText::new(brand.tail).font(FontId::proportional(24.0)).strong().color(brand.accent));
    });
}

/// The page's title, after a round mark (`✔`, `!`, `i`) in `color` when there is one.
pub fn heading(ui: &mut egui::Ui, title: &str, icon: Option<(Color32, &str)>, p: &Palette) {
    ui.horizontal(|ui| {
        if let Some((color, mark)) = icon {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
            ui.painter().circle_filled(rect.center(), 11.0, color);
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, mark, FontId::proportional(13.0), Color32::WHITE);
        }
        ui.label(RichText::new(title).font(FontId::proportional(18.0)).strong().color(p.text));
    });
}

/// The progress bar, filled to `fraction` (0 to 1), or a segment sliding along it while there is no telling how far.
pub fn progress_bar(ui: &mut egui::Ui, p: &Palette, color: Color32, fraction: Option<f32>) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 8.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(4), p.track);
    match fraction {
        None => {
            let t = ui.ctx().input(|i| i.time) as f32;
            let phase = (t / 1.4).fract();
            let width = rect.width() * 0.34;
            let left = rect.left() - width + (rect.width() + width) * phase;
            let seg =
                egui::Rect::from_min_max(egui::pos2(left.max(rect.left()), rect.top()), egui::pos2((left + width).min(rect.right()), rect.bottom()));
            ui.painter().rect_filled(seg, CornerRadius::same(4), color);
            // About 30 frames a second: drawn without a graphics card, the bar needs no more.
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        }
        Some(fraction) => {
            let fill = egui::Rect::from_min_size(rect.min, Vec2::new(rect.width() * fraction.clamp(0.0, 1.0), rect.height()));
            ui.painter().rect_filled(fill, CornerRadius::same(4), color);
        }
    }
}

/// A button of the window: the page's main one filled with the primary colour, the others outlined.
pub fn button(label: &str, primary: bool, p: &Palette) -> egui::Button<'static> {
    let text = RichText::new(label).size(14.0).color(if primary { p.on_primary } else { p.text });
    egui::Button::new(if primary { text.strong() } else { text })
        .fill(if primary { p.primary } else { p.bg })
        .stroke(Stroke::new(1.0, if primary { p.primary } else { p.line }))
        .corner_radius(CornerRadius::same(8))
        .min_size(Vec2::new(96.0, 36.0))
}

impl Window {
    /// After a failure: opens the old version (it says the update did not go in) and closes.
    fn leave_failed(&self, ctx: &egui::Context, failure: &Failure) {
        self.shared.leave(&self.finish, &Err(failure.clone()));
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn retry(&self, ctx: &egui::Context) {
        self.shared.set(Stage::Checking);
        if !self.shared.start(&self.finish, ctx, false) {
            self.shared.set(Stage::Failed(Failure::NotStarted("không tạo được luồng cài đặt".into())));
        }
    }
}

impl eframe::App for Window {
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &root.ctx().clone();
        let stage = self.shared.stage();
        let failure = match &stage {
            Stage::Failed(failure) => Some(failure.clone()),
            _ => None,
        };
        // Closing is allowed only once nothing is under way: the installer must not be left half done.
        if ctx.input(|i| i.viewport().close_requested()) {
            if let Some(failure) = &failure {
                self.leave_failed(ctx, failure);
            } else if !self.shared.left.load(Ordering::SeqCst) {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
        }
        let dark = ctx.theme() == egui::Theme::Dark;
        let p = palette(self.brand, dark);
        let frame = egui::Frame::new().fill(p.bg).stroke(Stroke::new(1.0, p.line)).inner_margin(Margin::ZERO);
        let mut action = None;
        egui::CentralPanel::default().frame(frame).show(root, |ui| {
            // The title bar: drag to move; minimize; close only when nothing is under way.
            if title_bar(ui, &format!("Cập nhật {}", self.brand.name), &p, failure.is_some()) {
                action = Some("open-old");
            }

            egui::Frame::new().inner_margin(Margin { left: 32, right: 32, top: 6, bottom: 20 }).show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                word_mark(ui, self.brand, self.logo.as_ref(), &p);
                ui.add_space(10.0);
                let name = self.brand.name;
                let (title, step, busy, icon): (String, String, bool, Option<Color32>) = match &stage {
                    Stage::Closing => (format!("Đang cập nhật {name}"), format!("Đang đóng {name}…"), true, None),
                    Stage::Checking => (format!("Đang cập nhật {name}"), "Đang kiểm tra gói cập nhật…".into(), true, None),
                    Stage::Permission => ("Cho phép cài đặt".into(), "Đang chờ Windows cho phép…".into(), true, Some(p.primary)),
                    Stage::Installing { step, .. } => (format!("Đang cài đặt {name}"), step.label().into(), false, None),
                    Stage::Done => ("Đã cập nhật xong".into(), format!("Đang mở lại {name}…"), false, Some(p.ok)),
                    Stage::Failed(_) => ("Chưa cập nhật được".into(), String::new(), false, Some(p.warn)),
                };
                let mark = match &stage {
                    Stage::Done => "✔",
                    Stage::Failed(_) => "!",
                    _ => "i",
                };
                heading(ui, &title, icon.map(|color| (color, mark)), &p);
                // From which version to which.
                let to = version_of(&self.finish.msi).unwrap_or_else(|| "bản mới".into());
                egui::Frame::new().fill(p.soft).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(10, 3)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(self.brand.version).size(13.0).color(p.muted));
                        ui.label(RichText::new("→").size(13.0).color(p.muted));
                        ui.label(RichText::new(to).size(13.0).strong().color(p.text));
                    });
                });
                match &failure {
                    Some(failure) => {
                        ui.add_space(10.0);
                        egui::Frame::new()
                            .fill(p.soft)
                            .corner_radius(CornerRadius::same(8))
                            .stroke(Stroke::new(0.0, p.warn))
                            .inner_margin(Margin::symmetric(12, 10))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(RichText::new(failure.message(name, self.brand.version)).size(13.5).color(p.text));
                            });
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            if failure.retryable() && ui.add(button("Thử lại", true, &p)).clicked() {
                                action = Some("retry");
                            }
                            if ui.add(button(&format!("Mở lại {name}"), !failure.retryable(), &p)).clicked() {
                                action = Some("open-old");
                            }
                        });
                    }
                    None => {
                        ui.add_space(14.0);
                        let color = if stage == Stage::Done { p.ok } else { p.primary };
                        let fraction = match &stage {
                            _ if busy => None,
                            Stage::Installing { percent, .. } => Some(f32::from(*percent) / 100.0),
                            _ => Some(1.0),
                        };
                        progress_bar(ui, &p, color, fraction);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(step).size(13.0).color(p.muted));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let percent = match &stage {
                                    Stage::Installing { percent, .. } => format!("{percent}%"),
                                    Stage::Done => "100%".into(),
                                    _ => String::new(),
                                };
                                ui.label(RichText::new(percent).size(13.0).strong().color(p.text));
                            });
                        });
                        if stage == Stage::Permission {
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("Windows sẽ hỏi quyền cho “Windows Installer”. Chọn “Có” (Yes) để cài bản mới.")
                                    .size(13.5)
                                    .color(p.muted),
                            );
                        }
                        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                            ui.label(
                                RichText::new("Không tắt máy trong lúc cập nhật. Tệp, bản vẽ và dữ liệu của bạn được giữ nguyên.")
                                    .size(12.5)
                                    .color(p.muted),
                            );
                        });
                    }
                }
            });
        });
        match (action, &failure) {
            (Some("retry"), _) => self.retry(ctx),
            (Some("open-old"), Some(failure)) => self.leave_failed(ctx, failure),
            _ => {}
        }
    }
}
