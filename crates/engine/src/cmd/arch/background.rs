//! A discipline plan's background (design §5.2): the architecture of its `base` plan copied in
//! grey, shifted by the two plans' origins, for the structure or MEP drawing to sit on. Copies
//! lose their xdata, so they never join, cut or count in checks as walls or openings.

use cadcraft_doc::{Drawing, EntityKind, Handle, entity_bounds};
use cadcraft_geom::{Mat3, Vec2};
use serde_json::{Value, json};

use super::plan::PlanRec;
use super::tag::read_tag;
use super::{Ctx, Role};
use crate::Result;
use crate::cmd::modify::transform_kind;

pub(crate) const KIND: &str = "background";

/// The background layer's transparency, in percent, when a plan creates it.
const TRANSPARENCY: u8 = 30;

/// The roles whose layers the background copies.
const COPIED: [Role; 10] =
    [Role::Grid, Role::Wall, Role::Door, Role::Window, Role::Column, Role::Stair, Role::Lift, Role::Ramp, Role::Fixture, Role::Furniture];

/// Copy what lies wholly inside `base`'s extent on the copied roles' layers, dimensions aside, into
/// plan `id`, whose origin is `origin`.
pub(super) fn draw(cx: &mut Ctx, id: &str, origin: Vec2, base: &PlanRec) -> Result<Vec<Handle>> {
    let layers: Vec<&str> = COPIED.iter().map(|r| cx.layers.name(*r)).collect();
    let shift = Mat3::translate(origin - base.origin);
    let doc: &Drawing = cx.doc;
    let copies: Vec<_> = doc
        .model
        .iter()
        .filter(|e| layers.iter().any(|l| l.eq_ignore_ascii_case(&e.common.layer)))
        // A copied dimension keeps the original's block, so it would show the original's place.
        .filter(|e| !matches!(e.kind, EntityKind::Dimension(_)))
        .filter(|e| read_tag(&e.common).is_none_or(|(kind, _)| kind != KIND))
        .filter(|e| {
            let b = entity_bounds(doc, e, 0);
            !b.is_empty() && base.extent.contains(b.min) && base.extent.contains(b.max)
        })
        .map(|e| {
            let mut kind = e.kind.clone();
            transform_kind(&mut kind, &shift);
            kind
        })
        .collect();
    let name = cx.layers.name(Role::Background).to_string();
    let created = cx.doc.layer(&name).is_none();
    let data = json!({"plan": id});
    let mut made = Vec::with_capacity(copies.len());
    for kind in copies {
        made.push(cx.add_tagged(Role::Background, kind, KIND, &data)?);
    }
    if created
        && !made.is_empty()
        && let Some(l) = cx.doc.layer_mut(&name)
    {
        l.transparency = TRANSPARENCY;
    }
    Ok(made)
}

/// Remove plan `id`'s background.
pub(super) fn erase(doc: &mut Drawing, id: &str) {
    let old: Vec<Handle> = doc
        .model
        .iter()
        .filter(|e| read_tag(&e.common).is_some_and(|(kind, data)| kind == KIND && data.get("plan").and_then(Value::as_str) == Some(id)))
        .map(|e| e.handle)
        .collect();
    for h in old {
        doc.remove_entity(h);
    }
}
