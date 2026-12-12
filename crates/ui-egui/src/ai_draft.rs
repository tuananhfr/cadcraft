//! Live Draft v1 in the window (UbotBuild Master V3 §25, ADR-V3-01): a pi-core agent turn's writes
//! stay a draft until a person applies or rejects it. The canvas shows a bar over the drawing,
//! "Bản nháp AI · N thay đổi", with Áp dụng / Từ chối ([`bar`]); saving, closing the drawing or
//! exiting with a draft waiting asks Áp dụng / Từ chối first ([`ask_window`]). Both reach the UI
//! commands `ui.aidraft.apply` and `ui.aidraft.reject` ([`route`]), which pi-core can never run.
//!
//! Apply keeps the turn as the ordinary undo step it already is; reject takes the AI's objects
//! back and keeps the person's own edits ([`CadApp::ai_turn_discard`]'s semantics). Each decision
//! is queued in [`CadApp::ai_draft_out`] for the host to tell pi-core and to audit.
//!
//! AI Draft v2 (pi-core's ADR-V3-02 §2): the canvas marks what the draft added, changed and removed
//! (`canvas::ai_draft_marks`), the "Bản nháp AI" panel ([`panel`]) lists it by kind with a check
//! box per change and per kind, "Áp dụng phần đã chọn" keeps the checked changes and takes the
//! rest back as one undo step ([`CadApp::ai_draft_apply_part`], `ui.aidraft.apply_selected`), and
//! Trước / Sau shows the drawing as it was before the draft or as it is
//! (`ui.aidraft.before`; edits are refused meanwhile, [`cadcraft_engine::Session::draft_before`]).

use std::collections::BTreeSet;

use egui::{Rect, RichText, Stroke, vec2};
use serde_json::{Value, json};

use cadcraft_engine::ai_turn::DiscardReport;
use cadcraft_engine::doc::Handle;
use cadcraft_engine::live_draft::scope::Scope;
use cadcraft_engine::live_draft::{Blocked, By, Decision, Report};

use crate::theme::Tokens;
use crate::{AiDraftDecided, AiTurnStatus, CadApp};

pub mod panel;
mod revision;

pub use revision::Revisions;

pub const APPLY: &str = "ui.aidraft.apply";
pub const REJECT: &str = "ui.aidraft.reject";
/// AI Draft v2: keep the checked changes (or `keep: [hex]`), take the rest back.
pub const APPLY_SELECTED: &str = "ui.aidraft.apply_selected";
/// AI Draft v2: show the drawing before the draft (`on: true`) or as it is.
pub const BEFORE: &str = "ui.aidraft.before";
/// AI Draft v2: open (or with `open: false` close) the "Bản nháp AI" panel.
pub const PANEL: &str = "ui.aidraft.panel";

/// What a partial apply did: the decision queued for pi-core, the changes the dependency closure
/// kept besides those asked for, and how many changes it took back.
#[derive(Clone, Debug, PartialEq)]
pub struct PartApplied {
    pub decided: AiDraftDecided,
    pub closure: Vec<Handle>,
    pub reverted: usize,
}

/// What waits on the person's answer about a draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Then {
    /// The save command (`qsave`, `saveas`…) to run again once the draft is decided.
    Save(String),
    /// The close in progress ([`CadApp::request_close`], Close All, exit) goes on.
    Close,
}

/// The question asked before a save or a close while tab `uid` holds a draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub uid: u64,
    pub then: Then,
}

fn no_draft() -> String {
    crate::tl!("Không có bản nháp AI nào chờ quyết định.").to_string()
}

impl CadApp {
    /// Tab `uid`'s drawing revision as pi-core sees it; None when no open tab has it.
    pub fn drawing_revision(&mut self, uid: u64) -> Option<u64> {
        self.revisions.of(&self.session.docs, uid)
    }

    /// Whether any open tab holds a draft that waits on a person.
    pub fn has_pending_drafts(&self) -> bool {
        self.ai_turns.iter().any(|turn| turn.draft_pending() && self.session.docs.iter().any(|doc| doc.uid == turn.uid))
    }

    /// The position in [`CadApp::ai_turns`] of tab `uid`'s draft that changed something; `ended`:
    /// only one whose turn is over.
    pub fn pending_draft(&self, uid: u64, ended: bool) -> Option<usize> {
        self.ai_turns.iter().position(|turn| turn.uid == uid && turn.draft_pending() && (!ended || turn.status != AiTurnStatus::Open))
    }

    /// Turn `index`'s draft as it stands now: what the bar shows and the `draft` frame carries.
    pub fn ai_draft_report(&mut self, index: usize) -> Option<Report> {
        let turn = self.ai_turns.get(index)?;
        let draft = turn.draft.as_ref()?;
        let diff = turn.ledger.summary();
        let settings = turn.ledger.outside_model() || (diff.is_empty() && !turn.ledger.added_layers().is_empty());
        let (uid, run, base) = (turn.uid, draft.turn.clone(), draft.base_revision);
        let revision = self.drawing_revision(uid)?;
        Some(Report::new(&run, &uid.to_string(), &base.to_string(), &revision.to_string(), &diff, settings))
    }

    /// Decides turn `index`'s draft and queues the decision for pi-core.
    pub fn ai_draft_decide(&mut self, index: usize, decision: Decision, by: By) -> Result<AiDraftDecided, String> {
        self.ai_draft_decide_with(index, decision, by).map(|(decided, _)| decided)
    }

    /// [`Self::ai_draft_decide`], with what a reject took back. A turn still drawing ends here: its
    /// later writes start a new draft of the same run.
    pub(crate) fn ai_draft_decide_with(
        &mut self,
        index: usize,
        decision: Decision,
        by: By,
    ) -> Result<(AiDraftDecided, Option<DiscardReport>), String> {
        let turn = self.ai_turns.get(index).ok_or_else(no_draft)?;
        let Some(draft) = turn.draft.clone() else { return Err(no_draft()) };
        let (uid, root, open) = (turn.uid, turn.root.clone(), turn.status == AiTurnStatus::Open);
        // The bar and the questions act on the tab in view; a reject must not end the user's command.
        if decision == Decision::Reject
            && self.session.state().is_ok_and(|st| st.uid == uid)
            && (self.session.running.is_some() || self.session.lisp_running())
        {
            return Err(crate::tl!("Kết thúc lệnh đang chạy rồi bấm Từ chối.").to_string());
        }
        self.end_draft_turn(index, uid, &root, open);
        let report = self.ai_draft_report(index).ok_or_else(no_draft)?;
        self.show_draft_after(uid);
        let taken = match decision {
            Decision::Apply => None,
            Decision::Reject => {
                let ledger = self.ai_turns.get(index).map(|turn| turn.ledger.clone()).ok_or_else(no_draft)?;
                Some(self.session.ai_turn_discard(uid, &ledger).map_err(|error| error.to_string())?)
            }
        };
        if index < self.ai_turns.len() {
            self.ai_turns.remove(index);
        }
        let revision = self.drawing_revision(uid).unwrap_or_default();
        let drawing_key = self.session.docs.iter().find(|doc| doc.uid == uid).and_then(|doc| doc.drawing().agent.key.clone());
        let decided = AiDraftDecided { decision, by, report, proposed: draft.proposed, revision, drawing_key, applied: None, id: None };
        self.ai_draft_out.push(decided.clone());
        Ok((decided, taken))
    }

    /// A turn still drawing ends here: its later writes start a new draft of the same run.
    fn end_draft_turn(&mut self, index: usize, uid: u64, root: &str, open: bool) {
        if open {
            self.session.ai_group_end(uid, root);
            if let Some(turn) = self.ai_turns.get_mut(index) {
                turn.status = AiTurnStatus::Completed;
            }
        }
    }

    /// Turn `index`'s draft as items with what each needs (AI Draft v2), against its tab now.
    pub fn ai_draft_scope(&self, index: usize) -> Option<Scope> {
        let turn = self.ai_turns.get(index)?;
        let doc = self.session.docs.iter().find(|doc| doc.uid == turn.uid)?;
        Some(Scope::of(&turn.ledger, &doc.doc))
    }

    /// "Áp dụng phần đã chọn": keeps `keep` (else every change the person left checked) and what
    /// it needs, and takes the rest of turn `index`'s draft back as one undo step. Keeping all is
    /// Apply, keeping none Reject.
    pub fn ai_draft_apply_part(&mut self, index: usize, keep: Option<BTreeSet<Handle>>) -> Result<PartApplied, String> {
        let scope = self.ai_draft_scope(index).ok_or_else(no_draft)?;
        let turn = self.ai_turns.get(index).ok_or_else(no_draft)?;
        let Some(draft) = turn.draft.clone() else { return Err(no_draft()) };
        let (uid, root, open) = (turn.uid, turn.root.clone(), turn.status == AiTurnStatus::Open);
        let all = scope.all();
        let wanted = keep.unwrap_or_else(|| all.difference(&draft.left_out).copied().collect());
        let (closed, closure) = scope.close(&wanted);
        if closed == all || closed.is_empty() {
            let decision = if closed.is_empty() { Decision::Reject } else { Decision::Apply };
            let reverted = if closed.is_empty() { all.len() } else { 0 };
            let (decided, _) = self.ai_draft_decide_with(index, decision, By::App)?;
            return Ok(PartApplied { decided, closure, reverted });
        }
        self.session.ai_turn_busy(uid).map_err(|error| error.to_string())?;
        self.end_draft_turn(index, uid, &root, open);
        let report = self.ai_draft_report(index).ok_or_else(no_draft)?;
        self.show_draft_after(uid);
        let ledger = self.ai_turns.get(index).map(|turn| turn.ledger.clone()).ok_or_else(no_draft)?;
        let part = self.session.ai_turn_apply_part(uid, &ledger, &closed).map_err(|error| error.to_string())?;
        if index < self.ai_turns.len() {
            self.ai_turns.remove(index);
        }
        let revision = self.drawing_revision(uid).unwrap_or_default();
        let drawing_key = self.session.docs.iter().find(|doc| doc.uid == uid).and_then(|doc| doc.drawing().agent.key.clone());
        let applied = Some(scope.applied(&closed));
        let decided =
            AiDraftDecided { decision: Decision::Apply, by: By::App, report, proposed: draft.proposed, revision, drawing_key, applied, id: None };
        self.ai_draft_out.push(decided.clone());
        Ok(PartApplied { decided, closure, reverted: part.reverted.len() })
    }

    /// Why pi-core's chat card cannot decide turn `index`'s draft now (AI Draft v2 `blocked`): the
    /// turn still draws, or a reject would cut into a running command or into the person's own
    /// later edits of the AI's objects (the window asks the person first in that case).
    pub fn ai_draft_blocked(&self, index: usize, decision: Decision) -> Option<Blocked> {
        let Some(turn) = self.ai_turns.get(index).filter(|turn| turn.draft_pending()) else { return Some(Blocked::NoDraft) };
        if turn.status == AiTurnStatus::Open {
            return Some(Blocked::Busy);
        }
        if decision == Decision::Reject {
            if self.session.ai_turn_busy(turn.uid).is_err() {
                return Some(Blocked::Busy);
            }
            let Some(doc) = self.session.docs.iter().find(|doc| doc.uid == turn.uid) else { return Some(Blocked::NoDraft) };
            if !turn.ledger.conflicts(&doc.doc).is_empty() {
                return Some(Blocked::PersonEdited);
            }
        }
        None
    }

    /// Whether tab `uid` shows its drawing as it was before its draft (Trước).
    pub fn draft_before_shown(&self, uid: u64) -> bool {
        self.session.draft_before == Some(uid)
    }

    /// Trước (`on`) / Sau on tab `uid`, which holds a draft. Neither changes the drawing.
    pub fn set_draft_before(&mut self, uid: u64, on: bool) -> Result<(), String> {
        if !on {
            self.show_draft_after(uid);
            return Ok(());
        }
        self.pending_draft(uid, false).ok_or_else(no_draft)?;
        let active = self.session.state().is_ok_and(|st| st.uid == uid);
        if active && (self.session.running.is_some() || self.session.lisp_running()) {
            return Err(crate::tl!("Kết thúc lệnh đang chạy rồi xem Trước.").to_string());
        }
        self.session.draft_before = Some(uid);
        Ok(())
    }

    /// Sau: tab `uid` shows its drawing as it is again.
    pub fn show_draft_after(&mut self, uid: u64) {
        if self.session.draft_before == Some(uid) {
            self.session.draft_before = None;
        }
    }

    /// Trước ends once its draft is gone (decided in the chat, the tab closed).
    pub fn sync_draft_before(&mut self) {
        if let Some(uid) = self.session.draft_before
            && self.pending_draft(uid, false).is_none()
        {
            self.session.draft_before = None;
        }
    }
}

/// The draft a command's `{tab}` names (a tab id, as pi-core and the bar give it), else the active
/// tab's, else the only one.
fn target(app: &CadApp, params: &Value) -> Result<usize, String> {
    let tab = match params.get("tab") {
        None | Some(Value::Null) => None,
        Some(Value::String(tab)) => Some(tab.trim().parse::<u64>().map_err(|_| crate::tl!("`tab` phải là mã thẻ bản vẽ.").to_string())?),
        Some(Value::Number(tab)) => Some(tab.as_u64().ok_or_else(|| crate::tl!("`tab` phải là mã thẻ bản vẽ.").to_string())?),
        Some(_) => return Err(crate::tl!("`tab` phải là mã thẻ bản vẽ.").to_string()),
    };
    if let Some(uid) = tab {
        return app.pending_draft(uid, false).ok_or_else(no_draft);
    }
    if let Some(index) = app.session.state().ok().and_then(|st| app.pending_draft(st.uid, false)) {
        return Ok(index);
    }
    let mut pending = app.ai_turns.iter().enumerate().filter(|(_, turn)| turn.draft_pending()).map(|(index, _)| index);
    match (pending.next(), pending.next()) {
        (Some(index), None) => Ok(index),
        _ => Err(no_draft()),
    }
}

/// `keep` as handles: hex strings.
fn keep_param(params: &Value) -> Result<Option<BTreeSet<Handle>>, String> {
    let bad = || crate::tl!("`keep` phải là danh sách mã đối tượng (hex).").to_string();
    match params.get("keep") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(items)) => {
            items.iter().map(|item| item.as_str().and_then(Handle::parse_hex).ok_or_else(bad)).collect::<Result<BTreeSet<_>, _>>().map(Some)
        }
        Some(_) => Err(bad()),
    }
}

/// `on` / `open`: a boolean, else the opposite of `now`.
fn flag(params: &Value, key: &str, now: bool) -> Result<bool, String> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(!now),
        Some(Value::Bool(on)) => Ok(*on),
        Some(_) => Err(crate::tf!("`{key}` phải là true hoặc false.", key = key).to_string()),
    }
}

/// `ui.aidraft.apply_selected {tab?, keep?}`, `ui.aidraft.before {tab?, on?}`, `ui.aidraft.panel
/// {tab?, open?}`.
fn route_v2(app: &mut CadApp, id: &str, params: &Value) -> Option<Result<Value, String>> {
    let result = match id {
        APPLY_SELECTED => keep_param(params).and_then(|keep| {
            let index = target(app, params)?;
            let done = app.ai_draft_apply_part(index, keep)?;
            let applied = done.decided.applied;
            app.set_status(panel::applied_message(&done));
            Ok(json!({
                "decision": done.decided.decision.as_str(),
                "tab": done.decided.report.model,
                "applied": applied.map(|a| json!({"added": a.added, "changed": a.changed, "removed": a.removed})),
                "closure": done.closure.iter().map(|h| h.hex()).collect::<Vec<_>>(),
                "reverted": done.reverted,
                "previewHash": done.decided.report.preview_hash(),
                "revision": done.decided.revision,
            }))
        }),
        BEFORE => target(app, params).and_then(|index| {
            let uid = app.ai_turns.get(index).map(|turn| turn.uid).ok_or_else(no_draft)?;
            let on = flag(params, "on", app.draft_before_shown(uid))?;
            app.set_draft_before(uid, on)?;
            Ok(json!({"tab": uid.to_string(), "before": on}))
        }),
        PANEL => target(app, params).and_then(|index| {
            let turn = app.ai_turns.get(index).ok_or_else(no_draft)?;
            let key = panel::key_of(turn).ok_or_else(no_draft)?;
            let open = flag(params, "open", app.ai_draft_panel.is_open(&key))?;
            app.ai_draft_panel.set_open(key.clone(), open);
            Ok(json!({"tab": key.0.to_string(), "open": open}))
        }),
        _ => return None,
    };
    Some(result)
}

/// `ui.aidraft.apply` / `ui.aidraft.reject {tab?}`: the person applies or rejects a draft.
pub fn route(app: &mut CadApp, id: &str, params: &Value) -> Option<Result<Value, String>> {
    if let Some(result) = route_v2(app, id, params) {
        return Some(result);
    }
    let decision = match id {
        APPLY => Decision::Apply,
        REJECT => Decision::Reject,
        _ => return None,
    };
    Some(target(app, params).and_then(|index| app.ai_draft_decide_with(index, decision, By::App)).map(|(decided, taken)| {
        json!({
            "decision": decision.as_str(),
            "tab": decided.report.model,
            "changes": decided.report.count(),
            "previewHash": decided.report.preview_hash(),
            "revision": decided.revision,
            "objects": taken.map(|taken| taken.objects),
        })
    }))
}

/// The bar's and the question's counts: changes in all, and "Thêm · Sửa · Xoá".
fn counts(app: &CadApp, index: usize) -> Option<(usize, String)> {
    let turn = app.ai_turns.get(index)?;
    let diff = turn.ledger.summary();
    let n = diff.len().max(1);
    let line =
        crate::tf!("Thêm {added} · Sửa {changed} · Xoá {erased}", added = diff.added.len(), changed = diff.changed.len(), erased = diff.erased.len());
    Some((n, line))
}

/// The bar's contents for the tab in view, when its draft waits on the person; runs the command
/// of the button pressed.
pub fn bar_body(ui: &mut egui::Ui, app: &mut CadApp) {
    let Some(uid) = app.session.state().ok().map(|st| st.uid) else { return };
    let Some(index) = app.pending_draft(uid, true) else { return };
    let Some((n, line)) = counts(app, index) else { return };
    let t = Tokens::get();
    let mut command = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new(crate::tf!("Bản nháp AI · {n} thay đổi", n = n)).color(t.ai_highlight).strong());
        ui.label(RichText::new(line).color(t.text_dim));
        ui.separator();
        if ui.button(crate::tl!("Áp dụng")).on_hover_text(crate::tl!("Giữ các thay đổi của AI thành một bước hoàn tác.")).clicked()
        {
            command = Some(APPLY);
        }
        if ui.button(crate::tl!("Từ chối")).on_hover_text(crate::tl!("Bỏ các thay đổi của AI trong lượt này; các sửa của bạn vẫn giữ.")).clicked()
        {
            command = Some(REJECT);
        }
        let open = app.ai_turns.get(index).and_then(panel::key_of).is_some_and(|key| app.ai_draft_panel.is_open(&key));
        if !open
            && ui.button(crate::tl!("Chi tiết")).on_hover_text(crate::tl!("Mở bảng Bản nháp AI: xem từng thay đổi và chọn phần áp dụng.")).clicked()
        {
            command = Some(PANEL);
        }
    });
    if let Some(id) = command {
        let params = if id == PANEL { json!({ "tab": uid.to_string(), "open": true }) } else { json!({ "tab": uid.to_string() }) };
        if let Err(error) = app.run(id, params) {
            app.set_status(crate::i18n::echo(&error).into_owned());
        }
    }
}

/// The bar over the drawing (under the Block Editor's, when that is open).
pub fn bar(app: &mut CadApp, ctx: &egui::Context, rect: Rect) {
    app.sync_draft_before();
    let Some(uid) = app.session.state().ok().map(|st| st.uid) else { return };
    if app.pending_draft(uid, true).is_none() {
        return;
    }
    let t = Tokens::get();
    let below_editor = app.session.state().is_ok_and(|st| st.block_editor().is_some());
    let at = rect.center_top() + vec2(0.0, if below_editor { 52.0 } else { 8.0 });
    egui::Area::new(egui::Id::new("cc_ai_draft_bar")).order(egui::Order::Foreground).pivot(egui::Align2::CENTER_TOP).fixed_pos(at).show(ctx, |ui| {
        egui::Frame::new()
            .fill(t.cmd_bg)
            .stroke(Stroke::new(1.0, t.ai_highlight))
            .corner_radius(4.0)
            .inner_margin(6.0)
            .show(ui, |ui| bar_body(ui, app));
    });
}

/// Before a save the person started (menu, toolbar, shortcut, typed): with a draft in the tab in
/// view, ask Áp dụng / Từ chối first; the save runs again once it is decided. Programmatic saves
/// (JSON parameters) never ask.
pub fn ask_before_save(app: &mut CadApp, id: &str, params: &Value) -> Option<Result<Value, String>> {
    let id = id.to_ascii_lowercase();
    if !params.is_null() || !matches!(id.as_str(), "qsave" | "save" | "saveas" | "ui.saveas") {
        return None;
    }
    let uid = app.session.state().ok()?.uid;
    app.pending_draft(uid, false)?;
    app.ai_draft_ask = Some(Ask { uid, then: Then::Save(id) });
    Some(Ok(json!({"cancelled": true, "waiting": "aiDraft"})))
}

/// In a close the person started: tab `uid` holds a draft, so ask about it first. True while the
/// question is open; the close goes on once it is answered.
pub fn ask_before_close(app: &mut CadApp, uid: u64) -> bool {
    if app.ai_draft_ask.is_some() {
        return true;
    }
    if app.pending_draft(uid, false).is_none() {
        return false;
    }
    app.ai_draft_ask = Some(Ask { uid, then: Then::Close });
    true
}

/// What the person answered to the question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Decide(Decision),
    Cancel,
}

/// Acts on the answer to the open question: decides, then saves or goes on closing; Cancel drops
/// the save or the close.
pub fn answer(app: &mut CadApp, answer: Answer) {
    let Some(ask) = app.ai_draft_ask.take() else { return };
    let decision = match answer {
        Answer::Cancel => {
            if ask.then == Then::Close {
                app.closing = None;
            }
            return;
        }
        Answer::Decide(decision) => decision,
    };
    if app.pending_draft(ask.uid, false).is_some() {
        let id = if decision == Decision::Apply { APPLY } else { REJECT };
        if app.run(id, json!({ "tab": ask.uid.to_string() })).is_err() {
            if ask.then == Then::Close {
                app.closing = None;
            }
            return;
        }
    }
    match ask.then {
        Then::Save(id) => {
            let _ = app.run(&id, Value::Null);
        }
        Then::Close => app.advance_close(),
    }
}

/// The question, while one is open.
pub fn ask_window(app: &mut CadApp, ctx: &egui::Context) {
    let Some(ask) = app.ai_draft_ask.clone() else { return };
    let Some(index) = app.pending_draft(ask.uid, false) else {
        // Decided meanwhile (in the chat), or the tab is gone: go on.
        answer(app, Answer::Decide(Decision::Apply));
        return;
    };
    let Some((n, line)) = counts(app, index) else { return };
    let title = app.session.docs.iter().find(|doc| doc.uid == ask.uid).map(|doc| doc.title.clone()).unwrap_or_default();
    let t = Tokens::get();
    let mut choice = None;
    egui::Modal::new(egui::Id::new("cc_ai_draft_ask")).show(ctx, |ui| {
        ui.set_width(380.0);
        ui.label(RichText::new(crate::tf!("Bản nháp AI trong {title} chưa được quyết định", title = title)).strong());
        ui.add_space(4.0);
        ui.label(crate::tf!("Bản nháp AI · {n} thay đổi", n = n));
        ui.label(RichText::new(line).color(t.text_dim));
        ui.label(RichText::new(crate::tl!("Các thay đổi của AI là bản nháp cho đến khi bạn áp dụng hoặc từ chối.")).color(t.text_dim));
        ui.add_space(10.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let size = vec2(84.0, 22.0);
            if ui.add(egui::Button::new(RichText::new(crate::tl!("Áp dụng")).color(t.text)).fill(t.accent).min_size(size)).clicked() {
                choice = Some(Answer::Decide(Decision::Apply));
            }
            if ui.add(egui::Button::new(crate::tl!("Huỷ")).min_size(size)).clicked() {
                choice = Some(Answer::Cancel);
            }
            if ui.add(egui::Button::new(crate::tl!("Từ chối")).min_size(size)).clicked() {
                choice = Some(Answer::Decide(Decision::Reject));
            }
        });
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            choice = Some(Answer::Cancel);
        }
    });
    if let Some(choice) = choice {
        answer(app, choice);
        ctx.request_repaint();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
