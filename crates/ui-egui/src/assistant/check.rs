//! The two cards of a drafter chat that the system writes, not the assistant: the record of a turn
//! (pi-core's ledger) and the independent check's report, with the marks that check left on the
//! drawing ([`CadApp::ai_checks`]).

use egui::{RichText, Sense, Stroke};

use super::AssistantHost;
use super::model::{CheckReport, CheckStatus, IndependentCheck, Ledger, LedgerCheckStatus, Verdict};
use crate::{AiCheckMarks, CadApp};

/// What "Sửa các mục không đạt" sends, as an ordinary user message.
pub const FIX_FAILED: &str = "Sửa các mục KHÔNG ĐẠT trong báo cáo kiểm tra độc lập.";
/// As pi-core's text of a ledger: refusals and checks past these are counted, not listed.
const SHOWN_REFUSALS: usize = 5;
const SHOWN_CHECKS: usize = 5;

/// What the user did on a check card this frame that changes the app.
pub(super) enum Action {
    /// Go to tab `uid` and zoom to mark `index` of its check.
    Mark { uid: u64, index: usize },
    /// "Bỏ đánh dấu": the check's marks go from tab `uid`.
    Unmark(u64),
}

fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let t = crate::theme::Tokens::get();
    egui::Frame::NONE.fill(t.field).stroke(Stroke::new(1.0, t.border)).corner_radius(4.0).inner_margin(8.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
}

fn line(ui: &mut egui::Ui, text: &str, warn: bool) {
    let t = crate::theme::Tokens::get();
    ui.add(egui::Label::new(RichText::new(text).color(if warn { t.warn } else { t.text })).wrap());
}

/// The record of one turn, line by line as pi-core writes it; (text, in the warning colour).
fn ledger_lines(ledger: &Ledger) -> Vec<(String, bool)> {
    let mut lines = Vec::new();
    let ok = ledger.writes.iter().filter(|write| write.ok).count();
    let refused: Vec<_> = ledger.writes.iter().filter(|write| !write.ok).collect();
    if ledger.writes.is_empty() {
        lines.push((crate::tl!("Lệnh sửa bản vẽ: không có").to_owned(), false));
    } else {
        lines.push((crate::tf!("Lệnh sửa bản vẽ: {a} thành công, {b} bị từ chối", a = ok, b = refused.len()), false));
        for write in refused.iter().take(SHOWN_REFUSALS) {
            lines.push((format!("– {}: {}", write.tool, write.refusal.as_deref().unwrap_or_default()), false));
        }
        if refused.len() > SHOWN_REFUSALS {
            lines.push((crate::tf!("– … và {n} lệnh khác", n = refused.len() - SHOWN_REFUSALS), false));
        }
    }
    if ledger.checks.is_empty() {
        lines.push((crate::tl!("Kiểm tra: không có").to_owned(), false));
    }
    let first = ledger.checks.len().saturating_sub(SHOWN_CHECKS);
    for (i, check) in ledger.checks.iter().enumerate().skip(first) {
        let label = match check.status {
            LedgerCheckStatus::Passed => crate::tl!("đạt"),
            LedgerCheckStatus::Findings => crate::tl!("có lỗi"),
            LedgerCheckStatus::NotChecked => crate::tl!("KHÔNG KIỂM ĐƯỢC GÌ"),
            LedgerCheckStatus::Error => crate::tl!("lệnh kiểm tra lỗi"),
        };
        let text =
            crate::tf!("Kiểm tra {i}: {label}, {checked} đối tượng, {scope}", i = i + 1, label = label, checked = check.checked, scope = check.scope);
        lines.push((text, check.status == LedgerCheckStatus::NotChecked));
    }
    if ok > 0 {
        lines.push(if ledger.wrote_after_last_check {
            (crate::tl!("Sửa sau lần kiểm cuối: có (chưa kiểm sau lần sửa cuối)").to_owned(), true)
        } else {
            (crate::tl!("Sửa sau lần kiểm cuối: không").to_owned(), false)
        });
    }
    let independent = match ledger.independent {
        IndependentCheck::Started => crate::tl!("đã bắt đầu"),
        IndependentCheck::Skipped => crate::tl!("không chạy vì lượt này không sửa bản vẽ"),
        IndependentCheck::Off => crate::tl!("đang tắt cho chat này"),
        IndependentCheck::NotRun => crate::tl!("không chạy"),
    };
    lines.push((crate::tf!("Kiểm tra độc lập: {text}", text = independent), false));
    lines
}

/// The system's record of one turn, after the turn's answer.
pub(super) fn ledger_card(ui: &mut egui::Ui, ledger: &Ledger) {
    card(ui, |ui| {
        ui.add(egui::Label::new(RichText::new(crate::tl!("Bản ghi lượt này (do hệ thống lập)")).strong()).wrap());
        for (text, warn) in ledger_lines(ledger) {
            line(ui, &text, warn);
        }
    });
}

/// An independent check's card: running, not completed, or every row of its report. The latest
/// report has "Kiểm tra lại", and "Sửa các mục không đạt" while it is usable and has a failed row.
pub(super) fn check_card(
    ui: &mut egui::Ui,
    app: &CadApp,
    host: &dyn AssistantHost,
    report: &CheckReport,
    latest: bool,
    writable: bool,
) -> Option<Action> {
    let t = crate::theme::Tokens::get();
    let mut action = None;
    card(ui, |ui| {
        ui.add(egui::Label::new(RichText::new(crate::tl!("Kiểm tra độc lập")).strong()).wrap());
        match report.status {
            CheckStatus::Running => {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(10.0));
                    ui.add(egui::Label::new(RichText::new(crate::tl!("Đang kiểm tra…")).color(t.text_dim)).wrap());
                });
            }
            CheckStatus::Completed => rows(ui, report),
            CheckStatus::Failed | CheckStatus::Cancelled => line(ui, crate::tl!("Kiểm tra độc lập không hoàn tất."), true),
        }
        if let Some((uid, held)) = marks_of(app, &report.id) {
            ui.add_space(4.0);
            for (i, mark) in held.marks.iter().enumerate() {
                let row = egui::Label::new(RichText::new(format!("{}. {}", i + 1, mark.label)).small().color(t.warn)).sense(Sense::click()).wrap();
                if ui.add(row).clicked() {
                    action = Some(Action::Mark { uid, index: i });
                }
            }
            if ui.button(crate::tl!("Bỏ đánh dấu")).clicked() {
                action = Some(Action::Unmark(uid));
            }
        }
        if latest {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let again = egui::Button::new(crate::tl!("Kiểm tra lại"));
                if ui.add_enabled(writable && report.status != CheckStatus::Running, again).clicked() {
                    host.run_check();
                }
                if report.fixable() && ui.add_enabled(writable, egui::Button::new(crate::tl!("Sửa các mục không đạt"))).clicked() {
                    host.fix_failed();
                }
            });
        }
    });
    action
}

/// The tab holding check `id`'s marks, the tab in view first, with those marks.
fn marks_of<'a>(app: &'a CadApp, id: &str) -> Option<(u64, &'a AiCheckMarks)> {
    let in_view = app.session.state().ok().map(|st| st.uid);
    app.ai_checks
        .iter()
        .filter(|(_, held)| held.check == id && !held.marks.is_empty())
        .map(|(uid, held)| (*uid, held))
        .min_by_key(|(uid, _)| (Some(*uid) != in_view, *uid))
}

/// Every row in the order received, none folded away, then the totals.
fn rows(ui: &mut egui::Ui, report: &CheckReport) {
    let t = crate::theme::Tokens::get();
    if report.stale {
        line(ui, crate::tl!("Bản vẽ đã thay đổi sau khi kiểm tra bắt đầu."), true);
    }
    for (n, row) in report.rows.iter().enumerate() {
        ui.push_id(n, |ui| {
            let (verdict, color) = match row.verdict {
                Verdict::Pass => (crate::tl!("ĐẠT"), t.text),
                Verdict::Fail => (crate::tl!("KHÔNG ĐẠT"), t.warn),
                Verdict::Unchecked => (crate::tl!("CHƯA KIỂM ĐƯỢC"), t.warn),
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("{}.", n + 1)).color(t.text_dim));
                ui.label(RichText::new(verdict).strong().color(color));
                ui.add(egui::Label::new(RichText::new(&row.requirement).color(t.text)).wrap());
            });
            let evidence = match &row.at {
                Some(at) => crate::tf!("{evidence} (tại {at})", evidence = row.evidence, at = at),
                None => row.evidence.clone(),
            };
            ui.add(egui::Label::new(RichText::new(evidence).small().color(t.text_dim)).wrap());
        });
    }
    let count = |verdict: Verdict| report.rows.iter().filter(|row| row.verdict == verdict).count();
    let total = crate::tf!(
        "Tổng: {a} đạt, {b} không đạt, {c} chưa kiểm được.",
        a = count(Verdict::Pass),
        b = count(Verdict::Fail),
        c = count(Verdict::Unchecked)
    );
    line(ui, &total, false);
}

pub(super) fn apply(app: &mut CadApp, action: Action) {
    match action {
        Action::Mark { uid, index } => {
            if let Err(error) = crate::canvas::ai_marks::view_check_mark(app, uid, index) {
                app.set_status(error);
            }
        }
        // Only this button takes them away: Keep, Discard and new turns leave them.
        Action::Unmark(uid) => {
            app.ai_checks.remove(&uid);
        }
    }
}
