//! The uninstall window: what Settings ▸ Apps ▸ Uninstall shows for UbotCAD, in UbotCAD's own look (that of the update window,
//! `update_window.rs`), instead of Windows Installer's grey "Are you sure…" box and progress bar. It asks first; then Windows
//! asks for permission (the prompt names Windows Installer), Windows Installer removes UbotCAD with no window of its own while
//! the bar follows its log, and the window says it is done, or why not with "Thử lại" and "Đóng". See `uninstall.rs`.
//!
//! Drawn with Microsoft's software renderer (WARP), as the update window. When no window can open, [`run`] says so and the
//! caller runs Windows Installer's own uninstall instead. When the window goes away while Windows Installer runs, [`run`] waits
//! for it.

use crate::uninstall::{self, CANCELLED, Failure, Work};
use crate::update_progress::{self, LogProgress, Step};
use crate::update_window::{Brand, MIN_HEIGHT, Palette, WIDTH, button, fit, flow, heading, palette, progress_bar, steady, title_bar, word_mark};
use eframe::egui::{self, Align, CornerRadius, Layout, Margin, RichText, Stroke, ViewportCommand};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

/// The removal button's red: removing is not undone, so it does not look like the update's go-ahead.
const DANGER: egui::Color32 = egui::Color32::from_rgb(0xC4, 0x2B, 0x1C);

/// Where the uninstall is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Asking whether to uninstall.
    Confirm,
    /// Windows is asking for permission (the UAC prompt is up).
    Permission,
    /// Windows Installer is at work: how far, 0 to 100, and the step it is on.
    Removing { percent: u8, step: Step },
    /// Gone; `restart` when Windows must restart to remove the last files.
    Done { restart: bool },
    /// Not uninstalled: why.
    Failed(Failure),
}

impl Stage {
    /// Whether Windows Installer may be running: the window cannot be closed then.
    fn busy(&self) -> bool {
        matches!(self, Stage::Permission | Stage::Removing { .. })
    }

    /// What the program exits with when the window closes at this stage.
    fn exit_code(&self) -> i32 {
        match self {
            Stage::Done { .. } => 0,
            Stage::Failed(failure) => failure.exit_code(),
            Stage::Confirm | Stage::Permission | Stage::Removing { .. } => CANCELLED,
        }
    }
}

/// What a click on the page asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// "Gỡ cài đặt", or "Thử lại" after a failure.
    Uninstall,
    /// "Huỷ", "Đóng", or the title bar's close.
    Close,
}

/// What the window and the thread that uninstalls share.
struct Shared {
    stage: Mutex<Stage>,
    /// The thread that uninstalls (the latest attempt's).
    worker: Mutex<Option<JoinHandle<()>>>,
    /// Set once the window has opened: closing it after that is the user's answer, not a reason to fall back.
    shown: AtomicBool,
}

impl Shared {
    fn stage(&self) -> Stage {
        self.stage.lock().map(|s| s.clone()).unwrap_or(Stage::Confirm)
    }

    fn set(&self, stage: Stage) {
        if let Ok(mut now) = self.stage.lock() {
            *now = stage;
        }
    }

    /// Starts an attempt on a thread of its own.
    fn start(self: &Arc<Self>, code: &str, log: PathBuf, ctx: &egui::Context) -> bool {
        self.set(Stage::Permission);
        let (shared, code, ctx) = (Arc::clone(self), code.to_owned(), ctx.clone());
        let spawned = std::thread::Builder::new().name("ubotcad-uninstall".into()).spawn(move || attempt(&shared, &code, &log, &ctx));
        match spawned {
            Ok(handle) => {
                if let Ok(mut worker) = self.worker.lock() {
                    *worker = Some(handle);
                }
                true
            }
            Err(_) => {
                self.set(Stage::Failed(Failure::NotStarted("không tạo được luồng gỡ cài đặt".into())));
                false
            }
        }
    }
}

/// One attempt: Windows asks for permission, Windows Installer removes UbotCAD, the window follows it.
fn attempt(shared: &Shared, code: &str, log: &std::path::Path, ctx: &egui::Context) {
    let set = |stage: Stage| {
        shared.set(stage);
        ctx.request_repaint();
    };
    let on = |stage: update_progress::Stage| match stage {
        update_progress::Stage::Permission => set(Stage::Permission),
        update_progress::Stage::Installing { percent, step } => set(Stage::Removing { percent, step }),
        _ => {}
    };
    let result = crate::self_update::run_msiexec_elevated(&uninstall::msiexec_parameters(code, log), log, LogProgress::uninstall(), &on)
        .map_err(Failure::from)
        .and_then(uninstall::outcome);
    set(match result {
        Ok(restart) => Stage::Done { restart },
        Err(failure) => Stage::Failed(failure),
    });
}

/// Runs the uninstall window for `code` (a checked product code), working in `work`: the program's exit code once it is closed,
/// or none when no window could open (nothing was done then).
pub fn run(brand: &'static Brand, code: &str, work: &Work) -> Option<i32> {
    let shared = Arc::new(Shared { stage: Mutex::new(Stage::Confirm), worker: Mutex::new(None), shown: AtomicBool::new(false) });
    let icon = eframe::icon_data::from_png_bytes(brand.icon_png).ok();
    let title = title(brand);
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(title.clone())
        .with_inner_size([WIDTH, MIN_HEIGHT])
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
        // Whatever eframe keeps goes in the uninstall's own folder, which goes once the uninstall is over.
        persistence_path: Some(work.dir.join("uninstall-window.ron")),
        ..Default::default()
    };
    #[cfg(target_os = "windows")]
    {
        crate::graphics::configure(&mut options, None, None);
        crate::graphics::use_software_renderer(&mut options);
    }
    let (app_shared, code_owned, log) = (Arc::clone(&shared), code.to_owned(), work.log());
    let opened = eframe::run_native(
        &title,
        options,
        Box::new(move |cc| {
            let ctx = cc.egui_ctx.clone();
            // egui's own fonts lack most Vietnamese letters: the main window's fonts.
            cadcraft_ui_egui::theme::install_fonts(&ctx, "vi");
            steady(&ctx);
            let logo = logo(&ctx, brand);
            app_shared.shown.store(true, Ordering::SeqCst);
            Ok(Box::new(Window { brand, shared: app_shared, code: code_owned, log, logo }))
        }),
    );
    if !shared.shown.load(Ordering::SeqCst) {
        if let Err(e) = &opened {
            eprintln!("UbotCAD uninstall window: {e}");
        }
        return None;
    }
    // The window went while Windows Installer ran (or before the prompt was answered): wait for it.
    let worker = shared.worker.lock().ok().and_then(|mut w| w.take());
    if let Some(worker) = worker
        && shared.stage().busy()
    {
        let _ = worker.join();
    }
    Some(shared.stage().exit_code())
}

/// The window's title.
fn title(brand: &Brand) -> String {
    format!("Gỡ cài đặt {}", brand.name)
}

/// The product's icon as a texture, for the word mark.
fn logo(ctx: &egui::Context, brand: &Brand) -> Option<egui::TextureHandle> {
    let icon = eframe::icon_data::from_png_bytes(brand.icon_png).ok()?;
    let image = egui::ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba);
    Some(ctx.load_texture("brand", image, egui::TextureOptions::LINEAR))
}

struct Window {
    brand: &'static Brand,
    shared: Arc<Shared>,
    code: String,
    log: PathBuf,
    logo: Option<egui::TextureHandle>,
}

impl eframe::App for Window {
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        let stage = self.shared.stage();
        // Closing is allowed only once nothing is under way: Windows Installer must not be left half done.
        if ctx.input(|i| i.viewport().close_requested()) && stage.busy() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        let p = palette(self.brand, ctx.theme() == egui::Theme::Dark);
        let frame = egui::Frame::new().fill(p.bg).stroke(Stroke::new(1.0, p.line)).inner_margin(Margin::ZERO);
        let mut action = None;
        let mut needed = MIN_HEIGHT;
        egui::CentralPanel::default().frame(frame).show(root, |ui| {
            (action, needed) = page(ui, self.brand, self.logo.as_ref(), &stage, &p);
        });
        fit(&ctx, needed);
        match action {
            Some(Action::Uninstall) if !stage.busy() => {
                self.shared.start(&self.code, self.log.clone(), &ctx);
            }
            Some(Action::Close) if !stage.busy() => ctx.send_viewport_cmd(ViewportCommand::Close),
            _ => {}
        }
    }
}

/// The window's page at `stage`, and what was clicked; the height the window needs ([`flow`]).
pub fn page(ui: &mut egui::Ui, brand: &Brand, logo: Option<&egui::TextureHandle>, stage: &Stage, p: &Palette) -> (Option<Action>, f32) {
    let mut action = None;
    let name = brand.name;
    if title_bar(ui, &title(brand), p, !stage.busy()) {
        action = Some(Action::Close);
    }
    let (title, icon) = match stage {
        Stage::Confirm => (format!("Gỡ cài đặt {name}"), None),
        Stage::Permission => ("Cho phép gỡ cài đặt".into(), Some((p.primary, "i"))),
        Stage::Removing { .. } => (format!("Đang gỡ cài đặt {name}"), None),
        Stage::Done { .. } => ("Đã gỡ cài đặt xong".into(), Some((p.ok, "✔"))),
        Stage::Failed(_) => (format!("Chưa gỡ được {name}"), Some((p.warn, "!"))),
    };
    let note = |ui: &mut egui::Ui, text: &str| {
        ui.add_space(10.0);
        egui::Frame::new().fill(p.soft).corner_radius(CornerRadius::same(8)).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(text).size(13.5).color(p.text));
        });
    };
    let needed = flow(
        ui,
        |ui| {
            word_mark(ui, brand, logo, p);
            ui.add_space(10.0);
            heading(ui, &title, icon, p);
            // The version being removed.
            egui::Frame::new().fill(p.soft).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(10, 3)).show(ui, |ui| {
                ui.label(RichText::new(format!("Phiên bản {}", brand.version)).size(13.0).color(p.muted));
            });
            match stage {
                Stage::Confirm => note(ui, &format!("{name} sẽ được gỡ khỏi máy này. Các bản vẽ và tệp của bạn không bị xoá.")),
                Stage::Done { restart } => note(ui, &uninstall::done_message(name, *restart)),
                Stage::Failed(failure) => note(ui, &failure.message(name)),
                Stage::Permission | Stage::Removing { .. } => {
                    ui.add_space(14.0);
                    let (fraction, step, percent) = match stage {
                        Stage::Removing { percent, step } => (Some(f32::from(*percent) / 100.0), step.label(), format!("{percent}%")),
                        _ => (None, "Windows đang hỏi quyền gỡ cài đặt…", String::new()),
                    };
                    progress_bar(ui, p, p.primary, fraction);
                    ui.horizontal(|ui| {
                        ui.add(egui::Label::new(RichText::new(step).size(13.0).color(p.muted)).wrap());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(percent).size(13.0).strong().color(p.text));
                        });
                    });
                    if *stage == Stage::Permission {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("Windows sẽ hỏi quyền cho “{name}”. Chọn “Có” (Yes) để gỡ {name}.")).size(13.5).color(p.muted),
                        );
                    }
                }
            }
        },
        |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            match stage {
                Stage::Confirm => {
                    ui.horizontal_wrapped(|ui| {
                        if ui.add(button("Gỡ cài đặt", true, p).fill(DANGER).stroke(Stroke::new(1.0, DANGER))).clicked() {
                            action = Some(Action::Uninstall);
                        }
                        if ui.add(button("Huỷ", false, p)).clicked() {
                            action = Some(Action::Close);
                        }
                    });
                }
                Stage::Done { .. } => {
                    if ui.add(button("Đóng", true, p)).clicked() {
                        action = Some(Action::Close);
                    }
                }
                Stage::Failed(_) => {
                    ui.horizontal_wrapped(|ui| {
                        if ui.add(button("Thử lại", true, p)).clicked() {
                            action = Some(Action::Uninstall);
                        }
                        if ui.add(button("Đóng", false, p)).clicked() {
                            action = Some(Action::Close);
                        }
                    });
                }
                Stage::Permission | Stage::Removing { .. } => {
                    ui.label(RichText::new(UNINSTALL_FOOT).size(12.5).color(p.muted));
                }
            }
        },
    );
    (action, needed)
}

/// The foot of the uninstall window's pages while it works: what not to do meanwhile.
pub const UNINSTALL_FOOT: &str = "Không tắt máy trong lúc gỡ cài đặt. Các bản vẽ và tệp của bạn không bị xoá.";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update_window::UBOTCAD;
    use eframe::egui::Vec2;
    use egui_kittest::{Harness, kittest::Queryable};

    /// The window's page at `stage`, laid out at the size the window takes for it ([`fit`]: drawn once at 500 × 330 to
    /// measure it), and what a click there asked for.
    fn harness(stage: Stage) -> Harness<'static, Option<Action>> {
        let needed = std::rc::Rc::new(std::cell::Cell::new(MIN_HEIGHT));
        let draw = |size: Vec2| {
            let (stage, needed) = (stage.clone(), std::rc::Rc::clone(&needed));
            let mut texture = None;
            let mut h = Harness::builder().with_size(size).build_ui_state(
                move |ui, clicked: &mut Option<Action>| {
                    let p = palette(&UBOTCAD, false);
                    let frame = egui::Frame::new().fill(p.bg).stroke(Stroke::new(1.0, p.line)).inner_margin(Margin::ZERO);
                    let texture = texture.get_or_insert_with(|| logo(ui.ctx(), &UBOTCAD));
                    egui::CentralPanel::default().frame(frame).show(ui, |ui| {
                        let (action, height) = page(ui, &UBOTCAD, texture.as_ref(), &stage, &p);
                        needed.set(height);
                        if let Some(action) = action {
                            *clicked = Some(action);
                        }
                    });
                },
                None,
            );
            cadcraft_ui_egui::theme::install_fonts(&h.ctx, "vi");
            h.run_steps(3);
            h
        };
        drop(draw(Vec2::new(WIDTH, MIN_HEIGHT)));
        draw(crate::update_window::window_size(needed.get(), None))
    }

    /// Every page, at the size the window takes for it, has its foot (the buttons, or the line not to turn the PC off) whole
    /// inside the window (the 02/12 report: the window cut off).
    #[test]
    fn every_page_is_on_screen_whole_at_the_size_it_asks_for() {
        let pages = [
            (Stage::Confirm, "Huỷ"),
            (Stage::Permission, UNINSTALL_FOOT),
            (Stage::Removing { percent: 47, step: Step::DeletingFiles }, UNINSTALL_FOOT),
            (Stage::Done { restart: true }, "Đóng"),
            (Stage::Failed(Failure::Installer(1603)), "Đóng"),
        ];
        for (stage, last) in pages {
            let h = harness(stage.clone());
            let size = h.ctx.content_rect().size();
            let rect = h.get_by_label(last).rect();
            eprintln!("{stage:?}: window {size:?}, foot ends at {}", rect.bottom());
            assert!(rect.bottom() <= size.y && rect.right() <= size.x, "{stage:?}: the foot ends at {rect:?} in a window {size:?}");
        }
    }

    /// With `UBOTCAD_UNINSTALL_SHOTS` set to a folder, each page is saved there as a PNG, to look at. Run those with
    /// `--test-threads=1`: several wgpu renderers made at once on different threads can crash the D3D12 driver.
    fn shot(h: &mut Harness<'static, Option<Action>>, name: &str) {
        if let Some(dir) = std::env::var_os("UBOTCAD_UNINSTALL_SHOTS") {
            let path = std::path::Path::new(&dir).join(format!("uninstall-{name}.png"));
            h.render().unwrap().save(path).unwrap();
        }
    }

    #[test]
    fn the_window_asks_first_and_says_drawings_stay() {
        let mut h = harness(Stage::Confirm);
        assert!(h.query_by_label("Gỡ cài đặt UbotCAD").is_some());
        assert!(h.query_by_label("UbotCAD sẽ được gỡ khỏi máy này. Các bản vẽ và tệp của bạn không bị xoá.").is_some());
        shot(&mut h, "1-confirm");
        h.get_by_label("Gỡ cài đặt").click();
        h.run_steps(2);
        assert_eq!(*h.state(), Some(Action::Uninstall));

        let mut h = harness(Stage::Confirm);
        h.get_by_label("Huỷ").click();
        h.run_steps(2);
        assert_eq!(*h.state(), Some(Action::Close));
        assert_eq!(Stage::Confirm.exit_code(), CANCELLED);
    }

    #[test]
    fn while_windows_asks_and_removes_the_window_says_so_and_cannot_be_closed() {
        let mut h = harness(Stage::Permission);
        assert!(h.query_by_label("Cho phép gỡ cài đặt").is_some());
        assert!(h.query_by_label("Windows đang hỏi quyền gỡ cài đặt…").is_some());
        assert!(h.query_by_label("Huỷ").is_none() && h.query_by_label("Đóng").is_none());
        shot(&mut h, "2-permission");
        assert!(Stage::Permission.busy());

        let mut h = harness(Stage::Removing { percent: 47, step: Step::DeletingFiles });
        assert!(h.query_by_label("Đang gỡ cài đặt UbotCAD").is_some());
        assert!(h.query_by_label("Đang xoá tệp chương trình…").is_some());
        assert!(h.query_by_label("47%").is_some());
        shot(&mut h, "3-removing");
        assert!(Stage::Removing { percent: 0, step: Step::PreparingRemoval }.busy());
    }

    #[test]
    fn the_done_page_says_ubotcad_is_gone_and_when_to_restart() {
        let mut h = harness(Stage::Done { restart: false });
        assert!(h.query_by_label("Đã gỡ UbotCAD khỏi máy.").is_some());
        shot(&mut h, "4-done");
        h.get_by_label("Đóng").click();
        h.run_steps(2);
        assert_eq!(*h.state(), Some(Action::Close));
        assert_eq!(Stage::Done { restart: false }.exit_code(), 0);

        let mut h = harness(Stage::Done { restart: true });
        assert!(h.query_by_label("Đã gỡ UbotCAD khỏi máy. Hãy khởi động lại máy để xoá hết các tệp còn lại.").is_some());
        shot(&mut h, "5-done-restart");
    }

    #[test]
    fn a_failure_says_why_and_offers_to_try_again() {
        let mut h = harness(Stage::Failed(Failure::Declined));
        assert!(h.query_by_label("Chưa gỡ được UbotCAD").is_some());
        assert!(h.query_by_label("Windows chưa được cho phép gỡ cài đặt. UbotCAD vẫn còn trên máy.").is_some());
        shot(&mut h, "6-declined");
        h.get_by_label("Thử lại").click();
        h.run_steps(2);
        assert_eq!(*h.state(), Some(Action::Uninstall));

        let mut h = harness(Stage::Failed(Failure::Installer(1603)));
        assert!(h.query_by_label("Trình cài đặt của Windows dừng với mã 1603. UbotCAD vẫn còn trên máy.").is_some());
        shot(&mut h, "7-failed");
        h.get_by_label("Đóng").click();
        h.run_steps(2);
        assert_eq!(*h.state(), Some(Action::Close));
        assert_eq!(Stage::Failed(Failure::Installer(1603)).exit_code(), 1603);
        assert_eq!(Stage::Failed(Failure::Busy).exit_code(), 1618);
    }
}
