//! The session's event log: what happened to drawings that a program driving UbotCAD (over the
//! control port) wants to hear of without watching the screen — so far each save, with the file
//! it went to. Read with `session.events {after}`; the oldest are dropped past [`KEEP`].

use std::collections::VecDeque;

use serde::Serialize;

/// Events kept; a reader polling every few seconds never falls this far behind.
pub const KEEP: usize = 256;

#[derive(Clone, Debug, Serialize)]
pub struct Event {
    /// 1, 2, 3… in the order they happened, never reused in a session.
    pub seq: u64,
    /// `saved`.
    pub kind: &'static str,
    /// The file written.
    pub path: String,
    /// The file the drawing came from before (read from or last saved to; none for a new drawing).
    pub from: Option<String>,
    /// The command that wrote it (`save`, `saveas`…).
    pub command: String,
    /// Milliseconds since 1970 by the host's clock (0 when it gave none).
    pub at: u64,
}

#[derive(Default)]
pub struct Log {
    last: u64,
    events: VecDeque<Event>,
}

impl Log {
    pub fn push(&mut self, kind: &'static str, path: &str, from: Option<&str>, command: &str) {
        self.last += 1;
        if self.events.len() >= KEEP {
            self.events.pop_front();
        }
        self.events.push_back(Event {
            seq: self.last,
            kind,
            path: path.to_owned(),
            from: from.map(str::to_owned),
            command: command.to_owned(),
            at: crate::cmd::ubplot::now_ms(),
        });
    }
    /// The events after `after` (all with 0), oldest first.
    pub fn since(&self, after: u64) -> impl Iterator<Item = &Event> {
        self.events.iter().filter(move |e| e.seq > after)
    }
    /// The last event's number (0 before any).
    pub fn last(&self) -> u64 {
        self.last
    }
}
