//! The chat list: its rows, the chat of the drawing in view, the project it lists, search,
//! rename and delete, and opening a chat from it.

use serde_json::json;

use cadcraft_ui_egui::assistant::{ChatSummary, ProjectChoice, SearchHit};

use super::super::frames::ChatRow;
use super::conversation::Chat;
use super::{Asked, Store};

impl Store {
    /// `sessions.list` of the selected project; without one pi-core lists the chats outside any project.
    pub(super) fn ask_list(&mut self) {
        let params = match &self.projects.selected {
            Some(id) => json!({"projectId": id}),
            None => json!({}),
        };
        self.ask(Asked::List, "sessions.list", params);
    }

    pub fn chats(&self) -> Vec<ChatSummary> {
        self.chats.iter().map(|row| ChatSummary { this_drawing: self.of_drawing(row), ..row.summary.clone() }).collect()
    }

    /// Whether `row`'s drawing is the one in view: the same key, or the same file before its key was saved.
    fn of_drawing(&self, row: &ChatRow) -> bool {
        let (Some((key, path_hash)), Some(drawing)) = (&self.drawing, &row.drawing) else { return false };
        drawing.key == *key || (path_hash.is_some() && drawing.path_hash == *path_hash)
    }

    /// The tab in view changed to the drawing `key` (with its path hash while the key is not in the file).
    pub fn set_drawing(&mut self, drawing: Option<(String, Option<String>)>) {
        if self.drawing != drawing {
            self.drawing = drawing;
            self.drawing_chat = None;
            self.drawing_decided = false;
            self.drawing_generation += 1;
        }
    }

    /// Asks pi-core for the newest chat of the drawing in view in any project: the loaded list
    /// holds one project's chats.
    pub fn ask_drawing_chat(&mut self) {
        let Some((key, path_hash)) = self.drawing.clone() else { return };
        if !self.online() {
            return;
        }
        let mut params = json!({"key": key});
        if let Some(path_hash) = path_hash {
            params["pathHash"] = json!(path_hash);
        }
        self.ask(Asked::DrawingChat(self.drawing_generation), "sessions.drawingChat", params);
    }

    /// Opens `row`, the drawing's chat pi-core found outside the loaded list, as a pick from the
    /// history does; it is listed until its project's list arrives.
    pub(super) fn open_found_chat(&mut self, row: ChatRow) {
        let id = row.summary.id.clone();
        if self.open_id() == Some(id.as_str()) {
            return;
        }
        self.chats.retain(|known| known.summary.id != id);
        self.chats.insert(0, row);
        self.drawing_chat = None;
        self.open_chat(Some(&id));
    }

    /// `sessions.list` again; the loaded list stays until its answer.
    pub fn reload_chats(&mut self) {
        if self.online() {
            self.ask_list();
        }
    }

    /// The tab in view took drawing key `key` from its file's chat; it stays matched.
    pub fn adopted(&mut self, key: String) {
        if let Some((current, _)) = &mut self.drawing {
            *current = key;
        }
    }

    /// True once per drawing in view, as soon as the chat list is known: the time to match it to its chat.
    pub fn take_undecided(&mut self) -> bool {
        let due = self.listed && self.drawing.is_some() && !self.drawing_decided;
        self.drawing_decided |= due;
        due
    }

    /// The newest chat whose drawing is `key`; else, for a file whose key is not saved yet, the
    /// newest chat of the same file, with the key to adopt.
    pub fn chat_for_drawing(&self, key: &str, path_hash: Option<&str>) -> Option<(String, Option<String>)> {
        let newest = |rows: Vec<&ChatRow>| rows.into_iter().rev().max_by(|a, b| a.summary.updated.cmp(&b.summary.updated)).cloned();
        let by_key = newest(self.chats.iter().filter(|row| row.drawing.as_ref().is_some_and(|d| d.key == key)).collect());
        if let Some(row) = by_key {
            return Some((row.summary.id, None));
        }
        let path_hash = path_hash?;
        let row = newest(self.chats.iter().filter(|row| row.drawing.as_ref().is_some_and(|d| d.path_hash.as_deref() == Some(path_hash))).collect())?;
        Some((row.summary.id, row.drawing.map(|d| d.key)))
    }

    /// Offers chat `id` as the drawing's chat instead of opening it.
    pub fn offer_drawing_chat(&mut self, id: String) {
        self.drawing_chat = Some(id);
    }

    /// The offered chat of the drawing in view, while another chat is open.
    pub fn drawing_chat(&self) -> Option<ChatSummary> {
        let id = self.drawing_chat.as_deref().filter(|id| self.open_id() != Some(id))?;
        self.chats().into_iter().find(|chat| chat.id == id)
    }

    pub fn open_chat(&mut self, id: Option<&str>) {
        self.next_generation += 1;
        let generation = self.next_generation;
        let row = id.and_then(|id| self.chats.iter().find(|row| row.summary.id == id));
        let agent_id = row.map(|row| row.agent_id.clone()).filter(|id| !id.is_empty());
        // An existing chat keeps its project: the picker shows it, and the list follows it.
        let project = row.map(|row| row.summary.project_id.clone());
        let project_id = project.clone().flatten();
        self.chat = Some(Chat { id: id.map(str::to_owned), generation, agent_id, project_id, loading: id.is_some(), ..Chat::default() });
        if let Some(project) = project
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

    pub fn projects(&self) -> ProjectChoice {
        ProjectChoice { locked: self.project_locked(), ..self.projects.clone() }
    }

    /// The open chat has an id, or is getting one: it belongs to its project for good.
    fn project_locked(&self) -> bool {
        self.chat.as_ref().is_some_and(|chat| chat.id.is_some() || chat.first_run)
    }

    pub fn select_project(&mut self, id: Option<&str>) {
        let known = id.is_none_or(|id| self.projects.projects.iter().any(|project| project.id == id));
        if self.project_locked() || !known || self.projects.selected.as_deref() == id {
            return;
        }
        self.projects.selected = id.map(str::to_owned);
        if self.online() {
            self.ask_list();
        }
    }
}
