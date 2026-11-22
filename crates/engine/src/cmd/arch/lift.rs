//! The `lift` op: a lift shaft as a plan shows it: the shaft outline crossed by its diagonals, a
//! heavy line across the door and `THANG MÁY` in the middle. The shaft walls are ordinary walls.

use cadcraft_doc::{EntityKind, HAlign, Handle, Lineweight, LwPolyline, VAlign};
use cadcraft_geom::{PolyVertex, Vec2};
use serde_json::json;

use super::joins::line;
use super::ops::{DoorSide, Lift};
use super::tag;
use super::text::label;
use super::{Build, Ctx, LIMIT, Role, invalid, plan, positive, units};
use crate::Result;

pub(crate) const KIND: &str = "lift";

const DOOR_MM: f64 = 800.0;
const TEXT_MM: f64 = 250.0;
/// The door line stands out from the shaft's thin lines.
const DOOR_WEIGHT: Lineweight = Lineweight::Mm100(50);

impl Build for Lift {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let at = self.at.point("at")?;
        let (w, d) = (positive("size", self.size[0])?, positive("size", self.size[1])?);
        let angle = self.angle.unwrap_or(0.0);
        if !(angle.is_finite() && angle.abs() <= LIMIT) {
            return Err(invalid("`angle` must be a number of degrees"));
        }
        let door = match self.door_width {
            Some(v) => positive("door_width", v)?,
            None => units::mm(cx.doc, DOOR_MM),
        };
        let side_len = if matches!(self.door_side, DoorSide::Bottom | DoorSide::Top) { w } else { d };
        if door > side_len {
            return Err(invalid("`door_width` must be at most the side the door is on"));
        }
        let on = plan::plan_for(cx.doc, self.plan.as_deref(), at)?;
        let id = tag::new_id(self.id.as_deref(), "tm", &tag::ids(cx.doc, KIND), KIND)?;
        let data = json!({
            "id": id,
            "plan": on.map(|p| p.id),
            "at": [at.x, at.y],
            "size": [w, d],
            "angle": angle,
            "door_side": side_name(self.door_side),
            "door_width": door,
        });
        let (sin, cos) = angle.to_radians().sin_cos();
        let p = |x: f64, y: f64| at + Vec2::new(x * cos - y * sin, x * sin + y * cos);
        let ring = [p(0.0, 0.0), p(w, 0.0), p(w, d), p(0.0, d)];
        let outline = EntityKind::LwPolyline(LwPolyline {
            vertices: ring.iter().copied().map(PolyVertex::new).collect(),
            closed: true,
            const_width: 0.0,
            elevation: 0.0,
            plinegen: false,
        });
        let mut made = vec![cx.add_tagged(Role::Lift, outline, KIND, &data)?];
        made.push(cx.add_tagged(Role::Lift, line(ring[0], ring[2]), KIND, &data)?);
        made.push(cx.add_tagged(Role::Lift, line(ring[1], ring[3]), KIND, &data)?);
        let (a, b) = match self.door_side {
            DoorSide::Bottom => (p((w - door) / 2.0, 0.0), p((w + door) / 2.0, 0.0)),
            DoorSide::Top => (p((w - door) / 2.0, d), p((w + door) / 2.0, d)),
            DoorSide::Left => (p(0.0, (d - door) / 2.0), p(0.0, (d + door) / 2.0)),
            DoorSide::Right => (p(w, (d - door) / 2.0), p(w, (d + door) / 2.0)),
        };
        let h = cx.add_tagged(Role::Lift, line(a, b), KIND, &data)?;
        cx.doc.modify_entity(h, |e| e.common.lineweight = DOOR_WEIGHT)?;
        made.push(h);
        let mut text = label(cx, p(w / 2.0, d / 2.0), "THANG MÁY", units::mm(cx.doc, TEXT_MM), HAlign::Center, VAlign::Middle);
        text.rotation = angle.to_radians();
        made.push(cx.add_tagged(Role::Lift, EntityKind::Text(text), KIND, &data)?);
        cx.id = Some(id);
        Ok(made)
    }
}

fn side_name(side: DoorSide) -> &'static str {
    match side {
        DoorSide::Bottom => "bottom",
        DoorSide::Top => "top",
        DoorSide::Left => "left",
        DoorSide::Right => "right",
    }
}
