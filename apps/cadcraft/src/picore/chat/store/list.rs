//! The chat list: its rows, the tab in view and its drawing's chat, the project it lists, search,
//! rename and delete, and opening a chat from it.

use serde_json::{Value, json};

use cadcraft_ui_egui::assistant::{ChatKind, ChatSummary, ProjectChoice, SearchHit};

use super::super::frames::{ChatDrawing, ChatRow};
use super::conversation::Chat;
use super::{Asked, Store};

/// pi-core's longest `cadTab` text, in UTF-16 units.
const MAX_TAB_TEXT: usize = 200;

/// The tab a conversation belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabRef {
    pub uid: u64,
    pub key: String,
    pub path_hash: Option<String>,
    pub title: String,
}

impl TabRef {
    /// Whether `drawing` is this tab's: the same key, or the same file before its key was saved.
    pub(super) fn shows(&self, drawing: &ChatDrawing) -> bool {
        drawing.key == self.key || (self.path_hash.is_some() && drawing.path_hash == self.path_hash)
    }

    /// `agent.run`'s `cadTab`.
    pub(super) fn cad_tab(&self) -> Value {
        let mut title = String::new();
        let mut units = 0;
        for c in self.title.chars() {
            units += c.len_utf16();
            if units > MAX_TAB_TEXT {
                break;
            }
            title.push(c);
        }
        let mut tab = json!({"id": self.uid.to_string(), "key": self.key, "title": title});
        if let Some(path_hash) = &self.path_hash {
            tab["pathHash"] = json!(path_hash);
        }
        tab
    }
}

impl Store {
    /// `sessions.list` of the selected project; without one pi-core lists the chats outside any project.
    pub(super) fn ask_list(&mut self) {
        let params = match &self.pi_core_project() {
            Some(id) => json!({"projectId": id}),
            None => json!({}),
        };
        self.ask(Asked::List, "sessions.list", params);
    }

    pub fn chats(&self) -> Vec<ChatSummary> {
        self.rows
            .iter()
            .map(|row| ChatSummary {
                this_drawing: self.view.as_ref().zip(row.drawing.as_ref()).is_some_and(|(tab, drawing)| tab.shows(drawing)),
                kind: row.kind,
                drawing_title: row.drawing.as_ref().map(|drawing| drawing.title.clone()).filter(|title| !title.is_empty()),
                ..row.summary.clone()
            })
            .collect()
    }

    /// The tab in view changed. A tab seen for the first time shows an empty new chat, which the
    /// newest drafter chat of its drawing replaces as soon as one is known.
    pub fn set_view(&mut self, tab: Option<TabRef>) {
        if self.view == tab {
            return;
        }
        let slot = tab.as_ref().map(|tab| tab.uid);
        if let Some(tab) = &tab {
            self.tabs.insert(tab.uid, tab.clone());
        }
        self.view = tab;
        if self.projects.ubotbuild
            && let Some(id) = self.view.as_ref().and_then(|tab| self.drawing_projects.get(&tab.key))
        {
            self.projects.selected = Some(id.clone());
        }
        match self.chats.get_mut(&slot) {
            Some(chat) => chat.unread = false,
            None => {
                let chat = Chat { follow: slot.is_some(), ..self.new_chat() };
                self.chats.insert(slot, chat);
            }
        }
        self.follow_drawing(slot);
    }

    /// A key the tab took from its file's chat, for the app to give the tab: (tab, key).
    pub fn take_adoption(&mut self) -> Option<(u64, String)> {
        self.adoption.take()
    }

    /// Opens the newest drafter chat of tab `slot`'s drawing while the tab's first chat is still
    /// untouched; pi-core is asked when the loaded list, which holds one project's chats, has none.
    pub(super) fn follow_drawing(&mut self, slot: Option<u64>) {
        let Some(tab) = slot.and_then(|uid| self.tabs.get(&uid)).cloned() else { return };
        let Some(generation) = self.chats.get(&slot).filter(|chat| chat.follow && chat.untouched()).map(|chat| chat.generation) else { return };
        if !self.listed {
            return;
        }
        if let Some((id, adopt)) = self.chat_for_drawing(&tab.key, tab.path_hash.as_deref()) {
            if let Some(key) = adopt {
                self.adoption = Some((tab.uid, key));
            }
            self.open_in(slot, Some(&id));
            return;
        }
        if !self.online() {
            return;
        }
        if let Some(chat) = self.chats.get_mut(&slot) {
            chat.follow = false;
        }
        let mut params = json!({"key": tab.key});
        if let Some(path_hash) = &tab.path_hash {
            params["pathHash"] = json!(path_hash);
        }
        self.ask(Asked::DrawingChat(generation), "sessions.drawingChat", params);
    }

    /// Opens `row`, the drawing's chat pi-core found outside the loaded list, on tab `slot`; it is
    /// listed until its project's list arrives.
    pub(super) fn open_found_chat(&mut self, slot: Option<u64>, row: ChatRow) {
        let id = row.summary.id.clone();
        self.rows.retain(|known| known.summary.id != id);
        self.rows.insert(0, row);
        self.open_in(slot, Some(&id));
    }

    /// `sessions.list` again; the loaded list stays until its answer.
    pub fn reload_chats(&mut self) {
        if self.online() {
            self.ask_list();
        }
    }

    /// The newest drafter chat whose drawing is `key`; else, for a file whose key is not saved
    /// yet, the newest drafter chat of the same file, with the key to adopt.
    pub fn chat_for_drawing(&self, key: &str, path_hash: Option<&str>) -> Option<(String, Option<String>)> {
        let drafters = || self.rows.iter().filter(|row| row.kind == ChatKind::Drafter);
        let newest = |rows: Vec<&ChatRow>| rows.into_iter().rev().max_by(|a, b| a.summary.updated.cmp(&b.summary.updated)).cloned();
        let by_key = newest(drafters().filter(|row| row.drawing.as_ref().is_some_and(|d| d.key == key)).collect());
        if let Some(row) = by_key {
            return Some((row.summary.id, None));
        }
        let path_hash = path_hash?;
        let row = newest(drafters().filter(|row| row.drawing.as_ref().is_some_and(|d| d.path_hash.as_deref() == Some(path_hash))).collect())?;
        Some((row.summary.id, row.drawing.map(|d| d.key)))
    }

    /// Opens chat `id`, or a new empty chat with `None`, on the tab in view.
    pub fn open_chat(&mut self, id: Option<&str>) {
        self.open_in(self.slot(), id);
    }

    /// Opens chat `id`, or a new empty chat with `None`, as the conversation of tab `slot`.
    pub(super) fn open_in(&mut self, slot: Option<u64>, id: Option<&str>) {
        self.next_generation += 1;
        let generation = self.next_generation;
        let row = id.and_then(|id| self.rows.iter().find(|row| row.summary.id == id));
        let agent_id = row.map(|row| row.agent_id.clone()).filter(|id| !id.is_empty());
        // An existing chat keeps its project: the picker shows it, and the list follows it.
        let project = row.map(|row| row.summary.project_id.clone());
        let project_id = project.clone().flatten();
        let kind = if id.is_none() { Some(ChatKind::Drafter) } else { row.map(|row| row.kind) };
        let drawing = row.and_then(|row| row.drawing.clone());
        let chat = Chat { id: id.map(str::to_owned), generation, agent_id, project_id, kind, drawing, loading: id.is_some(), ..Chat::default() };
        self.chats.insert(slot, chat);
        // The list shows the project of the chat in view; one opened on another tab waits for its tab.
        if slot == self.slot()
            && let Some(project) = project
            && project != self.projects.selected
        {
            self.projects.selected = project;
            if self.online() {
                self.ask_list();
            }
        }
        if let Some(id) = id
            && self.online()
        {
            self.ask(Asked::History { generation, refresh: false }, "sessions.history", json!({"sessionId": id}));
        }
    }

    pub fn rename_chat(&mut self, id: &str, title: &str) {
        let title = title.trim();
        if self.online() && !title.is_empty() {
            self.ask(Asked::Renamed, "sessions.rename", json!({"sessionId": id, "title": title}));
        }
    }

    pub fn delete_chat(&mut self, id: &str) {
        if self.online() {
            self.ask(Asked::Deleted(id.to_owned()), "sessions.delete", json!({"sessionId": id}));
        }
    }

    /// Searches the user's chats; an empty query only clears the results (pi-core refuses it).
    pub fn search(&mut self, query: &str) {
        self.search_generation += 1;
        self.search_results = None;
        let query = query.trim();
        if self.online() && !query.is_empty() {
            self.ask(Asked::Search(self.search_generation), "sessions.search", json!({"query": query}));
        }
    }

    pub fn search_results(&self) -> Option<Vec<SearchHit>> {
        self.search_results.clone()
    }

    /// The picker shows the project of the chat in view once it has one, else the one new chats use.
    pub fn projects(&self) -> ProjectChoice {
        if self.projects.ubotbuild {
            return ProjectChoice { locked: false, ..self.projects.clone() };
        }
        match self.in_view().filter(|chat| locks_project(chat)) {
            Some(chat) => ProjectChoice { selected: chat.project_id.clone(), locked: true, ..self.projects.clone() },
            None => ProjectChoice { locked: false, ..self.projects.clone() },
        }
    }

    pub fn select_project(&mut self, id: Option<&str>) {
        let known = id.is_none_or(|id| self.projects.projects.iter().any(|project| project.id == id));
        if self.projects.ubotbuild {
            if !known {
                return;
            }
            self.projects.selected = id.map(str::to_owned);
            if let Some(tab) = &self.view {
                match id {
                    Some(id) => self.drawing_projects.insert(tab.key.clone(), id.to_owned()),
                    None => self.drawing_projects.remove(&tab.key),
                };
            }
            return;
        }
        let locked = self.in_view().is_some_and(locks_project);
        if locked || !known || self.projects.selected.as_deref() == id {
            return;
        }
        self.projects.selected = id.map(str::to_owned);
        if self.online() {
            self.ask_list();
        }
    }
}

impl Store {
    /// The pi-core project a new chat starts in; none while the picker lists UbotBuild projects.
    pub(super) fn pi_core_project(&self) -> Option<String> {
        self.projects.selected.clone().filter(|_| !self.projects.ubotbuild)
    }

    /// `agent.run`'s `context` naming the UbotBuild project the drawing is worked on: pi-core reads it as the
    /// user and binds the chat to it.
    pub(super) fn project_context(&self) -> Option<Value> {
        let gid = self.projects.selected.as_ref().filter(|_| self.projects.ubotbuild)?;
        Some(json!({"product_id": "ubotcad", "object_type": "project", "object_id": gid}))
    }
}

/// The chat has an id, or is getting one: it belongs to its project for good.
fn locks_project(chat: &Chat) -> bool {
    chat.id.is_some() || chat.first_run || chat.opening.is_some()
}
