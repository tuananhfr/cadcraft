//! The `arch.apply` result within the read limit: a batch of hundreds of ops lists thousands of
//! handles. Handle lists are cut first, then the wall fills, then warnings, then whole op entries,
//! and every cut is counted under `dropped`.

use cadcraft_doc::Handle;
use cadcraft_geom::Bounds2;
use serde_json::{Value, json};

use super::{Made, Warning};
use crate::cmd::inquiry::budget::{Budget, READ_LIMIT};

/// The share of the read limit the embedded check may take; the ops and warnings get the rest.
pub(super) const CHECK_LIMIT: usize = READ_LIMIT / 2;

/// The batch's result; it also names the plot `scale` it drew at and the `standard` it drew by.
pub(super) fn result(
    made: Vec<Made>,
    bbox: Bounds2,
    warnings: &[Warning],
    fills: &[Handle],
    check: Value,
    scale: &str,
    standard: Option<&str>,
) -> Value {
    let bbox = if bbox.is_empty() { Value::Null } else { json!([[bbox.min.x, bbox.min.y], [bbox.max.x, bbox.max.y]]) };
    let mut warnings: Vec<Value> = warnings.iter().map(|w| json!({"code": w.code, "op": w.op, "message": w.message})).collect();
    let mut fills: Vec<String> = fills.iter().map(|h| h.hex()).collect();
    let lists: Vec<Vec<String>> = made.iter().map(|m| m.handles.iter().map(|h| h.hex()).collect()).collect();
    // Each entry is sized with the longest `dropped` count it could carry, so cutting its list
    // never pushes the result over the limit.
    let most = usize::MAX;
    let mut entries: Vec<Value> = made
        .into_iter()
        .map(|m| {
            let mut entry = m.result;
            entry["handles"] = json!([]);
            entry["dropped"] = json!(most);
            entry
        })
        .collect();
    let frame = json!({
        "ops": [], "bbox": bbox, "warnings": [], "fills": [], "check": check, "scale": scale, "standard": standard,
        "dropped": {"handles": most, "warnings": most, "fills": most, "ops": most},
    });
    let fixed = frame.to_string().len();
    let budget = Budget::new(READ_LIMIT);
    let dropped_ops = budget.fit(&mut entries, fixed);
    let dropped_warnings = budget.fit(&mut warnings, fixed.saturating_add(Budget::size_of(&entries)));
    let listed = fixed.saturating_add(Budget::size_of(&entries)).saturating_add(Budget::size_of(&warnings));
    let dropped_fills = budget.fit(&mut fills, listed);
    let room = READ_LIMIT.saturating_sub(listed.saturating_add(Budget::size_of(&fills)));
    for entry in &mut entries {
        if let Some(o) = entry.as_object_mut() {
            o.remove("dropped");
        }
    }
    let kept = lists.get(..entries.len()).unwrap_or_default();
    let longest = kept.iter().map(Vec::len).max().unwrap_or(0);
    // Whole lists carry no count, which frees the bytes kept for them.
    let count = r#","dropped":"#.len() + most.to_string().len();
    let whole = cost(kept, longest) <= room.saturating_add(count.saturating_mul(entries.len()));
    let shown = if whole { longest } else { per_op(kept, room) };
    let mut dropped_handles: usize = lists.iter().skip(entries.len()).map(Vec::len).sum();
    for (entry, list) in entries.iter_mut().zip(kept) {
        let n = list.len().min(shown);
        entry["handles"] = json!(list.iter().take(n).collect::<Vec<_>>());
        if n < list.len() {
            entry["dropped"] = json!(list.len() - n);
            dropped_handles += list.len() - n;
        }
    }
    let mut out = json!({"ops": entries, "bbox": bbox, "warnings": warnings, "fills": fills, "check": check, "scale": scale, "standard": standard});
    if dropped_handles > 0 || dropped_warnings > 0 || dropped_fills > 0 || dropped_ops > 0 {
        out["dropped"] = json!({"handles": dropped_handles, "warnings": dropped_warnings, "fills": dropped_fills, "ops": dropped_ops});
    }
    out
}

/// The most handles each op lists while all lists add at most `room` bytes.
fn per_op(lists: &[Vec<String>], room: usize) -> usize {
    let (mut lo, mut hi) = (0, lists.iter().map(Vec::len).max().unwrap_or(0));
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        if cost(lists, mid) <= room {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lo
}

/// The bytes the first `n` handles of each list add to its empty `[]`.
fn cost(lists: &[Vec<String>], n: usize) -> usize {
    lists
        .iter()
        .map(|list| list.iter().take(n).map(|h| h.len() + 2).sum::<usize>() + list.len().min(n).saturating_sub(1))
        .fold(0, usize::saturating_add)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lists(lens: &[usize]) -> Vec<Vec<String>> {
        lens.iter().map(|n| (0..*n).map(|i| format!("{i:X}")).collect()).collect()
    }

    #[test]
    fn the_most_handles_per_op_that_fit() {
        let l = lists(&[3, 50]);
        assert_eq!(per_op(&l, 10_000), 50);
        let n = per_op(&l, 100);
        assert!(cost(&l, n) <= 100 && cost(&l, n + 1) > 100, "{n}");
        assert_eq!(per_op(&l, 0), 0);
        assert_eq!(per_op(&[], 0), 0);
    }
}
