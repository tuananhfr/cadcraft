//! What became of recent requests, by id, so pi-core can ask after a `timeout` or a dropped connection whether a write
//! was applied (HT-§03.7) instead of retrying blind. Lives with the window, not the connection: an outcome answered on
//! the next connection is the one that matters. Not saved to disk: after a restart every id is `unknown`.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// At least this many ids are kept…
const KEEP_COUNT: usize = 256;
/// …and every id younger than this, whichever is more.
const KEEP_FOR: Duration = Duration::from_secs(30 * 60);
/// A ceiling, so a flood inside `KEEP_FOR` cannot grow the ledger without bound.
const KEEP_MAX: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Received: waiting for the egui thread or running on it.
    Running,
    /// Ran to its end; `edited` as its `res` said, when the protocol says it.
    Applied { edited: Option<bool> },
    /// Never ran, or ran and changed nothing because it failed.
    Refused,
    /// Not in the ledger (never received, or forgotten), or ran into an error that may have left changes.
    Unknown,
}

impl Outcome {
    pub fn tag(self) -> &'static str {
        match self {
            Outcome::Running => "running",
            Outcome::Applied { .. } => "applied",
            Outcome::Refused => "refused",
            Outcome::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Default)]
pub struct Ledger(Mutex<VecDeque<(String, Instant, Outcome)>>);

impl Ledger {
    fn entries(&self) -> std::sync::MutexGuard<'_, VecDeque<(String, Instant, Outcome)>> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The request reached the app; an id already known keeps its outcome.
    pub fn received(&self, id: &str, now: Instant) {
        let mut entries = self.entries();
        if !entries.iter().any(|(kept, ..)| kept == id) {
            entries.push_back((id.to_owned(), now, Outcome::Running));
            prune(&mut entries, now);
        }
    }

    /// Sets the outcome of `id`, adding it when the request never passed `received`.
    pub fn settle(&self, id: &str, outcome: Outcome, now: Instant) {
        let mut entries = self.entries();
        match entries.iter_mut().find(|(kept, ..)| kept == id) {
            Some(entry) => entry.2 = outcome,
            None => {
                entries.push_back((id.to_owned(), now, outcome));
                prune(&mut entries, now);
            }
        }
    }

    pub fn outcome(&self, id: &str) -> Outcome {
        self.entries().iter().find(|(kept, ..)| kept == id).map_or(Outcome::Unknown, |(.., outcome)| *outcome)
    }

    /// True when `id` was received before, so running it again could apply it twice.
    pub fn knows(&self, id: &str) -> bool {
        self.entries().iter().any(|(kept, ..)| kept == id)
    }
}

fn prune(entries: &mut VecDeque<(String, Instant, Outcome)>, now: Instant) {
    while entries.len() > KEEP_MAX
        || (entries.len() > KEEP_COUNT && entries.front().is_some_and(|(_, at, _)| now.saturating_duration_since(*at) > KEEP_FOR))
    {
        entries.pop_front();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_outcome_follows_the_request() {
        let ledger = Ledger::default();
        let now = Instant::now();
        assert_eq!(ledger.outcome("a"), Outcome::Unknown);
        assert!(!ledger.knows("a"));
        ledger.received("a", now);
        assert_eq!(ledger.outcome("a"), Outcome::Running);
        ledger.settle("a", Outcome::Applied { edited: Some(true) }, now);
        // A second delivery of the same id does not reset what is known.
        ledger.received("a", now);
        assert_eq!(ledger.outcome("a"), Outcome::Applied { edited: Some(true) });
        ledger.settle("b", Outcome::Refused, now);
        assert_eq!(ledger.outcome("b").tag(), "refused");
        assert!(ledger.knows("b"));
    }

    #[test]
    fn keeps_256_ids_or_30_minutes_whichever_is_more() {
        let ledger = Ledger::default();
        let start = Instant::now();
        for n in 0..300 {
            ledger.received(&format!("r{n}"), start);
        }
        // All young: none is dropped below the ceiling.
        assert_eq!(ledger.outcome("r0"), Outcome::Running);
        let later = start + KEEP_FOR + Duration::from_secs(1);
        ledger.received("late", later);
        assert_eq!(ledger.outcome("r0"), Outcome::Unknown, "old ids beyond 256 are forgotten");
        assert_eq!(ledger.outcome("r44"), Outcome::Unknown);
        assert_eq!(ledger.outcome("r45"), Outcome::Running, "the newest 256 stay, however old");
        assert_eq!(ledger.entries().len(), KEEP_COUNT);
    }

    #[test]
    fn a_flood_stops_at_the_ceiling() {
        let ledger = Ledger::default();
        let now = Instant::now();
        for n in 0..=KEEP_MAX {
            ledger.received(&format!("r{n}"), now);
        }
        assert_eq!(ledger.entries().len(), KEEP_MAX);
        assert_eq!(ledger.outcome("r0"), Outcome::Unknown);
    }
}
