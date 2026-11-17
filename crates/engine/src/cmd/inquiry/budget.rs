//! The byte budget of the agent-facing read commands.

use serde::Serialize;

/// Largest compact JSON a read command returns; longer lists are shortened and say so.
pub(crate) const READ_LIMIT: usize = 20_000;

pub(crate) struct Budget {
    limit: usize,
}

impl Budget {
    pub(crate) fn new(limit: usize) -> Self {
        Self { limit }
    }

    /// Compact JSON size of a list: brackets, items and commas.
    pub(crate) fn size_of<T: Serialize>(items: &[T]) -> usize {
        let body: usize = items.iter().map(item_len).fold(0, usize::saturating_add);
        body.saturating_add(items.len().saturating_sub(1)).saturating_add(2)
    }

    /// Drops items from the end until the list plus `fixed` bytes fits; returns how many went.
    pub(crate) fn fit<T: Serialize>(&self, items: &mut Vec<T>, fixed: usize) -> usize {
        let sizes: Vec<usize> = items.iter().map(item_len).collect();
        let mut total = sizes.iter().fold(2usize, |a, n| a.saturating_add(*n)).saturating_add(sizes.len().saturating_sub(1));
        let mut keep = sizes.len();
        while keep > 0 && total.saturating_add(fixed) > self.limit {
            keep -= 1;
            total = total.saturating_sub(sizes.get(keep).copied().unwrap_or(0));
            if keep > 0 {
                total = total.saturating_sub(1);
            }
        }
        let dropped = items.len() - keep;
        items.truncate(keep);
        dropped
    }
}

fn item_len<T: Serialize>(item: &T) -> usize {
    serde_json::to_string(item).map_or(0, |s| s.len())
}
