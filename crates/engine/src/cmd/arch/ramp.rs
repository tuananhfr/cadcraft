//! The `ramp` op: a ramp's outline along its centre line, an arrow up the middle and its slope
//! written as Vietnamese plans write it, `i = 8,3%`.

use std::f64::consts::{FRAC_PI_2, PI};

use cadcraft_doc::{EntityKind, HAlign, Handle, LwPolyline, VAlign};
use cadcraft_geom::PolyVertex;
use serde_json::json;

use super::joins::line;
use super::ops::Ramp;
use super::tag;
use super::text::label;
use super::{Build, Ctx, Role, invalid, plan, positive, units};
use crate::Result;

pub(crate) const KIND: &str = "ramp";

const TEXT_MM: f64 = 250.0;

impl Build for Ramp {
    fn build(&self, cx: &mut Ctx) -> Result<Vec<Handle>> {
        let (a, b) = match self.path.as_slice() {
            [a, b] => (a.point("path")?, b.point("path")?),
            _ => return Err(invalid("`path` needs two different points")),
        };
        if a.dist(b) <= 0.0 {
            return Err(invalid("`path` needs two different points"));
        }
        let width = positive("width", self.width)?;
        let rise = positive("rise", self.rise)?;
        let on = plan::plan_for(cx.doc, self.plan.as_deref(), a)?;
        let id = tag::new_id(self.id.as_deref(), "dc", &tag::ids(cx.doc, KIND), KIND)?;
        let data = json!({
            "id": id,
            "plan": on.map(|p| p.id),
            "path": [[a.x, a.y], [b.x, b.y]],
            "width": width,
            "rise": rise,
        });
        let length = a.dist(b);
        let u = (b - a) * (1.0 / length);
        let n = u.perp() * (width / 2.0);
        let outline = EntityKind::LwPolyline(LwPolyline {
            vertices: [a - n, b - n, b + n, a + n].into_iter().map(PolyVertex::new).collect(),
            closed: true,
            const_width: 0.0,
            elevation: 0.0,
            plinegen: false,
        });
        let mut made = vec![cx.add_tagged(Role::Ramp, outline, KIND, &data)?];
        let (tail, tip) = (a + (b - a) * 0.2, a + (b - a) * 0.8);
        made.push(cx.add_tagged(Role::Ramp, line(tail, tip), KIND, &data)?);
        // The head grows with the ramp's width, so it reads on a wide ramp as on a narrow one.
        let back = u * -(width / 4.0);
        for turn in [30f64, -30.0] {
            made.push(cx.add_tagged(Role::Ramp, line(tip, tip + back.rotate(turn.to_radians())), KIND, &data)?);
        }
        let slope = format!("i = {:.1}%", rise / length * 100.0).replace('.', ",");
        let at = a + (b - a) * 0.5 + u.perp() * (width / 4.0);
        let mut text = label(cx, at, &slope, units::mm(cx.doc, TEXT_MM), HAlign::Center, VAlign::Middle);
        text.rotation = readable(u.y.atan2(u.x));
        made.push(cx.add_tagged(Role::Ramp, EntityKind::Text(text), KIND, &data)?);
        cx.id = Some(id);
        Ok(made)
    }
}

/// `angle` (radians) turned into (−90°, 90°], so the text never reads upside down.
pub(crate) fn readable(angle: f64) -> f64 {
    let mut a = angle;
    while a > FRAC_PI_2 + 1e-12 {
        a -= PI;
    }
    while a <= -FRAC_PI_2 + 1e-12 {
        a += PI;
    }
    a
}
