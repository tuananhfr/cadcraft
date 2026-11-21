//! The axes `adopt` takes: the user's labelled upright and level axis lines, tagged in place as
//! the axes of one new grid, as the `grid` op tags its own.

use std::collections::HashSet;

use cadcraft_doc::{Drawing, EntityKind, Handle};
use cadcraft_geom::Bounds2;
use serde_json::{Value, json};

use super::super::Ctx;
use super::super::detect::{self, Axis};
use super::super::grid::GRID_KIND;
use super::super::names::{self, Axis as Dir};
use super::super::tag::{self, ADOPTED, read_tag};
use super::{Candidate, IN_BLOCK, Spot, hexes};
use crate::Result;

const OBLIQUE: &str = "an oblique axis";
const UNLABELLED: &str = "an axis with no label";

/// The user's axes, and the grid axes edited by hand: those a grid can name, and the others with
/// the reason they are left as drawn.
pub(super) fn candidates(d: &Drawing) -> Vec<Candidate> {
    detect::axes(d, None)
        .into_iter()
        .filter(|a| a.id.is_none() && (a.nested || users(d, a.handle)))
        .map(|a| {
            let why = if a.nested {
                IN_BLOCK
            } else if a.label.is_none() {
                UNLABELLED
            } else if names::placed(&a).is_none() {
                OBLIQUE
            } else {
                return Candidate::Axis(a);
            };
            Candidate::Skip { handles: vec![a.handle], why, area: Bounds2::new(a.a, a.b), near: Spot::Line(a.a, a.b) }
        })
        .collect()
}

/// A line the AI did not draw, or the axis line of a grid edited by hand.
fn users(d: &Drawing, h: Handle) -> bool {
    d.model.get(h).is_some_and(|e| matches!(e.kind, EntityKind::Line(_)) && read_tag(&e.common).is_none_or(|(kind, _)| kind == GRID_KIND))
}

/// Tag `axes` as the axes of one new grid, the first of each label and direction; a later one is
/// skipped. Returns the adopted and skipped items and the lines tagged.
pub(super) fn adopt(cx: &mut Ctx, mut axes: Vec<Axis>) -> Result<(Vec<Value>, Vec<Value>, Vec<Handle>)> {
    let (mut adopted, mut skipped, mut made) = (Vec::new(), Vec::new(), Vec::new());
    if axes.is_empty() {
        return Ok((adopted, skipped, made));
    }
    axes.sort_by(|p, q| p.layer.cmp(&q.layer).then(super::by_place(p.a, q.a)).then(super::by_place(p.b, q.b)));
    let grid = tag::new_id(None, "g", &tag::ids(cx.doc, GRID_KIND), GRID_KIND)?;
    let mut seen = HashSet::new();
    for a in &axes {
        let Some(placed) = names::placed(a) else { continue };
        if cx.doc.entity(a.handle).is_none() {
            continue;
        }
        if !seen.insert((placed.label.clone(), placed.axis)) {
            skipped.push(json!({"handles": hexes(&[a.handle]), "why": format!("a second axis labelled {}", placed.label)}));
            continue;
        }
        let dir = match placed.axis {
            Dir::X => "x",
            Dir::Y => "y",
        };
        let data = json!({"id": grid, "axis": placed.label, "dir": dir, "at": placed.at, ADOPTED: true});
        cx.doc.modify_entity(a.handle, |e| tag::tag(&mut e.common, GRID_KIND, &data))?;
        adopted.push(json!({"kind": "axis", "id": format!("{grid}:{}", placed.label), "from": hexes(&[a.handle])}));
        made.push(a.handle);
    }
    Ok((adopted, skipped, made))
}
