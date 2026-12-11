//! Live Draft v1 on the runner (UbotBuild Master V3 §25, ADR-V3-01): the gate a write with a
//! `draft` passes ([`Runner::draft_gate`]: replay from the drawing's ledger, `draft_pending`,
//! `stale_revision`), the record of what it got ([`Runner::record`]), the `draft` frames at the
//! turn's end ([`Runner::propose_run`]) and the decisions: the person's in the window
//! ([`Runner::decided`]) and pi-core's chat card's ([`Runner::draft_decide`]).
//!
//! A draft is the app's AI turn on a tab ([`cadcraft_ui_egui::AiTurn`]) with an
//! [`cadcraft_ui_egui::AiDraft`]: it is keyed by the root chat as before (`req.turn`), and names the
//! root chat's run (`req.draft.turn`) to pi-core. `turn_end` names the chat; the app maps it to the
//! run it saw.

use cadcraft_engine::live_draft::{AuditEntry, By, Decision, decided_frame, frame};
use cadcraft_ui_egui::{AiDraft, AiTurnStatus, CadApp};
use serde_json::{Value, json};

use super::{Answer, Runner, is_error};
use crate::picore::drafts::Book;
use crate::picore::protocol::{DraftTag, ErrorCode, Reply, draft_pending_message, recorded, stale_revision_message};

/// The key the records of tab `uid`'s drawing are kept under: its drawing key, which its file keeps.
pub fn drawing_key(app: &CadApp, uid: u64) -> String {
    app.session
        .docs
        .iter()
        .find(|doc| doc.uid == uid)
        .and_then(|doc| doc.drawing().agent.key.clone())
        .filter(|key| cadcraft_engine::doc::valid_agent_key(key))
        .unwrap_or_else(|| format!("tab-{uid}"))
}

/// The tabs and runs of `session`'s open drafts.
pub fn open_runs(app: &CadApp, session: &str) -> Vec<(u64, String)> {
    app.ai_turns
        .iter()
        .filter(|turn| turn.root == session && turn.status == AiTurnStatus::Open)
        .filter_map(|turn| turn.draft.as_ref().map(|draft| (turn.uid, draft.turn.clone())))
        .collect()
}

/// A `turn_end` without `draft`: `session`'s open drafts end as ordinary turns, as before Live Draft.
pub fn forget_open(app: &mut CadApp, session: &str) {
    for turn in app.ai_turns.iter_mut().filter(|turn| turn.root == session && turn.status == AiTurnStatus::Open) {
        turn.draft = None;
    }
}

/// After [`super::turn::begin_edit`]: `root`'s open turn on tab `uid` is `tag`'s draft, starting
/// at revision `base` when it was none yet.
pub fn attach(app: &mut CadApp, uid: u64, root: &str, tag: Option<&DraftTag>, base: Option<u64>) {
    let Some(tag) = tag else { return };
    let turn = app.ai_turn_mut(uid, root);
    if turn.draft.is_none() {
        turn.draft = Some(AiDraft { turn: tag.turn.clone(), base_revision: base.unwrap_or_default(), proposed: None });
    }
}

fn audit_entry(kind: &str, turn: &str) -> AuditEntry {
    AuditEntry { kind: kind.to_owned(), turn: turn.to_owned(), ..AuditEntry::default() }
}

fn command_entry(tag: &DraftTag, tool: &str, outcome: &str) -> AuditEntry {
    AuditEntry { idem: Some(tag.idem.clone()), tool: Some(tool.to_owned()), outcome: Some(outcome.to_owned()), ..audit_entry("command", &tag.turn) }
}

fn refusal(error: ErrorCode, message: String, now: u64) -> Answer {
    Answer { revision: Some(now), draft: true, ..Answer::untargeted(Reply::refused(error, message)) }
}

impl Runner {
    /// Before a write on tab `uid` (drawing `key`) for chat `root`: the recorded reply of a resent
    /// `idem`, or the refusal of a write while an earlier turn's draft waits on the person (also a
    /// write without a `draft`), or of one whose `base` is no longer the drawing's revision.
    pub(super) fn draft_gate(&mut self, app: &mut CadApp, uid: u64, root: &str, draft: Option<&DraftTag>, key: &str, tool: &str) -> Option<Answer> {
        if let Some(tag) = draft
            && let Some(recorded) = self.book.replay(key, &tag.idem)
        {
            self.book.audit(key, command_entry(tag, tool, "replayed"));
            let placeholder = Reply::Done { result: json!({"content": []}), file: None };
            return Some(Answer { replay: Some(recorded), drawing: Some(uid), draft: true, ..Answer::untargeted(placeholder) });
        }
        if let Some(tag) = draft {
            self.end_earlier_runs(app, uid, root, &tag.turn);
        }
        let pending = app.ai_turns.iter().any(|turn| {
            turn.uid == uid && turn.draft_pending() && draft.is_none_or(|tag| turn.draft.as_ref().is_some_and(|other| other.turn != tag.turn))
        });
        let now = app.drawing_revision(uid).unwrap_or_default();
        if pending {
            if let Some(tag) = draft {
                self.book.audit(key, command_entry(tag, tool, "draft_pending"));
            }
            return Some(refusal(ErrorCode::DraftPending, draft_pending_message(now), now));
        }
        let tag = draft?;
        if let Some(base) = &tag.base
            && *base != now.to_string()
        {
            self.book.audit(key, command_entry(tag, tool, "stale_revision"));
            return Some(refusal(ErrorCode::StaleRevision, stale_revision_message(base, now), now));
        }
        // The same run goes on after a dropped link ended its turn: its draft takes the writes again.
        let open = app.ai_turns.iter().any(|turn| turn.uid == uid && turn.root == root && turn.status == AiTurnStatus::Open);
        if !open
            && let Some(turn) =
                app.ai_turns.iter_mut().find(|turn| turn.uid == uid && turn.root == root && turn.draft.as_ref().is_some_and(|d| d.turn == tag.turn))
        {
            turn.status = AiTurnStatus::Open;
        }
        None
    }

    /// Another run of chat `root` writes on tab `uid`: a run of it still open there is over (its
    /// `turn_end` was lost), so its draft is proposed and waits on the person.
    fn end_earlier_runs(&mut self, app: &mut CadApp, uid: u64, root: &str, run: &str) {
        let earlier: Vec<String> = app
            .ai_turns
            .iter()
            .filter(|turn| turn.uid == uid && turn.root == root && turn.status == AiTurnStatus::Open)
            .filter_map(|turn| turn.draft.as_ref().filter(|draft| draft.turn != run).map(|draft| draft.turn.clone()))
            .collect();
        for other in earlier {
            app.session.ai_group_end(uid, root);
            if let Some(turn) = app.ai_turns.iter_mut().find(|turn| turn.uid == uid && turn.draft.as_ref().is_some_and(|d| d.turn == other)) {
                turn.status = AiTurnStatus::Completed;
            }
            self.propose_run(app, uid, &other);
        }
    }

    /// After a draft write ran: its reply goes in the drawing's ledger and the audit log.
    pub(super) fn record(&mut self, key: &str, tag: &DraftTag, tool: &str, answer: &Answer) {
        let Reply::Done { result, .. } = &answer.reply else { return };
        if answer.replay.is_some() {
            return;
        }
        let outcome = if is_error(result) { "tool_error" } else { "ok" };
        let drawing = answer.drawing.map(|uid| uid.to_string());
        self.book.record(key, &tag.idem, recorded(&answer.reply, drawing.as_deref(), answer.edited, answer.revision));
        self.book.audit(key, command_entry(tag, tool, outcome));
    }

    /// The `draft` frame of run `run` on tab `uid` at its turn's end: the draft, or `empty` when
    /// the turn changed nothing there (its turn is then gone).
    pub(super) fn propose_run(&mut self, app: &mut CadApp, uid: u64, run: &str) {
        match app.ai_turns.iter().position(|turn| turn.uid == uid && turn.draft.as_ref().is_some_and(|draft| draft.turn == run)) {
            Some(index) => self.propose(app, index),
            None => self.outbox.push(frame("draft", json!({"turn": run, "model": uid.to_string(), "empty": true}))),
        }
    }

    /// Proposes turn `index`'s draft as it is now; an empty one is no draft any more.
    fn propose(&mut self, app: &mut CadApp, index: usize) {
        let Some(report) = app.ai_draft_report(index) else { return };
        self.outbox.push(frame("draft", report.body()));
        let Some(turn) = app.ai_turns.get_mut(index) else { return };
        if report.is_empty() {
            turn.draft = None;
            return;
        }
        let hash = report.preview_hash();
        if let Some(draft) = turn.draft.as_mut() {
            draft.proposed = Some(hash.clone());
        }
        let uid = turn.uid;
        self.book.audit(&drawing_key(app, uid), AuditEntry { preview_hash: Some(hash), ..audit_entry("draft.proposed", &report.turn) });
    }

    /// After a new connection: the drafts waiting on the person that pi-core has not seen as they
    /// are now are proposed (again).
    pub fn repropose(&mut self, app: &mut CadApp) {
        let mut index = 0;
        while index < app.ai_turns.len() {
            let waiting = app.ai_turns.get(index).is_some_and(|turn| turn.draft_pending() && turn.status != AiTurnStatus::Open);
            if waiting {
                let proposed = app.ai_turns.get(index).and_then(|turn| turn.draft.as_ref()).and_then(|draft| draft.proposed.clone());
                if app.ai_draft_report(index).is_some_and(|report| Some(report.preview_hash()) != proposed) {
                    self.propose(app, index);
                }
            }
            index += 1;
        }
    }

    /// pi-core's `draft_decide`: decides the draft of `run` whose preview is `preview_hash`, or,
    /// when none is (the person changed the drawing since), answers `stale` with the draft as it is.
    pub fn draft_decide(&mut self, app: &mut CadApp, run: &str, decision: Decision, preview_hash: &str) {
        let of_run: Vec<usize> = app
            .ai_turns
            .iter()
            .enumerate()
            .filter(|(_, turn)| turn.draft.as_ref().is_some_and(|draft| draft.turn == run))
            .map(|(index, _)| index)
            .collect();
        for &index in &of_run {
            if app.ai_draft_report(index).is_some_and(|report| report.preview_hash() == preview_hash) {
                match app.ai_draft_decide(index, decision, By::Chat) {
                    Ok(_) => {
                        self.decided(app);
                        return;
                    }
                    Err(error) => {
                        log::warn!("pi-core: the draft could not be decided: {error}");
                        break;
                    }
                }
            }
        }
        let proposed_here = |index: &usize| {
            app.ai_turns.get(*index).and_then(|turn| turn.draft.as_ref()).is_some_and(|draft| draft.proposed.as_deref() == Some(preview_hash))
        };
        let current = of_run.iter().copied().find(proposed_here).or_else(|| of_run.first().copied());
        let report = current.and_then(|index| app.ai_draft_report(index));
        let revision = report.as_ref().map(|report| report.revision.clone()).unwrap_or_default();
        let body = report.as_ref().filter(|report| !report.is_empty()).map(cadcraft_engine::live_draft::Report::body);
        self.outbox.push(decided_frame(run, "stale", preview_hash, &revision, By::Chat, body));
        if let (Some(index), Some(report)) = (current, &report) {
            let new_hash = report.preview_hash();
            if let Some(draft) = app.ai_turns.get_mut(index).and_then(|turn| turn.draft.as_mut()) {
                draft.proposed = Some(new_hash);
            }
            let key = app.ai_turns.get(index).map(|turn| drawing_key(app, turn.uid)).unwrap_or_default();
            self.book.audit(
                &key,
                AuditEntry {
                    preview_hash: Some(preview_hash.to_owned()),
                    decision: Some("stale".into()),
                    by: Some(By::Chat.as_str().into()),
                    ..audit_entry("draft.stale", run)
                },
            );
        }
    }

    /// The decisions made since the last call ([`CadApp::ai_draft_out`]): each is audited and goes
    /// to pi-core as `draft_decided`, after the draft itself when pi-core has not seen it as decided.
    pub fn decided(&mut self, app: &mut CadApp) {
        for decided in std::mem::take(&mut app.ai_draft_out) {
            let report = &decided.report;
            let key = decided
                .drawing_key
                .clone()
                .filter(|key| cadcraft_engine::doc::valid_agent_key(key))
                .unwrap_or_else(|| format!("tab-{}", report.model));
            let hash = report.preview_hash();
            if decided.proposed.as_deref() != Some(hash.as_str()) && !report.is_empty() {
                self.outbox.push(frame("draft", report.body()));
                self.book.audit(&key, AuditEntry { preview_hash: Some(hash.clone()), ..audit_entry("draft.proposed", &report.turn) });
            }
            let decision = decided.decision.as_str();
            self.outbox.push(decided_frame(&report.turn, decision, &hash, &decided.revision.to_string(), decided.by, None));
            let kind = if decided.decision == Decision::Apply { "draft.applied" } else { "draft.rejected" };
            self.book.audit(
                &key,
                AuditEntry {
                    preview_hash: Some(hash),
                    decision: Some(decision.into()),
                    by: Some(decided.by.as_str().into()),
                    ..audit_entry(kind, &report.turn)
                },
            );
        }
    }

    /// The records' book, for the host to point at its folder.
    pub fn set_book(&mut self, book: Book) {
        self.book = book;
    }
}

/// The recorded fields of a replay, as the receipt of the request tells them.
pub fn replay_edited(recorded: &Value) -> Option<bool> {
    recorded.get("edited").and_then(Value::as_bool)
}
