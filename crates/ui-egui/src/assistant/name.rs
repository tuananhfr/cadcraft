//! The assistant's name as the user sees it: the name of UbotCAD's agent on pi-core
//! (`agents.cad`), so an agent renamed on pi-core is renamed in the app too. The panel title, the
//! View menu item, the status bar button and the sentences that name the assistant all use it.

use std::cell::{Cell, RefCell};

use super::model::Agent;
use crate::CadApp;

/// pi-core's own default name for UbotCAD's agent: shown until pi-core has named it once.
pub const DEFAULT_NAME: &str = "PI CAD";

/// pi-core's name for the agent in use: agent `selected` (`default_id` while none is selected),
/// when it is in `agents` and its name is not blank.
pub fn agent_name<'a>(agents: &'a [Agent], selected: Option<&str>, default_id: Option<&str>) -> Option<&'a str> {
    let id = selected.or(default_id)?;
    agents.iter().find(|agent| agent.id == id).map(|agent| agent.name.trim()).filter(|name| !name.is_empty())
}

/// The name to show: pi-core's ([`agent_name`]), else the one `saved` the last time pi-core gave
/// one, else `fallback` (the app's default, [`DEFAULT_NAME`]).
pub fn display_name(agents: &[Agent], selected: Option<&str>, default_id: Option<&str>, saved: Option<&str>, fallback: &str) -> String {
    agent_name(agents, selected, default_id)
        .or_else(|| saved.map(str::trim).filter(|name| !name.is_empty()))
        .unwrap_or(fallback)
        .to_owned()
}

/// The assistant's name now, from the host's agents and the name kept in the prefs.
pub fn name(app: &CadApp) -> String {
    let choice = app.services.assistant.as_ref().map(|host| host.agents()).unwrap_or_default();
    display_name(&choice.agents, choice.selected.as_deref(), None, Some(app.ui.picore_agent_name.as_str()), DEFAULT_NAME)
}

/// Once a frame: keeps pi-core's latest name in the prefs (shown after a restart until pi-core
/// answers again) and in [`current`], for what is drawn without the app at hand (the dock tab).
pub fn refresh(app: &mut CadApp) {
    let choice = app.services.assistant.as_ref().map(|host| host.agents()).unwrap_or_default();
    if let Some(named) = agent_name(&choice.agents, choice.selected.as_deref(), None)
        && named != app.ui.picore_agent_name
    {
        app.ui.picore_agent_name = named.to_owned();
    }
    set_current(&name(app));
}

thread_local! {
    static CURRENT: Cell<&'static str> = const { Cell::new(DEFAULT_NAME) };
    /// Every name [`CURRENT`] has held: one per rename, so keeping them costs next to nothing.
    static KEPT: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

/// The name [`refresh`] last worked out on this thread ([`DEFAULT_NAME`] before the first frame).
pub fn current() -> &'static str {
    CURRENT.with(Cell::get)
}

fn set_current(name: &str) {
    if current() == name {
        return;
    }
    let kept = KEPT.with(|kept| {
        let mut kept = kept.borrow_mut();
        match kept.iter().find(|known| **known == name) {
            Some(known) => *known,
            None => {
                let leaked: &'static str = Box::leak(name.to_owned().into_boxed_str());
                kept.push(leaked);
                leaked
            }
        }
    });
    CURRENT.with(|current| current.set(kept));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agents() -> Vec<Agent> {
        vec![Agent { id: "a1".into(), name: "  Kiến trúc ".into() }, Agent { id: "a2".into(), name: "PI CAD Pro".into() }]
    }

    #[test]
    fn pi_cores_name_comes_first() {
        let agents = agents();
        assert_eq!(display_name(&agents, Some("a2"), Some("a1"), Some("Cũ"), DEFAULT_NAME), "PI CAD Pro");
        assert_eq!(display_name(&agents, Some("a1"), None, None, DEFAULT_NAME), "Kiến trúc", "trimmed");
        assert_eq!(display_name(&agents, None, Some("a2"), Some("Cũ"), DEFAULT_NAME), "PI CAD Pro", "the default id while none is selected");
    }

    #[test]
    fn the_saved_name_while_pi_core_names_none() {
        let agents = agents();
        assert_eq!(display_name(&[], None, None, Some("Kiến trúc"), DEFAULT_NAME), "Kiến trúc", "no answer yet");
        assert_eq!(display_name(&agents, Some("gone"), Some("a1"), Some("Cũ"), DEFAULT_NAME), "Cũ", "the selected agent is not listed");
        assert_eq!(display_name(&agents, None, None, Some(" Cũ "), DEFAULT_NAME), "Cũ");
    }

    #[test]
    fn the_default_name_last() {
        assert_eq!(display_name(&[], None, None, None, DEFAULT_NAME), "PI CAD");
        assert_eq!(display_name(&agents(), Some("x"), None, None, DEFAULT_NAME), "PI CAD");
    }

    #[test]
    fn blank_names_are_skipped() {
        let blank = vec![Agent { id: "a1".into(), name: "   ".into() }, Agent { id: "a2".into(), name: String::new() }];
        assert_eq!(display_name(&blank, Some("a1"), None, Some("Kiến trúc"), DEFAULT_NAME), "Kiến trúc");
        assert_eq!(display_name(&blank, Some("a2"), None, Some(" \t "), DEFAULT_NAME), "PI CAD");
        assert_eq!(display_name(&blank, Some("a2"), None, Some(""), DEFAULT_NAME), "PI CAD");
        assert_eq!(agent_name(&blank, Some("a1"), None), None);
    }

    #[test]
    fn current_keeps_one_copy_per_name() {
        set_current("Kiến trúc");
        let first = current();
        set_current(DEFAULT_NAME);
        assert_eq!(current(), DEFAULT_NAME);
        set_current("Kiến trúc");
        assert!(std::ptr::eq(first, current()), "a name shown again is not kept twice");
        set_current(DEFAULT_NAME);
    }
}
