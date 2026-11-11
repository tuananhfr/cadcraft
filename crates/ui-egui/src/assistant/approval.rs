//! An approval card: what the assistant's tool call would do, and the user's three explicit
//! answers. No answer is preselected or focused, so a stray Enter cannot decide.

use egui::{RichText, Stroke};

use super::model::{Approval, ApprovalDecision};

/// The longest argument text shown on a card.
const MAX_ARGS: usize = 600;

/// Draws `approval`; the answer the user clicked this frame.
pub(super) fn card(ui: &mut egui::Ui, approval: &Approval) -> Option<ApprovalDecision> {
    let t = crate::theme::Tokens::get();
    let mut decision = None;
    egui::Frame::NONE.fill(t.field).stroke(Stroke::new(1.0, t.accent)).corner_radius(4.0).inner_margin(8.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(crate::tf!("Trợ lý cần bạn cho phép chạy {tool}.", tool = approval.tool)).strong()).wrap());
        for (label, value) in &approval.details {
            ui.add(egui::Label::new(format!("{label}: {value}")).wrap());
        }
        if approval.details.is_empty() && !approval.args.is_empty() {
            let args: String = approval.args.chars().take(MAX_ARGS).collect();
            ui.add(egui::Label::new(RichText::new(args).monospace().color(t.text_dim)).wrap());
        }
        ui.add_space(4.0);
        // Four-eyes: only another person decides, so the requester gets no buttons.
        if approval.awaiting_reviewer {
            ui.add(egui::Label::new(RichText::new(crate::tl!("Đang chờ người duyệt")).color(t.text_dim)).wrap());
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button(RichText::new(crate::tl!("Cho phép")).strong()).clicked() {
                decision = Some(ApprovalDecision::Allow);
            }
            if approval.always_allowed && ui.button(crate::tl!("Luôn cho phép")).clicked() {
                decision = Some(ApprovalDecision::AlwaysAllow);
            }
            if ui.button(crate::tl!("Từ chối")).clicked() {
                decision = Some(ApprovalDecision::Deny);
            }
        });
    });
    decision
}

/// The short confirmation shown after an answer.
pub(super) fn confirmation(decision: ApprovalDecision) -> &'static str {
    match decision {
        ApprovalDecision::Allow => crate::tl!("Đã cho phép."),
        ApprovalDecision::AlwaysAllow => crate::tl!("Đã cho phép, không hỏi lại công cụ này."),
        ApprovalDecision::Deny => crate::tl!("Đã từ chối."),
    }
}
