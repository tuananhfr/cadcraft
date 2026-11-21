//! A `delegate` call: one row per task. A running task shows its agent, its last steps and the
//! time so far; an ended one its status and duration, and a click shows its answer.

use std::collections::HashSet;
use std::rc::Rc;

use egui::{RichText, Sense, vec2};

use super::markdown::{self, Block};
use super::model::{DelegateCard, DelegateStatus, DelegateTask, StepStatus};

/// Steps a running task shows; older ones count in "{n} bước".
const SHOWN_STEPS: usize = 4;

/// `m:ss` under one hour, `h:mm:ss` from one hour.
pub(super) fn elapsed(ms: u64) -> String {
    let seconds = ms / 1000;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

/// The web's words for an ended task.
fn status_word(status: &DelegateStatus) -> &'static str {
    match status {
        DelegateStatus::Running => "",
        DelegateStatus::Completed => crate::tl!("xong"),
        DelegateStatus::Partial(reason) => match reason.as_deref() {
            Some("quota") => crate::tl!("dở (hết hạn mức)"),
            Some("loop_guard") => crate::tl!("dở (lặp lỗi)"),
            Some("connectivity") => crate::tl!("dở (mất kết nối)"),
            _ => crate::tl!("dở"),
        },
        DelegateStatus::NeedsInput => crate::tl!("cần thông tin"),
        DelegateStatus::Failed => crate::tl!("lỗi"),
        DelegateStatus::Interrupted => crate::tl!("bị dừng"),
    }
}

fn step_line(tool: &str, status: StepStatus) -> String {
    let symbol = match status {
        StepStatus::Running => "…",
        StepStatus::Done => "✓",
        StepStatus::Error => "✕",
    };
    format!("{tool} {symbol}")
}

/// The card; returns the task whose row was clicked. `open` holds the (call id, task) rows whose
/// answer shows.
pub(super) fn show(
    ui: &mut egui::Ui,
    card: &DelegateCard,
    now_ms: u64,
    open: &HashSet<(String, usize)>,
    mut parsed: impl FnMut(&str) -> Rc<Vec<Block>>,
) -> Option<usize> {
    let t = crate::theme::Tokens::get();
    let mut clicked = None;
    egui::Frame::NONE.stroke(egui::Stroke::new(1.0, t.border)).corner_radius(4.0).inner_margin(6.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        for (index, task) in card.tasks.iter().enumerate() {
            ui.push_id(index, |ui| {
                if task.status == DelegateStatus::Running {
                    running(ui, task, now_ms);
                } else if ended(ui, task) {
                    clicked = Some(index);
                }
                if task.status != DelegateStatus::Running && open.contains(&(card.call_id.clone(), index)) && !task.answer.is_empty() {
                    egui::Frame::NONE.fill(t.field).corner_radius(3.0).inner_margin(6.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        markdown::show(ui, &parsed(&task.answer));
                    });
                }
            });
        }
    });
    clicked
}

fn running(ui: &mut egui::Ui, task: &DelegateTask, now_ms: u64) {
    let t = crate::theme::Tokens::get();
    let who = match &task.region {
        Some(region) => format!("{} · {region}", task.agent),
        None => task.agent.clone(),
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add(egui::Spinner::new().size(10.0));
        ui.add(egui::Label::new(RichText::new(crate::tf!("Đang giao cho {agent}…", agent = who)).small().color(t.text)).wrap());
        let first = task.steps.len().saturating_sub(SHOWN_STEPS);
        for (tool, status) in &task.steps[first..] {
            let color = if *status == StepStatus::Error { t.warn } else { t.text_dim };
            ui.add(egui::Label::new(RichText::new(step_line(tool, *status)).small().color(color)));
        }
        if task.steps.len() > SHOWN_STEPS {
            ui.add(egui::Label::new(RichText::new(crate::tf!("{n} bước", n = task.steps.len())).small().color(t.text_dim)));
        }
        if let Some(started) = task.started_ms {
            ui.add(egui::Label::new(RichText::new(elapsed(now_ms.saturating_sub(started))).small().color(t.text_dim)));
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        }
    });
}

/// The ended row; true when it was clicked.
fn ended(ui: &mut egui::Ui, task: &DelegateTask) -> bool {
    let t = crate::theme::Tokens::get();
    let mut line = format!("{}: {}", task.agent, status_word(&task.status));
    if let Some(ms) = task.elapsed_ms {
        line = crate::tf!("{line} sau {time}", line = line, time = elapsed(ms));
    }
    if !task.steps.is_empty() {
        line = crate::tf!("{line} · {n} bước", line = line, n = task.steps.len());
    }
    let color = match task.status {
        DelegateStatus::Completed => t.text,
        DelegateStatus::Failed => t.warn,
        _ => t.text_dim,
    };
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (dot, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
        ui.painter().circle_filled(dot.center(), 3.5, color);
        let label = egui::Label::new(RichText::new(line).small().color(color)).wrap();
        clicked = if task.answer.is_empty() {
            ui.add(label);
            false
        } else {
            ui.add(label.sense(Sense::click())).on_hover_text(crate::tl!("Bấm để xem câu trả lời")).clicked()
        };
    });
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elapsed_formats() {
        assert_eq!(elapsed(42_000), "0:42");
        assert_eq!(elapsed(102_000), "1:42");
        assert_eq!(elapsed(3_725_000), "1:02:05");
    }
}
