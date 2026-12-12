//! Runs one pi-core request on the app: the target tab (protocol 2) or the chat's tab binding
//! (protocol 1), the busy rule, the tool mapping shared with the headless MCP server, `open`/`save`
//! by content, and local paths hidden from replies. From protocol 3 each agent turn is one undo
//! group per tab ([`Runner::turn_end`]), kept as a turn the user keeps or discards
//! ([`CadApp::ai_turns`]); from protocol 4 the turn is the user's chat's (`req.turn`), so its
//! delegates share it, and a request may carry the user's approval to erase (`req.confirm`). From
//! protocol 5 a request may name its drawing by key ([`target`]), and a request of an independent
//! check (`req.check`) only reads, outside any turn, and its marks are the check's. From protocol 6
//! an edit runs only while its drawing is at the revision the session last saw
//! ([`CadApp::drawing_revision`]). Live Draft v1 (protocol 4 and later, a request with `draft`):
//! a turn's writes stay a draft a person applies or rejects ([`draft`]).
//! An `open` by link runs once [`super::files`] downloaded the file ([`Runner::run_with`]), and a `save` checks the size
//! of its file against the way it goes back ([`super::files::save_route`]).

use std::collections::HashMap;
use std::sync::Arc;

use cadcraft_engine::cmd::file::{base64_decode, base64_encode};
use cadcraft_engine::remote::{ERASE, with_confirmed};
use cadcraft_mcp::{Backend, call_tool};
use cadcraft_ui_egui::control::RenderJob;
use cadcraft_ui_egui::{AiTurnStatus, CadApp};
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;

use super::backend::AppBackend;
use super::drafts::Book;
use super::files::{self, TempFile};
use super::protocol::{
    AMBIGUOUS_DRAWING_MESSAGE, BACKGROUND_PROMPT_MESSAGE, BUSY_MESSAGE, CHECK_READS_ONLY_MESSAGE, DRAWING_CLOSED_MESSAGE, DraftTag, ErrorCode,
    NO_DRAWING_MESSAGE, PROTOCOL_1, PROTOCOL_2, PROTOCOL_3, PROTOCOL_4, PROTOCOL_5, PROTOCOL_6, Reply, Request, SavedFile, TurnStatus,
    revision_conflict_message,
};
use super::receipts::Outcome;
use parked::Parked;
use reopen::OpenedFiles;

mod draft;
mod marks;
mod office;
mod parked;
mod reopen;
mod target;
mod turn;

pub use draft::{Asked, replay_edited};

/// Largest drawing file, decoded, in either direction.
pub const MAX_FILE_BYTES: usize = 50 * 1024 * 1024;
const SAVE_FORMATS: &[&str] = &["dwg", "dxf", "pdf", "png", "svg", "xlsx", "docx"];
const DEFAULT_STEM: &str = "Bản vẽ";
const STEM_MAX_CHARS: usize = 100;
pub(super) const OPEN_NAME_MAX_CHARS: usize = 255;

/// The headless service's tools, run through the same mapping as `cadcraft-cli mcp`.
const MCP_TOOLS: &[&str] =
    &["new_drawing", "command_line", "script", "execute", "list_commands", "inspect_drawing", "query_entities", "find_text", "render", "cancel"];
/// The tools that can change a drawing; on protocol 3 each that may ([`may_edit`]) runs inside its
/// session's undo group.
const EDIT_TOOLS: &[&str] = &["command_line", "script", "execute"];

/// Whether a request of `tool` may record an undo step, and so belongs in its turn's undo group.
/// An `execute` of a command that records none (a read such as `drawing.profile`) does not: it
/// would show "AI đang vẽ" and close the groups of the user and of other sessions on the tab.
fn may_edit(tool: &str, args: &Value) -> bool {
    if tool != "execute" {
        return EDIT_TOOLS.contains(&tool);
    }
    let id = args.get("command").and_then(Value::as_str).unwrap_or_default();
    cadcraft_engine::cmd::find_command(id).is_some_and(|spec| spec.undoable || cadcraft_engine::UNDO_HISTORY_IDS.contains(&spec.id))
}

/// Whether the request edits the drawing; the status bar says the AI is drawing only for these.
pub fn changes_drawing(tool: &str, args: &Value) -> bool {
    EDIT_TOOLS.contains(&tool) && may_edit(tool, args)
}

fn other_tab_message(title: &str) -> String {
    format!("The user is on another drawing in UbotCAD; ask them to switch back to the tab \"{title}\".")
}

#[derive(Default)]
pub struct Runner {
    /// Protocol 1: pi-core chat session -> `DocState::uid` of its tab. Kept by uid, so the user
    /// renaming, saving or reordering tabs does not lose it.
    bindings: HashMap<String, u64>,
    /// The tab and command a pi-core call left waiting for input: answering its own prompt is not
    /// interrupting the user.
    own_prompt: Option<(u64, Option<String>)>,
    /// The tab where a pi-core call left a LISP routine running on later frames.
    own_lisp: Option<u64>,
    /// The files `open` put in tabs, so opening one again goes back to its tab.
    opened: OpenedFiles,
    /// Live Draft v1: each drawing's `idem` ledger and audit log.
    pub book: Book,
    /// Live Draft v1: `draft` and `draft_decided` frames for pi-core, sent from protocol 4.
    pub outbox: Vec<String>,
    /// The draft write the request being run ran: its drawing key, its `draft` and its tool.
    ran: Option<(String, DraftTag, String)>,
    /// What the request in progress brings besides its arguments.
    carried: Carried,
}

/// What a request brings besides its arguments (PIH V06 B2c).
#[derive(Default)]
struct Carried {
    /// `save`: the bytes go back inline, whatever their size.
    inline: bool,
    /// `open {url}`: the file downloaded for it.
    fetched: Option<TempFile>,
}

/// The active tab and the command waiting in it, if any.
fn active_prompt(app: &CadApp) -> Option<(u64, Option<String>)> {
    let uid = app.session.state().ok()?.uid;
    Some((uid, app.session.running.as_ref().map(|running| running.id.clone())))
}

fn active_uid(app: &CadApp) -> Option<u64> {
    app.session.state().ok().map(|doc| doc.uid)
}

/// The user's work that made the app refuse a request as busy, as the panel names it: the running
/// command's id upper-cased, or `LISP` for a routine.
pub fn users_command(app: &CadApp) -> Option<String> {
    match &app.session.running {
        Some(running) => Some(running.id.to_uppercase()),
        None => app.session.lisp_running().then(|| "LISP".to_owned()),
    }
}

/// The approvals the engine sees for `request`: only `erase`, and only from protocol 4, where
/// pi-core sends it after the user approved.
fn approvals(protocol: u32, request: &Request) -> &'static [&'static str] {
    if protocol >= PROTOCOL_4 && request.confirm.iter().any(|what| what == ERASE) { &[ERASE] } else { &[] }
}

/// How a turn that pi-core says ended stands; a `turn_end` without a status is a completed run.
fn ended(status: Option<TurnStatus>) -> AiTurnStatus {
    match status {
        None | Some(TurnStatus::Completed) => AiTurnStatus::Completed,
        Some(TurnStatus::Aborted) => AiTurnStatus::Aborted,
        Some(TurnStatus::Error) => AiTurnStatus::Error,
    }
}

fn tab_revision(app: &CadApp) -> Option<(u64, u64)> {
    app.session.state().ok().map(|doc| (doc.uid, doc.revision))
}

/// An MCP text result, as `call_tool` builds it.
fn text_result(value: &Value) -> Value {
    json!({"content": [{"type": "text", "text": serde_json::to_string_pretty(value).unwrap_or_default()}]})
}

pub(super) fn error_result(message: &str) -> Value {
    json!({"content": [{"type": "text", "text": message}], "isError": true})
}

fn is_error(result: &Value) -> bool {
    result.get("isError").and_then(Value::as_bool) == Some(true)
}

/// What a receipt says of a request that ran: an error that left the drawing as it was is
/// refused, one whose effect nobody measured (before protocol 5) unknown.
pub fn outcome_of(reply: &Reply, edited: Option<bool>) -> Outcome {
    match reply {
        Reply::Refused { .. } => Outcome::Refused,
        Reply::Done { result, .. } if is_error(result) => match edited {
            Some(false) => Outcome::Refused,
            Some(true) => Outcome::Applied { edited },
            None => Outcome::Unknown,
        },
        Reply::Done { .. } => Outcome::Applied { edited },
    }
}

fn bad_request(message: impl Into<String>) -> Reply {
    Reply::refused(ErrorCode::BadRequest, message)
}

/// A save name as the headless service accepts it: 1–100 letters, digits, spaces and `-_.()`, no
/// leading dot.
pub fn valid_stem(stem: &str) -> bool {
    let count = stem.chars().count();
    (1..=STEM_MAX_CHARS).contains(&count) && !stem.starts_with('.') && stem.chars().all(|c| c.is_alphanumeric() || " -_.()".contains(c))
}

/// `name` in NFC when that is a valid stem. NFC first, as the headless service does, so
/// decomposed Vietnamese marks count as part of their letters.
fn nfc_stem(name: &str) -> Option<String> {
    let stem: String = name.nfc().collect();
    valid_stem(&stem).then_some(stem)
}

/// The stem of a save without `name`: the tab title without its extension, when that is a usable name.
fn title_stem(title: &str) -> String {
    let stem = match title.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && !extension.is_empty() && !extension.contains(' ') => stem,
        _ => title,
    };
    nfc_stem(stem.trim()).unwrap_or_else(|| DEFAULT_STEM.to_owned())
}

/// The size of base64 `data` once decoded, without decoding it (at most two bytes over).
fn decoded_len(data: &str) -> usize {
    data.bytes().filter(|b| !b.is_ascii_whitespace()).count().saturating_mul(3) / 4
}

/// A reply, and the `DocState::uid` of the tab a successful request ran on (protocol 2).
#[derive(Debug)]
pub struct Answer {
    pub reply: Reply,
    pub drawing: Option<u64>,
    /// A `render` to run off the UI thread: its result, not `reply`, is what pi-core gets.
    pub render: Option<RenderJob>,
    /// Protocol 5: the request may edit and the tab's drawing is another one after it; `None` below.
    pub edited: Option<bool>,
    /// Protocol 6: the revision of the tab's drawing after the request, or now on a
    /// `revision_conflict`; `None` below and on other refusals. Also for a request with a `draft`.
    pub revision: Option<u64>,
    /// Live Draft v1: the reply recorded for the request's `idem`, sent again instead of `reply`.
    pub replay: Option<Value>,
    /// Live Draft v1: the request carried a `draft`, so its reply says the revision at any protocol.
    pub draft: bool,
}

impl Answer {
    fn untargeted(reply: Reply) -> Self {
        Answer { reply, drawing: None, render: None, edited: None, revision: None, replay: None, draft: false }
    }
}

/// A request's `draft`, as the app honours it: from protocol 4, never on a check.
fn draft_of(protocol: u32, request: &Request) -> Option<&DraftTag> {
    request.draft.as_deref().filter(|_| protocol >= PROTOCOL_4 && request.check.is_none())
}

/// The refusal of a request whose tab [`target::resolve`] did not find.
fn no_target(error: ErrorCode) -> Reply {
    let message = match error {
        ErrorCode::DrawingClosed => DRAWING_CLOSED_MESSAGE,
        ErrorCode::AmbiguousDrawing => AMBIGUOUS_DRAWING_MESSAGE,
        _ => NO_DRAWING_MESSAGE,
    };
    Reply::refused(error, message)
}

/// Whose marks an `ai.mark` adds to.
enum MarkOwner<'a> {
    /// `root`'s turn on the tab.
    Turn { root: &'a str, from_turn: bool },
    /// The independent check with this id (protocol 5).
    Check(&'a str),
}

/// `list_drawings`: the open tabs in tab order, which one the user is looking at, and each one's drawing key.
fn list_drawings(app: &CadApp) -> Value {
    let drawings: Vec<Value> = app
        .session
        .docs
        .iter()
        .enumerate()
        .map(
            |(index, doc)| {
                json!({"id": doc.uid.to_string(), "title": doc.title, "modified": doc.is_dirty(), "viewing": index == app.session.active, "key": doc.drawing().agent.key})
            },
        )
        .collect();
    text_result(&json!({"drawings": drawings}))
}

/// Runs `tool` on the active tab with the headless service's mapping; also returns the tab a
/// successful `new_drawing` or `open` created, and the job of a `render`.
fn call(
    app: &mut CadApp,
    ctx: &egui::Context,
    opened: &mut OpenedFiles,
    carried: &mut Carried,
    protocol: u32,
    tool: &str,
    args: &Value,
) -> (Reply, Option<u64>, Option<RenderJob>) {
    match tool {
        "open" => {
            let (reply, created) = open(app, ctx, opened, args, carried.fetched.take());
            (reply, created, None)
        }
        "save" => (save(app, ctx, protocol, args, carried.inline), None, None),
        _ => {
            let mut backend = AppBackend { app, ctx, render: None };
            let called = call_tool(&mut backend, tool, args);
            let render = backend.render.take();
            match called {
                Ok(result) => {
                    let created = if tool == "new_drawing" && !is_error(&result) { active_uid(app) } else { None };
                    (Reply::Done { result, file: None }, created, render)
                }
                Err(message) => (bad_request(message), None, None),
            }
        }
    }
}

impl Runner {
    /// [`Runner::run_with`] of a request that brings no file.
    #[cfg(test)]
    pub fn run(&mut self, app: &mut CadApp, ctx: &egui::Context, protocol: u32, request: &Request) -> Answer {
        self.run_with(app, ctx, protocol, request, None)
    }

    /// [`Runner::run`] of an `open {url}` whose file `fetched` holds; any other request takes none. The file is deleted
    /// when the request ends.
    pub fn run_with(&mut self, app: &mut CadApp, ctx: &egui::Context, protocol: u32, request: &Request, fetched: Option<TempFile>) -> Answer {
        self.carried = Carried { inline: request.inline, fetched };
        let answer = self.run_carried(app, ctx, protocol, request);
        self.carried = Carried::default();
        answer
    }

    fn run_carried(&mut self, app: &mut CadApp, ctx: &egui::Context, protocol: u32, request: &Request) -> Answer {
        if protocol < PROTOCOL_2 {
            let (reply, render) = self.run_v1(app, ctx, &request.session, &request.tool, &request.arguments);
            return Answer { render, ..Answer::untargeted(reply) };
        }
        self.ran = None;
        let answer = self.run_v2(app, ctx, protocol, request);
        let mut answer = match answer.reply {
            Reply::Done { .. } => answer,
            Reply::Refused { .. } => {
                let revision = answer.revision;
                Answer { revision, ..Answer::untargeted(answer.reply) }
            }
        };
        answer.draft = draft_of(protocol, request).is_some();
        answer.edited = (protocol >= PROTOCOL_5).then(|| answer.edited.unwrap_or(false));
        if (protocol >= PROTOCOL_6 || answer.draft)
            && answer.revision.is_none()
            && let Some(uid) = answer.drawing
        {
            answer.revision = app.drawing_revision(uid);
        }
        if let Some((key, tag, tool)) = self.ran.take() {
            self.record(&key, &tag, &tool, &answer);
        }
        answer
    }

    /// `turn_end`: `session`'s undo groups close and its open turns end with `status`; they stay
    /// until the user keeps or discards them. A delegate's own `turn_end` ends nothing of its
    /// parent's turn.
    /// With `draft` (Live Draft v1) each drawing whose draft the turn wrote gets a `draft` frame
    /// and the draft waits on the person; without it a draft ends as an ordinary turn.
    pub fn turn_end(&mut self, app: &mut CadApp, session: &str, status: Option<TurnStatus>, draft: bool) {
        let tabs: Vec<u64> = app.session.docs.iter().filter(|doc| doc.ai_group.as_deref() == Some(session)).map(|doc| doc.uid).collect();
        for uid in tabs {
            app.session.ai_group_end(uid, session);
        }
        let runs = draft::open_runs(app, session);
        if !draft {
            draft::forget_open(app, session);
        }
        turn::end_turns(app, Some(session), ended(status));
        if draft {
            for (uid, run) in runs {
                self.propose_run(app, uid, &run);
            }
        }
    }

    /// The connection ended or was replaced by a new one: no `turn_end` comes any more for the
    /// turns it left open.
    pub fn turns_cut(&mut self, app: &mut CadApp) {
        let open: Vec<(u64, String)> = app.session.docs.iter().filter_map(|doc| doc.ai_group.clone().map(|session| (doc.uid, session))).collect();
        for (uid, session) in open {
            app.session.ai_group_end(uid, &session);
        }
        turn::end_turns(app, None, AiTurnStatus::Completed);
    }

    /// Each frame, before the requests: the turns and check marks of closed tabs go. The user's own work on a tab
    /// keeps its turns.
    pub fn observe(&mut self, app: &mut CadApp) {
        turn::drop_closed(app);
    }

    /// Protocol 1: a chat works on the tab it is bound to, and only while the user looks at it.
    fn run_v1(&mut self, app: &mut CadApp, ctx: &egui::Context, session: &str, tool: &str, args: &Value) -> (Reply, Option<RenderJob>) {
        if tool == "release" {
            self.bindings.remove(session);
            return (Reply::Done { result: json!({"content": []}), file: None }, None);
        }
        if !MCP_TOOLS.contains(&tool) && !matches!(tool, "open" | "save") {
            return (bad_request(format!("Unknown tool `{tool}`.")), None);
        }
        if self.users_work(app) {
            return (Reply::refused(ErrorCode::Busy, BUSY_MESSAGE), None);
        }
        if !matches!(tool, "new_drawing" | "open" | "list_commands")
            && let Err(refused) = self.check_binding(app, session)
        {
            return (refused, None);
        }
        let (reply, created, render) = self.on_active_tab(app, ctx, PROTOCOL_1, tool, args);
        if let Some(uid) = created {
            self.bind(app, session, uid);
        }
        (hide_reply_paths(app, reply), render)
    }

    /// Protocol 2: a request runs on the tab it names, or on the active tab, without changing the
    /// tab the user sees; only `new_drawing` and `open` switch to the tab they create (protocol 3:
    /// unless `background`). Protocol 3 runs each edit inside its turn's undo group on the tab and
    /// records it in the turn. Protocol 5: a `drawingKey` picks the tab ([`target::resolve`]), and
    /// a check's request may not edit.
    fn run_v2(&mut self, app: &mut CadApp, ctx: &egui::Context, protocol: u32, request: &Request) -> Answer {
        let (tool, args) = (request.tool.as_str(), &request.arguments);
        match tool {
            // pi-core keeps the targets; there is no binding to forget.
            "release" => return Answer::untargeted(Reply::Done { result: json!({"content": []}), file: None }),
            "list_drawings" => return Answer::untargeted(Reply::Done { result: list_drawings(app), file: None }),
            _ if !MCP_TOOLS.contains(&tool) && !matches!(tool, "open" | "save") => {
                return Answer::untargeted(bad_request(format!("Unknown tool `{tool}`.")));
            }
            _ => {}
        }
        if matches!(tool, "new_drawing" | "open") && protocol >= PROTOCOL_3 && request.background {
            return open_in_background(app, ctx, &mut self.opened, &mut self.carried, protocol, tool, args);
        }
        if matches!(tool, "new_drawing" | "open" | "list_commands") {
            // Opening a tab ends the command in progress, whichever tab it is in.
            if self.users_work(app) {
                return Answer::untargeted(Reply::refused(ErrorCode::Busy, BUSY_MESSAGE));
            }
            let (reply, created, _) = self.on_active_tab(app, ctx, protocol, tool, args);
            return Answer { drawing: created, ..Answer::untargeted(hide_reply_paths(app, reply)) };
        }
        let key = request.drawing_key.as_deref().filter(|_| protocol >= PROTOCOL_5);
        let check = request.check.as_deref().filter(|_| protocol >= PROTOCOL_5);
        // Found here, on the UI thread, in the same step that runs the command: no tab can close
        // or change its drawing in between.
        let target = {
            let tabs: Vec<target::OpenTab<'_>> =
                app.session.docs.iter().map(|doc| target::OpenTab { uid: doc.uid, key: doc.drawing().agent.key.as_deref() }).collect();
            target::resolve(&tabs, app.session.state().is_ok().then_some(app.session.active), request.drawing.as_deref(), key)
        };
        let (index, uid) = match target.map(|index| app.session.docs.get(index).map(|doc| (index, doc.uid))) {
            Ok(Some(found)) => found,
            Ok(None) => return Answer::untargeted(no_target(ErrorCode::NoDrawing)),
            Err(error) => return Answer::untargeted(no_target(error)),
        };
        // The chat the user talks to owns the turn and its undo group.
        let from_turn = request.turn.as_deref().filter(|_| protocol >= PROTOCOL_4);
        let root = from_turn.unwrap_or(&request.session);
        // Marks touch neither the engine nor the user's command, so nothing waits for them.
        if tool == "execute" && args.get("command").and_then(Value::as_str) == Some(marks::COMMAND) {
            let owner = match check {
                Some(check) => MarkOwner::Check(check),
                None => MarkOwner::Turn { root, from_turn: from_turn.is_some() },
            };
            let reply = mark(app, index, owner, args);
            return Answer { drawing: Some(uid), ..Answer::untargeted(reply) };
        }
        let edits = may_edit(tool, args);
        if check.is_some() && edits {
            return Answer::untargeted(bad_request(CHECK_READS_ONLY_MESSAGE));
        }
        // Live Draft v1: a resent write is answered from the ledger, and none runs while an earlier
        // turn's draft waits on the person or after something else changed the drawing.
        let draft = draft_of(protocol, request);
        let key = draft::drawing_key(app, uid);
        if edits && let Some(refused) = self.draft_gate(app, uid, root, draft, &key, tool) {
            return refused;
        }
        let draft_base = draft.filter(|_| edits).and_then(|_| app.drawing_revision(uid));
        // Checked before anything runs: another worker or the user changed the drawing since this
        // session read it, so its edit would be planned on what is no longer there.
        if protocol >= PROTOCOL_6
            && edits
            && let Some(expected) = request.expected_revision
            && let Some(now) = app.drawing_revision(uid)
            && now != expected
        {
            let reply = Reply::refused(ErrorCode::RevisionConflict, revision_conflict_message(expected, now));
            return Answer { revision: Some(now), ..Answer::untargeted(reply) };
        }
        let group = (protocol >= PROTOCOL_3 && edits).then_some(root);
        let before = edits.then(|| app.session.docs.get(index).map(|doc| doc.doc.clone())).flatten();
        let now = std::time::Instant::now();
        let approved = approvals(protocol, request);
        let (reply, render) = if index == app.session.active {
            if self.users_work(app) {
                return Answer::untargeted(Reply::refused(ErrorCode::Busy, BUSY_MESSAGE));
            }
            if let Some(root) = group {
                turn::begin_edit(app, uid, root, from_turn.is_some(), now);
                draft::attach(app, uid, root, draft, draft_base);
                let _ = app.session.ai_group_touch(root);
            }
            let (reply, _, render) = with_confirmed(approved, || self.on_active_tab(app, ctx, protocol, tool, args));
            (reply, render)
        } else {
            // A routine's state is the engine's own and cannot be set aside, and one waiting in a
            // `get…` function would take this request's input.
            if app.session.lisp_running() {
                return Answer::untargeted(Reply::refused(ErrorCode::Busy, BUSY_MESSAGE));
            }
            if let Some(root) = group {
                turn::begin_edit(app, uid, root, from_turn.is_some(), now);
                draft::attach(app, uid, root, draft, draft_base);
            }
            let carried = &mut self.carried;
            with_confirmed(approved, || on_background_tab(app, ctx, carried, protocol, index, group, tool, args))
        };
        if let (Some(root), Some(before)) = (group, &before) {
            turn::record_edit(app, uid, root, before, now);
        }
        let edited = before.is_some_and(|before| app.session.docs.iter().any(|doc| doc.uid == uid && !Arc::ptr_eq(&before, &doc.doc)));
        if edits && let Some(tag) = draft {
            self.ran = Some((key, tag.clone(), tool.to_owned()));
        }
        Answer { drawing: Some(uid), render, edited: Some(edited), ..Answer::untargeted(hide_reply_paths(app, reply)) }
    }

    /// A command or routine of the user's waits in the active tab; pi-core's own does not count.
    fn users_work(&self, app: &CadApp) -> bool {
        // A running routine shows no prompt, but it is still the user's work in progress.
        let user_prompt = app.session.prompting() && active_prompt(app) != self.own_prompt;
        let user_lisp = app.session.lisp_busy() && active_uid(app) != self.own_lisp;
        user_prompt || user_lisp
    }

    /// Runs on the tab the user sees: a change zooms to extents (protocol 3: only a batch with a
    /// `bbox` zooms, to it), and the call may leave its own command waiting for the next call.
    fn on_active_tab(
        &mut self,
        app: &mut CadApp,
        ctx: &egui::Context,
        protocol: u32,
        tool: &str,
        args: &Value,
    ) -> (Reply, Option<u64>, Option<RenderJob>) {
        let before = if EDIT_TOOLS.contains(&tool) { tab_revision(app) } else { None };
        let (reply, created, render) = call(app, ctx, &mut self.opened, &mut self.carried, protocol, tool, args);
        let after = tab_revision(app);
        let same_tab = matches!((before, after), (Some((uid, _)), Some((uid_after, _))) if uid == uid_after);
        // Also after an error reply: a refused line may still have drawn something.
        let changed = same_tab && matches!((before, after), (Some((_, revision)), Some((_, revision_after))) if revision_after > revision);
        if protocol < PROTOCOL_3 && changed {
            let _ = app.session.zoom_extents();
        }
        // On protocol 3 the user keeps the view they chose while the agent works, except to see a batch.
        if protocol >= PROTOCOL_3
            && same_tab
            && tool == "execute"
            && let Some(batch) = turn::batch_bounds(&reply)
        {
            turn::zoom_to_batch(app, &batch);
        }
        self.own_prompt = if app.session.prompting() { active_prompt(app) } else { None };
        self.own_lisp = if app.session.lisp_busy() { active_uid(app) } else { None };
        (reply, created, render)
    }

    fn check_binding(&mut self, app: &CadApp, session: &str) -> Result<(), Reply> {
        let no_drawing = || Reply::refused(ErrorCode::NoDrawing, NO_DRAWING_MESSAGE);
        let uid = *self.bindings.get(session).ok_or_else(no_drawing)?;
        let Some(bound) = app.session.docs.iter().find(|doc| doc.uid == uid) else {
            self.bindings.remove(session);
            return Err(no_drawing());
        };
        if active_uid(app) != Some(uid) {
            return Err(Reply::refused(ErrorCode::OtherTab, other_tab_message(&bound.title)));
        }
        Ok(())
    }

    fn bind(&mut self, app: &CadApp, session: &str, uid: u64) {
        // Bindings of closed tabs go, so the map stays as small as the open tabs.
        self.bindings.retain(|_, bound| app.session.docs.iter().any(|doc| doc.uid == *bound));
        self.bindings.insert(session.to_owned(), uid);
    }
}

/// Runs on tab `index` while the user keeps the active tab: the engine has one command slot for
/// all tabs, so the user's work there is parked, the tab made current for this call only, and
/// both put back before the next frame. Nothing zooms, and a command left waiting is cancelled,
/// since the next call may come while the user works in their own tab. `turn`: the chat whose
/// undo group the call joins (protocol 3).
fn on_background_tab(
    app: &mut CadApp,
    ctx: &egui::Context,
    carried: &mut Carried,
    protocol: u32,
    index: usize,
    turn: Option<&str>,
    tool: &str,
    args: &Value,
) -> (Reply, Option<RenderJob>) {
    let home = active_uid(app);
    let parked = Parked::take(&mut app.session);
    app.session.active = index;
    if let Some(session) = turn {
        let _ = app.session.ai_group_touch(session);
    }
    // `open` never targets a tab, so it never runs here and has no files to note.
    let (reply, _, render) = call(app, ctx, &mut OpenedFiles::default(), carried, protocol, tool, args);
    let left_waiting = app.session.prompting() || app.session.lisp_running();
    // Bounded: a transparent command ends first, then the command or routine around it.
    for _ in 0..4 {
        if !app.session.prompting() && !app.session.lisp_running() {
            break;
        }
        app.session.cancel();
    }
    // pi-core cannot close tabs, so the user's tab is still there; were it gone, its command
    // could only act on the wrong drawing.
    if let Some(home) = home.and_then(|uid| app.session.docs.iter().position(|doc| doc.uid == uid)) {
        app.session.active = home;
        parked.restore(&mut app.session);
    }
    if left_waiting { (Reply::Done { result: error_result(BACKGROUND_PROMPT_MESSAGE), file: None }, None) } else { (reply, render) }
}

/// `execute` of `ai.mark` on tab `index`: the marks join `owner`'s there.
fn mark(app: &mut CadApp, index: usize, owner: MarkOwner<'_>, args: &Value) -> Reply {
    let Some(tab) = app.session.docs.get(index) else { return Reply::refused(ErrorCode::NoDrawing, NO_DRAWING_MESSAGE) };
    let (uid, doc) = (tab.uid, tab.doc.clone());
    let params = args.get("params").unwrap_or(&Value::Null);
    let checked = marks::parse_marks(params).and_then(|marks| marks::check_handles(&marks, &doc).map(|()| marks));
    match checked {
        Ok(marks) => {
            let marked = marks.len();
            match owner {
                MarkOwner::Turn { root, from_turn } => turn::add_marks(app, uid, root, from_turn, marks, std::time::Instant::now()),
                MarkOwner::Check(check) => marks::add_check_marks(app, uid, check, marks),
            }
            Reply::Done { result: text_result(&json!({ "marked": marked })), file: None }
        }
        Err(message) => Reply::Done { result: error_result(&message), file: None },
    }
}

/// Protocol 3 `new_drawing` or `open` with `background`: the new tab opens behind the one the
/// user sees, and the user's command in progress there goes on.
fn open_in_background(
    app: &mut CadApp,
    ctx: &egui::Context,
    opened: &mut OpenedFiles,
    carried: &mut Carried,
    protocol: u32,
    tool: &str,
    args: &Value,
) -> Answer {
    // As on a background tab: a running routine cannot be set aside.
    if app.session.lisp_running() {
        return Answer::untargeted(Reply::refused(ErrorCode::Busy, BUSY_MESSAGE));
    }
    let home = active_uid(app);
    let parked = Parked::take(&mut app.session);
    let (reply, created, _) = call(app, ctx, opened, carried, protocol, tool, args);
    if let Some(home) = home.and_then(|uid| app.session.docs.iter().position(|doc| doc.uid == uid)) {
        app.session.active = home;
        parked.restore(&mut app.session);
    }
    Answer { drawing: created, ..Answer::untargeted(hide_reply_paths(app, reply)) }
}

/// `open {name, data}`, or `open {name, url, size, sha256}` with the file `fetched` downloaded and
/// checked: a new tab without a path, or the open tab already holding that file made active;
/// returns it.
fn open(app: &mut CadApp, ctx: &egui::Context, opened: &mut OpenedFiles, args: &Value, fetched: Option<TempFile>) -> (Reply, Option<u64>) {
    let text = |key: &str| args.get(key).and_then(Value::as_str);
    let by_link = args.get("url").is_some_and(|url| !url.is_null());
    let Some(name) = text("name").filter(|_| by_link || text("data").is_some()) else {
        return (bad_request("`open` needs `name` and `data`."), None);
    };
    if name.trim().is_empty() || name.chars().count() > OPEN_NAME_MAX_CHARS {
        return (bad_request("The file name must have 1 to 255 characters."), None);
    }
    let (bytes, data) = if by_link {
        // The engine's OPEN of contents takes base64 only: OPEN {path} is refused to pi-core's
        // requests, and would give the tab the temp file's path.
        let Some(fetched) = fetched else { return (Reply::Done { result: error_result(files::NOT_DOWNLOADED), file: None }, None) };
        match std::fs::read(fetched.path()) {
            Ok(bytes) => {
                let data = base64_encode(&bytes);
                (Some(bytes), data)
            }
            Err(error) => {
                return (Reply::Done { result: error_result(&format!("The downloaded file could not be read: {error}")), file: None }, None);
            }
        }
    } else {
        let data = text("data").unwrap_or_default();
        if decoded_len(data) > MAX_FILE_BYTES {
            return (bad_request("The file is larger than 50 MiB."), None);
        }
        // Data that does not decode goes on to the engine, which says what is wrong with it.
        (base64_decode(data), data.to_owned())
    };
    if let Some(index) = bytes.as_deref().and_then(|bytes| opened.find(app, name, bytes)) {
        // As `document.switch` does: a command left waiting belongs to the tab it started in.
        app.session.cancel();
        app.session.active = index;
        let doc = &app.session.docs[index].doc;
        let value = json!({"index": index, "entities": doc.entity_count(), "warnings": doc.read_notes, "alreadyOpen": true});
        return (Reply::Done { result: text_result(&value), file: None }, Some(app.session.docs[index].uid));
    }
    let result = cadcraft_engine::lisp::trust::with_mcp_input(|| {
        AppBackend { app, ctx, render: None }.call("engine.execute", json!({"command": "open", "params": {"data": data, "name": name}}))
    });
    match result {
        Ok(value) => {
            let index = value.get("index").and_then(Value::as_u64).and_then(|index| usize::try_from(index).ok());
            let created = index.and_then(|index| app.session.docs.get(index)).map(|doc| doc.uid);
            if let (Some(uid), Some(bytes)) = (created, &bytes) {
                opened.record(app, uid, name, bytes);
            }
            (Reply::Done { result: text_result(&value), file: None }, created)
        }
        Err(message) => (Reply::Done { result: error_result(&message), file: None }, None),
    }
}

/// `save`: the bound tab's bytes in `format`, or from protocol 4 its `layout` printed to PDF, or an
/// Excel workbook or Word document of a table ([`office`]). The tab keeps its own path and title,
/// so the user's Ctrl+S still saves where it did.
fn save(app: &mut CadApp, ctx: &egui::Context, protocol: u32, args: &Value, inline: bool) -> Reply {
    let Some(format) = args.get("format").and_then(Value::as_str).filter(|format| SAVE_FORMATS.contains(format)) else {
        return bad_request("`format` must be one of dwg, dxf, pdf, png, svg, xlsx, docx.");
    };
    // pi-core sends `layout` only to a protocol-4 app, so an older request keeps saving as before.
    let layout = match args.get("layout").filter(|_| protocol >= PROTOCOL_4) {
        None | Some(Value::Null) => None,
        Some(Value::String(layout)) => Some(layout.as_str()),
        Some(_) => return bad_request("`layout` must be a layout name."),
    };
    if layout.is_some() && format != "pdf" {
        return bad_request("`layout` needs format pdf.");
    }
    let stem = match args.get("name") {
        None | Some(Value::Null) => Some(title_stem(app.session.state().map(|doc| doc.title.as_str()).unwrap_or(""))),
        Some(Value::String(name)) => nfc_stem(name),
        Some(_) => None,
    };
    let stem = match stem {
        Some(stem) => stem,
        None => {
            return bad_request("The name may contain only letters, digits, spaces and - _ . ( ), 1 to 100 characters, not starting with a dot.");
        }
    };
    if office::FORMATS.contains(&format) {
        return office::save(app, ctx, format, args, &stem, inline);
    }
    if office::has_content(args) {
        return bad_request("`title`, `text`, `columns` and `rows` need format xlsx or docx.");
    }
    let command = match layout {
        Some(layout) => json!({"command": "plot", "params": {"layout": layout}}),
        None => json!({"command": "document.bytes", "params": {"format": format}}),
    };
    let saved = cadcraft_engine::lisp::trust::with_mcp_input(|| AppBackend { app, ctx, render: None }.call("engine.execute", command));
    let mut value = match saved {
        Ok(value) => value,
        Err(message) => return Reply::Done { result: error_result(&message), file: None },
    };
    let Some(data) = value.as_object_mut().and_then(|object| object.remove("data")).and_then(|data| data.as_str().map(str::to_owned)) else {
        return Reply::refused(ErrorCode::Internal, "The drawing could not be written.");
    };
    let bytes = value.get("bytes").and_then(Value::as_u64).unwrap_or_else(|| decoded_len(&data) as u64);
    if let Some(refusal) = files::route_refusal(files::save_route(format, bytes, inline), "The drawing is larger than 50 MiB in this format.") {
        return bad_request(refusal);
    }
    let name = format!("{stem}.{format}");
    if let Some(object) = value.as_object_mut() {
        object.insert("name".into(), json!(name));
    }
    Reply::Done { result: text_result(&value), file: Some(SavedFile::inline(name, data)) }
}

/// Every text part of `reply` with local paths cut to their file names: the tabs' own paths
/// exactly, and any other Windows drive or UNC path.
fn hide_reply_paths(app: &CadApp, reply: Reply) -> Reply {
    let Reply::Done { mut result, file } = reply else { return reply };
    let known: Vec<&str> = app.session.docs.iter().filter_map(|doc| doc.path.as_deref()).collect();
    if let Some(parts) = result.get_mut("content").and_then(Value::as_array_mut) {
        for part in parts {
            if part.get("type").and_then(Value::as_str) != Some("text") {
                continue;
            }
            if let Some(text) = part.get_mut("text")
                && let Some(original) = text.as_str()
            {
                *text = json!(hide_paths(original, &known));
            }
        }
    }
    Reply::Done { result, file }
}

/// The last component of a Windows or Unix path.
fn file_name(path: &str) -> &str {
    path.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or(path)
}

pub fn hide_paths(text: &str, known: &[&str]) -> String {
    let mut text = text.to_owned();
    let mut known: Vec<&str> = known.iter().copied().filter(|path| !path.is_empty()).collect();
    // Longest first, so a path is not cut short by another that is its prefix.
    known.sort_by_key(|path| std::cmp::Reverse(path.len()));
    for path in known {
        let name = file_name(path);
        // Replies are JSON text, where every backslash is doubled.
        let escaped = serde_json::to_string(path).unwrap_or_default();
        let escaped = escaped.trim_start_matches('"').trim_end_matches('"');
        text = text.replace(escaped, name).replace(path, name);
    }
    strip_directories(&text)
}

fn is_segment_char(c: char) -> bool {
    !c.is_control() && !"\\/\"'<>|*?:".contains(c)
}

/// The length of the run of `sep` at `at`.
fn run_len(chars: &[char], at: usize, sep: char) -> usize {
    chars.get(at..).map_or(0, |rest| rest.iter().take_while(|&&c| c == sep).count())
}

/// Where the file name of a path starting at `at` begins, when one starts there: after
/// `X:` + separator and every directory, or after `\\server\` and every directory.
fn directories_end(chars: &[char], at: usize) -> Option<usize> {
    let before = at.checked_sub(1).and_then(|i| chars.get(i)).copied();
    let first = *chars.get(at)?;
    let (sep, width, mut pos, needs_directory) = if first.is_ascii_alphabetic() && chars.get(at + 1) == Some(&':') {
        if before.is_some_and(char::is_alphanumeric) {
            return None;
        }
        let sep = *chars.get(at + 2).filter(|&&c| c == '\\' || c == '/')?;
        let width = run_len(chars, at + 2, sep);
        (sep, width, at + 2 + width, false)
    } else if first == '\\' {
        if before.is_some_and(|c| is_segment_char(c) || c == '\\') {
            return None;
        }
        // `\\server` in plain text, `\\\\server` in JSON text.
        let run = run_len(chars, at, '\\');
        if run < 2 || !run.is_multiple_of(2) {
            return None;
        }
        ('\\', run / 2, at + run, true)
    } else {
        return None;
    };
    let mut last = pos;
    let mut directories = 0;
    loop {
        let segment_end = pos + chars.get(pos..).map_or(0, |rest| rest.iter().take_while(|&&c| is_segment_char(c)).count());
        if segment_end == pos {
            break;
        }
        // A different run of backslashes is a JSON escape (`\n`, `\"`), not a separator.
        let next = segment_end + width;
        if run_len(chars, segment_end, sep) != width || !chars.get(next).copied().is_some_and(is_segment_char) {
            break;
        }
        directories += 1;
        pos = next;
        last = pos;
    }
    (!needs_directory || directories > 0).then_some(last)
}

fn strip_directories(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        if let Some(end) = directories_end(&chars, at) {
            at = end;
            continue;
        }
        out.push(c);
        at += 1;
    }
    out
}

#[cfg(test)]
mod tests;
