//! The "Pi Cad" panel (View ▸ Pi Cad, or the status bar's AI button): the chat list, the open
//! chat with its tool steps, files and approval cards, and the input. Everything it shows comes
//! from the host each frame; what the user does goes back to the host, which answers later.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;

use cadcraft_engine::AiPick;
use egui::load::SizedTexture;
use egui::{Align, Key, KeyboardShortcut, Layout, Margin, Modifiers, RichText, Sense, Stroke, vec2};
use serde_json::{Value, json};

use super::attachments::ChipAction;
use super::composer::Composer;
use super::markdown::{self, Block};
use super::model::{AgentChoice, ChatLink, ChatMessage, ChatSummary, Conversation, FileFetch, ProjectChoice, ReadOnly, Upload, UploadStatus};
use super::pointing::payload::{PointedItem, payload};
use super::viewer::{self, ViewerAction};
use super::{AssistantHost, approval, attachments, chat_list, check, delegate, form, pointing, review, underlay_line};
use crate::docking::Panel;
use crate::{CadApp, FileKind};

mod task_card;
mod task_form;

pub const COMMAND: &str = "ui.panel.assistant";

/// What the "Đính kèm…" picker offers.
pub const ATTACH_KIND: FileKind = FileKind {
    label: "Files for the assistant",
    extensions: &[
        "pdf", "docx", "xlsx", "doc", "xls", "ppt", "pptx", "csv", "txt", "md", "dwg", "dxf", "ifc", "e2k", "f2k", "$sf", "zip", "rar", "7z", "png", "jpg",
        "jpeg", "webp",
    ],
};
/// pi-core takes at most this many attachments with one message.
const MAX_DRAFTS: usize = 10;

/// How long a confirmation (an approval answered, a file saved) stays.
const NOTICE_MS: f64 = 4000.0;
/// The longest tool result shown when a step is expanded.
const MAX_DETAIL: usize = 20_000;
/// Decoded images kept; more are forgotten at once (they decode again when shown).
const MAX_IMAGES: usize = 32;
/// Parsed replies kept; more are forgotten at once.
const MAX_PARSED: usize = 256;
const PICKER_WIDTH: f32 = 140.0;

/// What the panel keeps between frames; the conversation itself is the host's.
#[derive(Default)]
pub struct State {
    /// A file from the chat just saved where the user chose; the app's card offers to open it.
    saved_path: Option<String>,
    tasks: task_card::TaskCards,
    /// "Giao việc theo mẫu", open in place of the chat.
    task_form: task_form::TaskForm,
    /// What is typed for the next message, on [`Self::draft_tab`].
    draft: String,
    /// The tab (`DocState::uid`, `None` with no drawing open) `draft` belongs to; `None` before the first frame.
    draft_tab: Option<Option<u64>>,
    /// What was typed on the other tabs.
    tab_drafts: HashMap<Option<u64>, String>,
    show_chats: bool,
    chat_list: chat_list::ListState,
    notice: Option<(String, f64)>,
    /// Tool steps the user opened: (chat id, position in the chat).
    expanded: HashSet<(String, usize)>,
    /// Delegated tasks whose answer the user opened: (call id, task).
    answers: HashSet<(String, usize)>,
    images: HashMap<String, Option<egui::TextureHandle>>,
    /// Files whose save dialog waits for their bytes.
    saving: HashSet<String>,
    /// Files whose "Mở ngay" waits for their bytes.
    opening: HashSet<String>,
    /// Result files the user pressed a button on: their cards show how the fetch goes.
    fetched: HashSet<String>,
    /// What "Mở ngay" opens once the panel has the app again.
    open_now: Option<result_file::Opening>,
    parsed: HashMap<u64, Rc<Vec<Block>>>,
    pub(crate) pointing: pointing::Pointing,
    pub(super) review: review::Review,
    /// The input takes the keys the next time the panel draws (after "Hỏi Pi Cad về chỗ này").
    pub(super) focus_input: bool,
    /// Files added to the next message, in the order added.
    drafts: Vec<DraftFile>,
    /// The input had the keys when the panel last drew.
    input_focused: bool,
    /// Where the panel's chat (with its input) last drew; `None` while it shows no input.
    rect: Option<egui::Rect>,
    /// The server refused an upload as unknown: no "Đính kèm…" until the next connection.
    attach_off: bool,
    /// What the user has entered in each form card: instance id → field id → draft.
    forms: HashMap<String, HashMap<String, form::FieldDraft>>,
    /// The chat picture open in its own window.
    viewer: Option<viewer::Viewer>,
    /// The message box's height: grown with the text, or as the user dragged it ([`super::composer`]).
    pub(crate) composer: Composer,
}

/// A file added to the next message; the host uploads it under `key`.
pub(super) struct DraftFile {
    pub key: u64,
    pub name: String,
    pub size: u64,
    /// The file on disk; the desktop sends it from there in parts, so it is read here only on demand.
    pub path: Option<std::path::PathBuf>,
    /// Its bytes when it has no path (a drop with no file behind it).
    pub bytes: Option<Arc<[u8]>>,
}

/// The largest file read whole to be placed on the drawing (PDF import, underlay) or shown as a thumbnail.
const PLACE_MAX_BYTES: u64 = 256 * 1024 * 1024;
pub(super) const THUMBNAIL_MAX_BYTES: u64 = 32 * 1024 * 1024;

impl DraftFile {
    /// Its bytes (read from disk for a file there) when it is at most `max` bytes.
    pub(super) fn read(&self, max: u64) -> Result<Vec<u8>, String> {
        if self.size > max {
            return Err(crate::tf!("{name} quá lớn để mở ở đây ({size}).", name = self.name, size = size_text(self.size)));
        }
        match (&self.bytes, &self.path) {
            (Some(bytes), _) => Ok(bytes.to_vec()),
            (None, Some(path)) => std::fs::read(path).map_err(|error| crate::tf!("Can't read {path}: {error}", path = path.display(), error = error)),
            (None, None) => Err(String::new()),
        }
    }
}

impl State {
    pub(super) fn notify(&mut self, text: impl Into<String>) {
        self.notice = Some((text.into(), crate::now_ms()));
    }

    fn parsed(&mut self, text: &str) -> Rc<Vec<Block>> {
        let mut hasher = DefaultHasher::new();
        text.hash(&mut hasher);
        let key = hasher.finish();
        if let Some(blocks) = self.parsed.get(&key) {
            return blocks.clone();
        }
        if self.parsed.len() >= MAX_PARSED {
            self.parsed.clear();
        }
        let blocks = Rc::new(markdown::parse(text));
        self.parsed.insert(key, blocks.clone());
        blocks
    }
}

/// Only a host with the chat connection has the panel's menu item and status bar button.
pub fn enabled(app: &CadApp) -> bool {
    app.services.assistant.is_some()
}

fn can_send(link: ChatLink, agents: &AgentChoice) -> bool {
    link == ChatLink::Online && agents.selected.is_some()
}

/// Whether a message the user writes now reaches an agent: the chat is online and has one.
pub fn connected(app: &CadApp) -> bool {
    app.services.assistant.as_ref().is_some_and(|host| can_send(host.state(), &host.agents()))
}

/// `ui.panel.assistant`: from the View menu or the status bar it shows the panel, or hides it
/// when it shows; JSON calls only open it.
pub fn route(app: &mut CadApp, id: &str, params: &Value) -> Option<Result<Value, String>> {
    if id != COMMAND {
        return None;
    }
    let panel = Panel::Assistant.id();
    if params.is_null() && crate::docking::showing(&app.ui.docking.layout, Panel::Assistant) {
        return Some(crate::docking::command(app, false, &json!({"operation": "close", "panel": panel})));
    }
    // A rename of the agent on pi-core shows without a restart.
    if let Some(host) = &app.services.assistant {
        host.reload_agents();
    }
    Some(crate::docking::command(app, false, &json!({"operation": "open", "panel": panel})))
}

/// The panel's input has the keys, so a picture pasted now is for the next message.
pub fn input_focused(app: &CadApp) -> bool {
    app.assistant.input_focused && enabled(app) && crate::docking::showing(&app.ui.docking.layout, Panel::Assistant)
}

/// Adds a picture pasted into the panel's input to the next message.
pub fn paste_image(app: &mut CadApp, png: Vec<u8>) {
    let Some(host) = app.services.assistant.clone() else { return };
    add_draft(&mut app.assistant, host.as_ref(), "clipboard.png", png.into());
}

/// The panel's chat when files let go now would go to the next message: the panel is shown, has
/// an assistant, and the pointer is over it.
pub fn drop_target(app: &CadApp, ctx: &egui::Context) -> Option<egui::Rect> {
    app.services.assistant.as_ref()?;
    let pointer = ctx.input(|i| i.pointer.latest_pos())?;
    let rect = app.assistant.rect.filter(|rect| rect.contains(pointer))?;
    crate::docking::showing(&app.ui.docking.layout, Panel::Assistant).then_some(rect)
}

/// Before the app opens this frame's dropped files: those dropped on the panel's chat go to the
/// next message instead.
pub fn take_drops(app: &mut CadApp, ctx: &egui::Context) {
    let Some(host) = app.services.assistant.clone() else { return };
    if drop_target(app, ctx).is_none() {
        return;
    }
    for file in ctx.input_mut(|i| std::mem::take(&mut i.raw.dropped_files)) {
        let path = file.path();
        if path.is_file() {
            add_draft_path(&mut app.assistant, host.as_ref(), path);
            continue;
        }
        let name = path.file_name().map_or_else(|| path.to_string_lossy().into_owned(), |name| name.to_string_lossy().into_owned());
        match dropped_bytes(&file) {
            Ok(bytes) => add_draft(&mut app.assistant, host.as_ref(), &name, bytes.into()),
            Err(error) => app.assistant.notify(crate::tf!("Can't read {path}: {error}", path = path.display(), error = error)),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn dropped_bytes(file: &egui::DroppedFileHandle) -> Result<Vec<u8>, String> {
    file.bytes()
}

/// Never reached: the web build has no assistant host, and its page reads dropped files itself.
#[cfg(target_arch = "wasm32")]
fn dropped_bytes(_file: &egui::DroppedFileHandle) -> Result<Vec<u8>, String> {
    Err(String::new())
}

/// Whether another file may join the next message; says why not.
fn room_for_draft(state: &mut State) -> bool {
    if state.attach_off {
        state.notify(attach_unsupported());
        return false;
    }
    if state.drafts.len() >= MAX_DRAFTS {
        state.notify(crate::tl!("Tối đa 10 tệp mỗi tin nhắn."));
        return false;
    }
    true
}

fn add_draft(state: &mut State, host: &dyn AssistantHost, name: &str, bytes: Arc<[u8]>) {
    if !room_for_draft(state) {
        return;
    }
    let key = host.upload(name, bytes.clone());
    // Key 0: the host was busy and started nothing.
    if key != 0 {
        state.drafts.push(DraftFile { key, name: name.to_owned(), size: bytes.len() as u64, path: None, bytes: Some(bytes) });
    }
}

/// A file on disk joins the next message: the host sends it from there (PIH V06: in parts, up to 2 GB).
fn add_draft_path(state: &mut State, host: &dyn AssistantHost, path: &std::path::Path) {
    if !room_for_draft(state) {
        return;
    }
    match upload_path(host, path) {
        Ok(Some(draft)) => state.drafts.push(draft),
        Ok(None) => {}
        Err(error) => state.notify(error),
    }
}

/// Starts uploading the file at `path` from disk; `None` when the host was busy and started nothing.
fn upload_path(host: &dyn AssistantHost, path: &std::path::Path) -> Result<Option<DraftFile>, String> {
    let name = path.file_name().map_or_else(|| path.to_string_lossy().into_owned(), |name| name.to_string_lossy().into_owned());
    let size = std::fs::metadata(path).map_err(|error| crate::tf!("Can't read {path}: {error}", path = path.display(), error = error))?.len();
    let key = host.upload_file(path);
    // Key 0: the host was busy and started nothing.
    Ok((key != 0).then(|| DraftFile { key, name, size, path: Some(path.to_path_buf()), bytes: None }))
}

/// A task's "Chọn tệp…" or "Đính kèm" (form 3): the picked files upload for `target`'s field, while
/// the task has room.
fn pick_task_files(app: &CadApp, state: &mut State, host: &dyn AssistantHost, target: &task_form::PickFor) {
    let mut error = None;
    for path in app.services.open_files(&ATTACH_KIND) {
        let (files, field) = match target {
            task_form::PickFor::Form(field) => (state.task_form.form3_files(), field),
            task_form::PickFor::Card { task, field } => (state.tasks.files_for(task), field),
        };
        let Some(files) = files else { return };
        if !files.take_room() {
            break;
        }
        match upload_path(host, std::path::Path::new(&path)) {
            Ok(Some(draft)) => files.add(draft, field.clone()),
            Ok(None) => {}
            Err(why) => error = Some(why),
        }
    }
    if let Some(error) = error {
        state.notify(error);
    }
}

fn attach_unsupported() -> &'static str {
    crate::tl!("Máy chủ pi-core chưa hỗ trợ đính kèm từ UbotCAD.")
}

/// The hosts' upload states of the drafts, in order. A draft the server refused as unknown goes,
/// and attaching stops until the next connection.
fn draft_statuses(state: &mut State, host: &dyn AssistantHost) -> Vec<Option<UploadStatus>> {
    let mut statuses = Vec::with_capacity(state.drafts.len());
    let mut refused = Vec::new();
    for draft in &state.drafts {
        match host.upload_state(draft.key) {
            Some(Upload { status: UploadStatus::Unsupported, .. }) => refused.push(draft.key),
            upload => statuses.push(upload.map(|upload| upload.status)),
        }
    }
    if !refused.is_empty() {
        for key in &refused {
            remove_draft(state, host, *key);
        }
        if !state.attach_off {
            state.attach_off = true;
            state.notify(attach_unsupported());
        }
    }
    statuses
}

fn remove_draft(state: &mut State, host: &dyn AssistantHost, key: u64) {
    host.forget_upload(key);
    state.drafts.retain(|draft| draft.key != key);
    state.images.remove(&attachments::thumbnail_key(key));
}

/// "Đính kèm…": the host's picker chooses the files, sent from disk.
fn attach_picked(app: &CadApp, state: &mut State, host: &dyn AssistantHost) {
    for path in app.services.open_files(&ATTACH_KIND) {
        add_draft_path(state, host, std::path::Path::new(&path));
    }
}

/// A form's "Chọn tệp…": the picked files upload for that field.
fn pick_form_files(app: &CadApp, state: &mut State, host: &dyn AssistantHost, instance_id: &str, field_id: &str) {
    for path in app.services.open_files(&ATTACH_KIND) {
        let key = host.upload_file(std::path::Path::new(&path));
        // Key 0: the host was busy and started nothing.
        if key != 0 {
            state.forms.entry(instance_id.to_owned()).or_default().entry(field_id.to_owned()).or_default().files.push(key);
        }
    }
}

/// The typed text stays with the tab it was typed on, as each tab has its own conversation.
fn keep_draft_with_tab(app: &mut CadApp) {
    let tab = app.session.state().ok().map(|st| st.uid);
    let docs = &app.session.docs;
    let state = &mut app.assistant;
    match state.draft_tab {
        Some(seen) if seen == tab => {}
        Some(seen) => {
            let typed = std::mem::take(&mut state.draft);
            if !typed.is_empty() {
                state.tab_drafts.insert(seen, typed);
            }
            state.tab_drafts.retain(|uid, _| uid.is_none_or(|uid| docs.iter().any(|doc| doc.uid == uid)));
            state.draft = state.tab_drafts.remove(&tab).unwrap_or_default();
            state.draft_tab = Some(tab);
        }
        None => state.draft_tab = Some(tab),
    }
}

/// What UNDERLAY placed goes into the next message as one line, for the assistant to draw over.
fn take_underlay(app: &mut CadApp) {
    let Some(done) = app.session.take_underlay_done() else { return };
    let insunits = app.session.doc().map_or(0, |doc| doc.header.i64("INSUNITS", 0));
    let line = underlay_line::underlay_line(&done, underlay_line::unit_name(insunits));
    let state = &mut app.assistant;
    if !state.draft.is_empty() && !state.draft.ends_with('\n') {
        state.draft.push('\n');
    }
    state.draft.push_str(&line);
    state.notify(if done.calibrated {
        crate::tl!("Đã đặt ảnh nền.")
    } else {
        crate::tl!("Đã đặt ảnh nền (chưa hiệu chỉnh tỷ lệ).")
    });
}

/// "Đặt làm ảnh nền" and "Nhập nét PDF" start their command on the drawing in view with the
/// chip's file; the chip stays for the message.
fn place_draft(app: &mut CadApp, state: &mut State, key: u64, pdf: bool) {
    let Some(draft) = state.drafts.iter().find(|draft| draft.key == key) else { return };
    if app.session.state().is_err() {
        state.notify(crate::tl!("Mở một bản vẽ trước."));
        return;
    }
    let name = draft.name.clone();
    let bytes = match draft.read(PLACE_MAX_BYTES) {
        Ok(bytes) => bytes,
        Err(error) => {
            state.notify(error);
            return;
        }
    };
    let started = if pdf { crate::pdf_import::start(app, &name, bytes) } else { start_underlay(app, &name, bytes) };
    if let Err(error) = started {
        state.notify(error);
    }
}

fn start_underlay(app: &mut CadApp, name: &str, bytes: Vec<u8>) -> Result<(), String> {
    app.session.start_underlay_from_bytes(name, bytes).map_err(|error| crate::i18n::echo(&error.to_string()).into_owned())
}

/// The viewer window, and what its buttons ask for.
fn viewer_window(ctx: &egui::Context, app: &mut CadApp, state: &mut State, host: &dyn AssistantHost) {
    let Some(mut open) = state.viewer.take() else { return };
    let texture = texture(ctx, state, host, &open.id);
    let action = viewer::show(ctx, &mut open, texture.as_ref());
    match action {
        Some(ViewerAction::Close) => return,
        Some(ViewerAction::Save) => result_file::save(app, state, host, &open.id, &open.name),
        Some(ViewerAction::Underlay) => {
            if app.session.state().is_err() {
                state.notify(crate::tl!("Mở một bản vẽ trước."));
            } else if let FileFetch::Ready(bytes, _) = host.file(&open.id)
                && let Err(error) = start_underlay(app, &open.name, bytes.to_vec())
            {
                state.notify(error);
            }
        }
        None => {}
    }
    state.viewer = Some(open);
}

pub fn body(app: &mut CadApp, ui: &mut egui::Ui) {
    let Some(host) = app.services.assistant.clone() else {
        let name = super::name::name(app);
        ui.add(egui::Label::new(crate::tf!("{agent} không có trong bản dựng này.", agent = name)).wrap());
        return;
    };
    keep_draft_with_tab(app);
    take_underlay(app);
    let link = host.state();
    let margin = Margin::symmetric(6, 4);
    if link != ChatLink::Online {
        app.assistant.attach_off = false;
    }
    match link {
        ChatLink::Unpaired => {
            app.assistant.rect = None;
            app.assistant.input_focused = false;
            egui::Frame::NONE.inner_margin(margin).show(ui, |ui| unpaired(app, ui));
            return;
        }
        ChatLink::Unsupported => {
            app.assistant.rect = None;
            app.assistant.input_focused = false;
            egui::Frame::NONE.inner_margin(margin).show(ui, |ui| {
                ui.add(egui::Label::new(crate::tl!("Máy chủ pi-core chưa hỗ trợ chat trong UbotCAD.")).wrap());
            });
            return;
        }
        _ => {}
    }
    app.assistant.rect = Some(ui.max_rect());
    pointing::resume(app);
    let mut state = std::mem::take(&mut app.assistant);
    state.composer.begin(ui);
    let agents = host.agents();
    let chats = host.chats();
    let current = host.current();
    let open_chat = current.as_ref().and_then(|chat| chat.id.clone());
    {
        let State { task_form, drafts, .. } = &mut state;
        task_form.follow_chat(open_chat.as_deref(), drafts, host.as_ref());
        // "Lấy tệp ở ô chat": while a form 3 form is open, the files attached below (or dropped on the panel) go into it.
        if let Some(files) = task_form.form3_files() {
            files.take_from_chat(drafts, host.as_ref());
        }
    }
    let running = current.as_ref().is_some_and(|chat| chat.running);
    let read_only = current.as_ref().and_then(|chat| chat.read_only.clone());
    let can_send = can_send(link, &agents);
    let drawing = app.session.state().ok().map(|st| st.title.clone());
    let writable = link == ChatLink::Online && read_only.is_none();
    egui::Panel::top("assistant-header").resizable(false).frame(egui::Frame::NONE.inner_margin(margin)).show(ui, |ui| {
        header(ui, &mut state, host.as_ref(), &agents, &chats, current.as_ref(), drawing.as_deref(), writable);
        banners(ui, host.as_ref(), link, &agents);
        waiting_banner(ui, app);
    });
    let mut input_panel = egui::Panel::bottom("assistant-input").resizable(false).frame(egui::Frame::NONE.inner_margin(margin));
    // Exactly the input's height (it is laid out top down: a panel a pass behind would cut its bottom row off).
    if read_only.is_some() {
        state.composer.idle();
    } else if let Some(area) = state.composer.area() {
        input_panel = input_panel.exact_size(area);
    }
    input_panel.show(ui, |ui| match &read_only {
        Some(why) => {
            state.input_focused = false;
            read_only_notice(ui, why);
        }
        None => input(ui, app, &mut state, host.as_ref(), can_send, running),
    });
    if read_only.is_none() {
        state.composer.finish(ui.ctx(), margin.sum().y);
    }
    let mut reviewed = None;
    let mut checked = None;
    egui::CentralPanel::default_margins().frame(egui::Frame::NONE.inner_margin(margin)).show(ui, |ui| {
        if state.show_chats {
            egui::ScrollArea::vertical().id_salt("assistant-chats").auto_shrink([false, false]).show(ui, |ui| {
                let open = current.as_ref().and_then(|chat| chat.id.as_deref());
                if let Some(id) = chat_list::show(ui, &mut state.chat_list, host.as_ref(), &chats, open) {
                    host.open_chat(Some(&id));
                    state.show_chats = false;
                }
            });
            return;
        }
        if state.task_form.is_open(open_chat.as_deref()) {
            egui::ScrollArea::vertical().id_salt("assistant-task-form").auto_shrink([false, false]).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let State { task_form, drafts, .. } = &mut state;
                if let Some(field) = task_form.show(ui, host.as_ref(), writable, drafts) {
                    pick_task_files(app, &mut state, host.as_ref(), &task_form::PickFor::Form(field));
                }
            });
            return;
        }
        egui::ScrollArea::vertical().id_salt("assistant-chat").auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
            ui.set_width(ui.available_width());
            match &current {
                Some(chat) => checked = conversation(ui, app, &mut state, host.as_ref(), chat, writable),
                None => empty_chat(ui),
            }
            reviewed = review::cards(ui, app, &state.review);
        });
    });
    if let Some(action) = reviewed {
        review::apply(app, &mut state, action);
    }
    if let Some(action) = checked {
        check::apply(app, action);
    }
    viewer_window(ui.ctx(), app, &mut state, host.as_ref());
    if let Some(opening) = state.open_now.take() {
        result_file::run(app, &mut state, opening);
    }
    if let Some(path) = state.saved_path.take() {
        app.saved_file(&path);
    }
    app.assistant = state;
}

fn unpaired(app: &mut CadApp, ui: &mut egui::Ui) {
    ui.add(egui::Label::new(crate::tl!("Chưa kết nối pi-core.")).wrap());
    if ui.add_enabled(crate::picore::enabled(app), egui::Button::new(crate::tl!("Kết nối pi-core"))).clicked()
        && let Err(error) = app.run(crate::picore::COMMAND, Value::Null)
    {
        app.set_status(error);
    }
}

fn header(
    ui: &mut egui::Ui,
    state: &mut State,
    host: &dyn AssistantHost,
    agents: &AgentChoice,
    chats: &[ChatSummary],
    current: Option<&Conversation>,
    drawing: Option<&str>,
    writable: bool,
) {
    let named = match drawing {
        Some(title) => crate::tf!("Bản vẽ: {title}", title = title),
        None => crate::tl!("Chưa mở bản vẽ nào").to_owned(),
    };
    ui.add(egui::Label::new(RichText::new(named).strong()).truncate());
    ui.horizontal_wrapped(|ui| {
        if ui.selectable_label(state.show_chats, crate::tl!("Lịch sử chat")).clicked() {
            state.show_chats = !state.show_chats;
            // Chats begun elsewhere (another window, the web) since the list was last asked.
            if state.show_chats {
                host.reload_chats();
                state.task_form.close(&mut state.drafts, host);
            }
        }
        if ui.button(crate::tl!("Chat mới")).clicked() {
            host.open_chat(None);
            state.show_chats = false;
            state.task_form.close(&mut state.drafts, host);
        }
        task_form_button(ui, state, host, current, writable);
        if agents.shows_picker() {
            let selected = agents.selected.as_ref().and_then(|id| agents.agents.iter().find(|agent| &agent.id == id));
            let shown = selected.map_or(String::new(), |agent| agent.name.clone());
            // A combo box does not wrap by itself: start a row of its own when it would overflow.
            // (`available_width` in a wrapping row is the whole row, not what is left of it.)
            let room = |ui: &egui::Ui| ui.available_rect_before_wrap().width();
            if room(ui) < PICKER_WIDTH {
                ui.end_row();
            }
            egui::ComboBox::from_id_salt("assistant-agent")
                .selected_text(shown)
                .width(PICKER_WIDTH.min(room(ui)))
                .truncate()
                .show_ui(ui, |ui| {
                    for agent in &agents.agents {
                        let on = agents.selected.as_deref() == Some(agent.id.as_str());
                        if ui.selectable_label(on, &agent.name).clicked() {
                            host.select_agent(&agent.id);
                        }
                    }
                })
                .response
                .on_hover_text(crate::tl!("Agent cho chat mới"));
        }
        let projects = host.projects();
        if projects.available {
            project_picker(ui, host, &projects);
        }
        if projects.shows_save_version() {
            let (label, hover) = if projects.ubotbuild {
                (
                    crate::tl!("Lưu lên CDE"),
                    crate::tl!("Lưu bản vẽ đang mở thành phiên bản mới trong CDE (vùng WIP) của dự án UbotBuild mà chat đã gắn"),
                )
            } else {
                (crate::tl!("Lưu phiên bản"), crate::tl!("Lưu bản vẽ đang mở thành một phiên bản trong dự án"))
            };
            let save = ui.add_enabled(host.can_save_version(), egui::Button::new(label));
            if save.on_hover_text(hover).on_disabled_hover_text(hover).clicked() {
                host.save_version();
            }
        }
    });
    if let Some(on) = current.and_then(|chat| chat.auto_check) {
        let mut wanted = on;
        let switch = ui.checkbox(&mut wanted, crate::tl!("Tự kiểm tra sau mỗi lượt vẽ"));
        if switch
            .on_hover_text(crate::tl!("Chỉ kiểm hình học bản vẽ (vị trí, chồng lấn, dầm tựa lên cột…), không thay kiểm tra kết cấu của kỹ sư"))
            .changed()
        {
            host.set_auto_check(wanted);
        }
    }
    let open = current.and_then(|chat| chat.id.as_deref()).and_then(|id| chats.iter().find(|chat| chat.id == id));
    if !state.show_chats
        && let Some(chat) = open
    {
        ui.add(egui::Label::new(RichText::new(chat_list::title(chat)).strong()).truncate());
    }
}

/// "Giao việc": opens the task form for the open chat; in a new chat the task made there opens the chat.
fn task_form_button(ui: &mut egui::Ui, state: &mut State, host: &dyn AssistantHost, current: Option<&Conversation>, writable: bool) {
    let chat = current.and_then(|chat| chat.id.as_deref());
    let open = state.task_form.is_open(chat);
    if ui.add_enabled(writable, egui::Button::selectable(open, crate::tl!("Giao việc"))).clicked() {
        if open {
            state.task_form.close(&mut state.drafts, host);
        } else {
            state.show_chats = false;
            state.task_form.open(host, chat);
        }
    }
}

/// In place of the input when the open chat takes no message. The panel never switches the tab itself.
fn read_only_notice(ui: &mut egui::Ui, why: &ReadOnly) {
    let t = crate::theme::Tokens::get();
    let text = match why {
        ReadOnly::OldChat => crate::tl!("Chat này tạo ở phiên bản cũ. Mở chat mới để tiếp tục.").to_owned(),
        ReadOnly::OtherDrawing(title) => crate::tf!("Chat này thuộc bản vẽ «{title}». Mở bản vẽ đó để tiếp tục.", title = title),
    };
    ui.add(egui::Label::new(RichText::new(text).color(t.text_dim)).wrap());
    ui.painter().hline(ui.max_rect().x_range(), ui.max_rect().top(), Stroke::new(1.0, t.border));
}

/// The project new chats start in; fixed while the open chat already belongs to one.
fn project_picker(ui: &mut egui::Ui, host: &dyn AssistantHost, choice: &ProjectChoice) {
    let none = crate::tl!("Không gắn dự án");
    let shown = match &choice.selected {
        None => none.to_owned(),
        Some(id) => choice.projects.iter().find(|project| &project.id == id).map_or_else(String::new, |project| project.name.clone()),
    };
    let room = |ui: &egui::Ui| ui.available_rect_before_wrap().width();
    if room(ui) < PICKER_WIDTH {
        ui.end_row();
    }
    ui.label(crate::tl!("Dự án"));
    let width = PICKER_WIDTH.min(room(ui));
    let hover = if choice.ubotbuild {
        crate::tl!("Dự án UbotBuild của bản vẽ này; PI CAD gắn chat vào dự án này")
    } else {
        crate::tl!("Dự án cho chat mới")
    };
    ui.add_enabled_ui(!choice.locked, |ui| {
        egui::ComboBox::from_id_salt("assistant-project")
            .selected_text(shown)
            .width(width)
            .truncate()
            .show_ui(ui, |ui| {
                if ui.selectable_label(choice.selected.is_none(), none).clicked() {
                    host.select_project(None);
                }
                for project in &choice.projects {
                    let on = choice.selected.as_deref() == Some(project.id.as_str());
                    if ui.selectable_label(on, &project.name).clicked() {
                        host.select_project(Some(&project.id));
                    }
                }
            })
            .response
            .on_hover_text(hover)
            .on_disabled_hover_text(hover);
    });
}

fn banner(ui: &mut egui::Ui, text: &str) {
    let t = crate::theme::Tokens::get();
    egui::Frame::NONE.fill(t.header).corner_radius(3.0).inner_margin(6.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(text).color(t.warn)).wrap());
    });
}

fn banners(ui: &mut egui::Ui, host: &dyn AssistantHost, link: ChatLink, agents: &AgentChoice) {
    match link {
        ChatLink::Connecting => banner(ui, crate::tl!("Đang kết nối…")),
        ChatLink::Offline => banner(ui, crate::tl!("Mất kết nối, đang thử lại. Lịch sử vẫn xem được.")),
        ChatLink::Replaced => {
            banner(ui, crate::tl!("Cửa sổ UbotCAD khác đang nhận lệnh vẽ."));
            if ui.button(crate::tl!("Dùng cửa sổ này")).clicked() {
                host.take_over();
            }
        }
        _ => {}
    }
    if agents.loaded && agents.agents.is_empty() {
        banner(ui, crate::tl!("Chưa có agent nào bật công cụ UbotCAD; nhờ quản trị bật trong Danh mục Agent."));
    }
}

/// The AI waits for the user's command (pi-core retries while the app refuses it as busy).
fn waiting_banner(ui: &mut egui::Ui, app: &mut CadApp) {
    let now = crate::now_ms();
    let Some(text) = crate::picore::waiting_banner(app, now) else { return };
    banner(ui, &text);
    if ui.button(crate::tl!("Huỷ lệnh của tôi")).clicked() {
        // Bounded as the runner's: a transparent command ends first, then the command or routine around it.
        for _ in 0..4 {
            if !app.session.prompting() && !app.session.lisp_running() {
                break;
            }
            app.session.cancel();
        }
    }
    if let Some(left) = crate::picore::waiting_left_ms(app, now) {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(left.ceil() as u64));
    }
}

fn empty_chat(ui: &mut egui::Ui) {
    let t = crate::theme::Tokens::get();
    ui.add(
        egui::Label::new(RichText::new(crate::tl!("Hỏi trợ lý về bản vẽ đang mở, ví dụ: \"Vẽ lưới trục 6×4 nhịp 6 m\".")).color(t.text_dim)).wrap(),
    );
}

/// The open chat's items; what the user did on a check card comes back to be applied.
fn conversation(
    ui: &mut egui::Ui,
    app: &CadApp,
    state: &mut State,
    host: &dyn AssistantHost,
    chat: &Conversation,
    writable: bool,
) -> Option<check::Action> {
    let t = crate::theme::Tokens::get();
    if chat.loading {
        ui.add(egui::Label::new(RichText::new(crate::tl!("Đang tải lịch sử chat…")).color(t.text_dim)).wrap());
    } else if chat.messages.is_empty() && chat.streaming.is_none() && chat.waiting.is_empty() {
        empty_chat(ui);
    }
    let chat_id = chat.id.clone().unwrap_or_default();
    // A PI Sàn button in an answer opens the app with this drawing and this chat (`ubotapps::Launch`).
    let launch = crate::ubotapps::Launch { drawing_key: app.session.doc().ok().and_then(|d| d.agent.key.clone()), chat: chat.id.clone() };
    ui.data_mut(|d| d.insert_temp(crate::ubotapps::Launch::id(), launch));
    // Its buttons go under the latest report only.
    let latest_check = chat.messages.iter().rposition(|message| matches!(message, ChatMessage::Check(_)));
    let mut action = None;
    for (i, message) in chat.messages.iter().enumerate() {
        ui.push_id(i, |ui| match message {
            ChatMessage::User(text) => user_message(ui, text),
            ChatMessage::Pointed { summary } => pointed_line(ui, summary),
            ChatMessage::Assistant(text) => markdown::show(ui, &state.parsed(text)),
            ChatMessage::Tool { name, drawing_title, ok, detail } => {
                tool_step(ui, state, (chat_id.clone(), i), name, drawing_title.as_deref(), *ok, detail);
            }
            ChatMessage::File { id, name, mime, size } => {
                // A picture too large to come inline is a card like any other file.
                if mime.starts_with("image/") && !matches!(host.file(id), FileFetch::Downloading { .. } | FileFetch::OnDisk(..)) {
                    image(ui, state, host, id, name, mime);
                } else {
                    result_file::show(ui, app, state, host, id, name, *size);
                }
            }
            ChatMessage::Form(card) => {
                let drafts = state.forms.entry(card.instance_id.clone()).or_insert_with(|| form::initial_drafts(card));
                if let Some(values) = form::show(ui, card, drafts, &host.form_state(&card.instance_id), host) {
                    host.submit_form(&card.instance_id, values);
                }
                if let Some(field_id) = form::take_pick(ui, card) {
                    pick_form_files(app, state, host, &card.instance_id, &field_id);
                }
            }
            ChatMessage::Delegate(card) => {
                let open = std::mem::take(&mut state.answers);
                let clicked = delegate::show(ui, card, crate::now_ms() as u64, &open, |text| state.parsed(text));
                state.answers = open;
                if let Some(index) = clicked {
                    let key = (card.call_id.clone(), index);
                    if !state.answers.remove(&key) {
                        state.answers.insert(key);
                    }
                }
            }
            ChatMessage::Ledger(ledger) => check::ledger_card(ui, ledger),
            ChatMessage::Check(report) => {
                if let Some(done) = check::check_card(ui, app, host, report, latest_check == Some(i), writable) {
                    action = Some(done);
                }
            }
            ChatMessage::Unsupported => web_only(ui, app, chat.id.as_deref()),
        });
        ui.add_space(6.0);
    }
    if let Some(text) = &chat.streaming {
        // Shown as it arrives; parsed fresh, since it changes with every piece.
        markdown::show(ui, &markdown::parse(text));
        ui.add_space(6.0);
    }
    for text in &chat.waiting {
        user_message(ui, text);
        ui.with_layout(Layout::top_down(Align::Max), |ui| {
            ui.add(egui::Label::new(RichText::new(crate::tl!("Đang chờ lượt trước xong")).small().color(t.text_dim)));
        });
        ui.add_space(6.0);
    }
    if let Some((task, field)) = state.tasks.show(ui, host, &chat_id, writable && !chat.running) {
        pick_task_files(app, state, host, &task_form::PickFor::Card { task, field });
    }
    for card in &chat.approvals {
        ui.push_id(&card.id, |ui| {
            if let Some(decision) = approval::card(ui, card) {
                host.approve(&card.id, decision);
                state.notify(approval::confirmation(decision));
            }
        });
        ui.add_space(6.0);
    }
    if let Some(error) = &chat.error {
        ui.add(egui::Label::new(RichText::new(error).color(t.warn)).wrap());
    }
    action
}

fn user_message(ui: &mut egui::Ui, text: &str) {
    let t = crate::theme::Tokens::get();
    let width = ui.available_width();
    ui.with_layout(Layout::top_down(Align::Max), |ui| {
        egui::Frame::NONE.fill(t.select_bg).corner_radius(6.0).inner_margin(Margin::symmetric(8, 5)).show(ui, |ui| {
            ui.set_max_width(width * 0.85);
            ui.add(egui::Label::new(RichText::new(text).color(t.text)).wrap());
        });
    });
}

/// What the user pointed at with the message below it, dim, on the bubble's side.
fn pointed_line(ui: &mut egui::Ui, summary: &str) {
    let t = crate::theme::Tokens::get();
    ui.with_layout(Layout::top_down(Align::Max), |ui| {
        ui.add(egui::Label::new(RichText::new(summary).small().color(t.text_dim)).wrap());
    });
}

/// One line, `tool · drawing`; a click shows the raw result under it.
fn tool_step(ui: &mut egui::Ui, state: &mut State, key: (String, usize), name: &str, drawing: Option<&str>, ok: Option<bool>, detail: &str) {
    let t = crate::theme::Tokens::get();
    let line = match drawing {
        Some(title) => format!("{name} · {title}"),
        None => name.to_owned(),
    };
    let open = state.expanded.contains(&key);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        match ok {
            None => {
                ui.add(egui::Spinner::new().size(10.0));
            }
            Some(ok) => {
                let (dot, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                ui.painter().circle_filled(dot.center(), 3.5, if ok { t.text_dim } else { t.warn });
            }
        }
        let color = if ok == Some(false) { t.warn } else { t.text_dim };
        let label = egui::Label::new(RichText::new(line).small().color(color)).truncate();
        if detail.is_empty() {
            ui.add(label);
        } else if ui.add(label.sense(Sense::click())).on_hover_text(crate::tl!("Bấm để xem kết quả")).clicked() {
            if open {
                state.expanded.remove(&key);
            } else {
                state.expanded.insert(key.clone());
            }
        }
    });
    if open && !detail.is_empty() {
        let shown: String = detail.chars().take(MAX_DETAIL).collect();
        egui::Frame::NONE.fill(t.field).corner_radius(3.0).inner_margin(6.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(RichText::new(shown).monospace().small().color(t.text)).wrap());
        });
    }
}

/// File `id`'s picture, decoded once and kept; `None` while its bytes are fetched or when they
/// are not a picture.
fn texture(ctx: &egui::Context, state: &mut State, host: &dyn AssistantHost, id: &str) -> Option<egui::TextureHandle> {
    let FileFetch::Ready(bytes, _) = host.file(id) else { return None };
    if state.images.len() >= MAX_IMAGES && !state.images.contains_key(id) {
        state.images.clear();
    }
    state
        .images
        .entry(id.to_owned())
        .or_insert_with(|| {
            crate::canvas::images::decode(&bytes).map(|image| ctx.load_texture(format!("assistant-{id}"), image, egui::TextureOptions::LINEAR))
        })
        .clone()
}

/// A `cad_render` picture (or any image), scaled down to the panel's width; a click opens it in
/// the viewer.
fn image(ui: &mut egui::Ui, state: &mut State, host: &dyn AssistantHost, id: &str, name: &str, mime: &str) {
    let t = crate::theme::Tokens::get();
    match host.file(id) {
        FileFetch::Pending | FileFetch::Downloading { .. } | FileFetch::OnDisk(..) => {
            ui.add(egui::Label::new(RichText::new(crate::tl!("Đang tải ảnh…")).color(t.text_dim)).wrap());
        }
        FileFetch::Failed(reason) => {
            ui.add(egui::Label::new(RichText::new(crate::tf!("Không tải được {name}: {reason}", name = name, reason = reason)).color(t.warn)).wrap());
        }
        FileFetch::Ready(..) => match texture(&ui.ctx().clone(), state, host, id) {
            Some(texture) => {
                let size = texture.size_vec2();
                let scale = if size.x > 0.0 { (ui.available_width() / size.x).min(1.0) } else { 1.0 };
                let picture = egui::Image::from_texture(SizedTexture::from_handle(&texture)).fit_to_exact_size(size * scale).sense(Sense::click());
                if ui.add(picture).on_hover_text(crate::tl!("Bấm để phóng to")).clicked() {
                    state.viewer = Some(viewer::Viewer { id: id.to_owned(), name: name.to_owned(), mime: mime.to_owned(), view: None });
                }
            }
            None => {
                ui.add(egui::Label::new(RichText::new(crate::tf!("Không xem được ảnh {name}.", name = name)).color(t.warn)).wrap());
            }
        },
    }
}

pub(super) fn size_text(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let n = bytes as f64;
    if n < KB {
        format!("{bytes} B")
    } else if n < KB * KB {
        format!("{:.0} KB", n / KB)
    } else {
        format!("{:.1} MB", n / KB / KB)
    }
}

/// Something only the web app shows (a plan card, a delegated task…): a link to the chat there.
fn web_only(ui: &mut egui::Ui, app: &CadApp, chat: Option<&str>) {
    let t = crate::theme::Tokens::get();
    let server = app.services.picore.as_ref().map(|picore| picore.server()).unwrap_or_default();
    let server = server.trim_end_matches('/');
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(crate::tl!("Nội dung này chỉ xem được trên web.")).italics().color(t.text_dim));
        if let Some(chat) = chat.filter(|_| !server.is_empty()) {
            ui.hyperlink_to(crate::tl!("Mở trên web"), format!("{server}/chat/{chat}"));
        }
    });
}

/// The `cadPointing` of a message sent now: the drawing in view and what is pointed at on it.
fn pointed(app: &CadApp, state: &State) -> Option<Value> {
    let st = app.session.state().ok()?;
    let items: Vec<PointedItem> = state
        .pointing
        .items
        .iter()
        .map(|item| match *item {
            AiPick::Point(p) => PointedItem::Point(p),
            AiPick::Region(a, b) => PointedItem::Region(a, b),
        })
        .collect();
    let selection = (state.pointing.selection_on && !st.selection.is_empty()).then_some(st.selection.as_slice());
    Some(payload(app, st.uid, &items, selection)).filter(|value| !value.is_null())
}

fn input(ui: &mut egui::Ui, app: &mut CadApp, state: &mut State, host: &dyn AssistantHost, can_send: bool, running: bool) {
    let t = crate::theme::Tokens::get();
    state.composer.grip(ui);
    if let Some((text, at)) = &state.notice {
        let age = crate::now_ms() - at;
        if age < NOTICE_MS {
            ui.add(egui::Label::new(RichText::new(text).small().color(t.accent)).wrap());
            let left = std::time::Duration::try_from_secs_f64((NOTICE_MS - age) / 1000.0).unwrap_or_default();
            ui.ctx().request_repaint_after(left);
        } else {
            state.notice = None;
        }
    }
    let mut statuses = draft_statuses(state, host);
    pointing::row(ui, app, state);
    let sent: Vec<u64> = state.drafts.iter().map(|draft| host.upload_state(draft.key).map_or(0, |upload| upload.sent)).collect();
    match attachments::row(ui, &state.drafts, &statuses, &sent, &mut state.images) {
        Some(ChipAction::Remove(key)) => {
            remove_draft(state, host, key);
            statuses = draft_statuses(state, host);
        }
        Some(ChipAction::Underlay(key)) => place_draft(app, state, key, false),
        Some(ChipAction::PdfImport(key)) => place_draft(app, state, key, true),
        None => {}
    }
    let editor = egui::TextEdit::multiline(&mut state.draft)
        .hint_text(crate::tl!("Nhờ trợ lý vẽ, sửa hoặc kiểm tra bản vẽ…"))
        .desired_rows(2)
        .desired_width(f32::INFINITY)
        // Shift+Enter adds a line; Enter alone sends.
        .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter));
    // Grows with the text, then scrolls inside; Enter's hint is on Gửi, a tip over the box would cover what is typed.
    let editor = state.composer.editor(ui, editor);
    if std::mem::take(&mut state.focus_input) {
        editor.request_focus();
    }
    let enter = editor.has_focus()
        && ui.input(|i| {
            i.events.iter().any(|event| matches!(event, egui::Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if modifiers.is_none()))
        });
    state.input_focused = editor.has_focus();
    let has_text = !state.draft.trim().is_empty();
    let files: Vec<String> =
        statuses.iter().filter_map(|status| if let Some(UploadStatus::Ready(id)) = status { Some(id.clone()) } else { None }).collect();
    let uploading = statuses.iter().any(|status| matches!(status, None | Some(UploadStatus::Uploading | UploadStatus::Processing)));
    // A file that failed is left out of the message and says so on its chip; it never holds the rest back.
    let sendable = can_send && !uploading && (has_text || !files.is_empty());
    let row = vec2(ui.available_width(), ui.spacing().interact_size.y);
    let mut send = enter && sendable;
    let mut attach = false;
    let buttons = ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
        let button = ui
            .add_enabled(sendable, egui::Button::new(RichText::new(crate::tl!("Gửi")).strong()))
            .on_hover_text(crate::tl!("Enter để gửi, Shift+Enter để xuống dòng"));
        let button = if uploading { button.on_disabled_hover_text(crate::tl!("Chờ tệp tải lên xong")) } else { button };
        if button.clicked() {
            send = true;
        }
        if running && ui.button(crate::tl!("Dừng")).clicked() {
            host.stop();
        }
        if !state.attach_off
            && ui
                .add_enabled(can_send, egui::Button::new(crate::tl!("Đính kèm…")))
                .on_hover_text(crate::tl!("Đính kèm ảnh, PDF hoặc bản vẽ (Ctrl+V để dán ảnh)"))
                .clicked()
        {
            attach = true;
        }
    });
    state.composer.ended(buttons.response.rect.bottom());
    if attach {
        attach_picked(app, state, host);
    }
    if send {
        let text = state.draft.trim().to_owned();
        host.send(&text, pointed(app, state), &files);
        state.draft.clear();
        for key in state.drafts.iter().map(|draft| draft.key).collect::<Vec<_>>() {
            remove_draft(state, host, key);
        }
        // The selection chip stays: it follows the selection, not the message.
        state.pointing.items.clear();
    }
    ui.painter().hline(ui.max_rect().x_range(), ui.max_rect().top(), Stroke::new(1.0, t.border));
}

mod result_file;
#[cfg(test)]
pub(crate) mod tests;
