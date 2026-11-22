//! Members by mark (design §5.2): a column, beam or footing drawn with `mark` takes its sizes from
//! the member schedule's row of that key, which only pi-core's `cad_schedule` draws, so sizes on a
//! structure plan are UbotBuild's and never typed.

use cadcraft_doc::Drawing;

use super::calc_schedule::{self, RowRec};
use super::ops::ScheduleKind;
use super::schedule::natural;
use super::{invalid, units};
use crate::Result;

/// What a structure plan refuses in place of a mark.
pub(crate) const TYPED_SIZE: &str = "sizes on a structure plan come from the member schedule; draw it with cad_schedule (source basis when UbotBuild has no member calculation) and give `mark`";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Member {
    Column,
    Beam,
    Footing,
}

impl Member {
    fn name(self) -> &'static str {
        match self {
            Member::Column => "column",
            Member::Beam => "beam",
            Member::Footing => "footing",
        }
    }
}

/// A member's sizes in drawing units: a column's `[b, h]` or `[d]`, a beam's `[b, h]`, a footing's
/// `[B, L, H]`.
pub(crate) struct Size(pub Vec<f64>);

/// The sizes of row `mark` of the member schedule, which must be a `want`.
pub(crate) fn member_size(doc: &Drawing, mark: &str, want: Member) -> Result<Size> {
    let rows = calc_schedule::rows(doc, ScheduleKind::Members);
    if rows.is_empty() {
        return Err(invalid("the drawing has no member schedule; draw it with cad_schedule first"));
    }
    let Some(row) = rows.get(mark) else {
        let mut marks: Vec<&str> = rows.keys().map(String::as_str).collect();
        marks.sort_by(|a, b| natural(a, b));
        return Err(invalid(format!("mark `{mark}` is not in the member schedule; the marks there are {}", marks.join(", "))));
    };
    let member = row.cells.get("member").and_then(|v| v.as_str()).unwrap_or_default();
    if member != want.name() {
        return Err(invalid(format!("mark `{mark}` is a {member}, not a {}", want.name())));
    }
    let cells: &[&str] = match want {
        Member::Column if row.cells.get("d").is_some_and(|v| !v.is_null()) => &["d"],
        Member::Column | Member::Beam => &["b", "h"],
        Member::Footing => &["B", "L", "H"],
    };
    let sizes = cells.iter().map(|cell| length(doc, mark, row, cell)).collect::<Result<Vec<_>>>()?;
    Ok(Size(sizes))
}

/// A length cell of `row` in drawing units; the schedule checked it, but its tag can be edited since.
fn length(doc: &Drawing, mark: &str, row: &RowRec, cell: &str) -> Result<f64> {
    let mm = row
        .cells
        .get(cell)
        .and_then(calc_schedule::length_of)
        .ok_or_else(|| invalid(format!("row `{mark}` of the member schedule has no length `{cell}`; redraw the schedule with cad_schedule")))?;
    Ok(units::mm(doc, mm))
}

/// Who gives a member's size: `mark` or the typed size, never both; a structure plan takes only a mark.
pub(crate) fn one_source(typed: bool, mark: Option<&str>, structure: bool, typed_name: &str) -> Result<()> {
    match (typed, mark) {
        (true, Some(_)) => Err(invalid(format!("give `{typed_name}` or `mark`, not both"))),
        (_, None) if structure => Err(invalid(TYPED_SIZE)),
        _ => Ok(()),
    }
}
