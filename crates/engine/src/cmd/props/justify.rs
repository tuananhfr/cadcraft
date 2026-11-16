//! Changing a TEXT's justification in Properties, as AutoCAD's Justify property (and JUSTIFYTEXT)
//! does: the text stays where it is on screen; the point it is placed by moves to the new
//! justification's place on it.

use cadcraft_doc::{Drawing, HAlign, Text, VAlign};
use cadcraft_geom::{Bounds2, Vec2, Vec3};

/// The justification names Properties shows, with their codes for [`super::super::draw::justify`].
pub const JUSTIFY_CODES: [&str; 15] = ["L", "C", "R", "A", "M", "F", "TL", "TC", "TR", "ML", "MC", "MR", "BL", "BC", "BR"];

/// The code of `t`'s justification (one of [`JUSTIFY_CODES`]).
pub fn justify_code(t: &Text) -> &'static str {
    match (t.halign, t.valign) {
        (HAlign::Aligned, _) => "A",
        (HAlign::Fit, _) => "F",
        (HAlign::Middle, _) => "M",
        (HAlign::Left, VAlign::Baseline) => "L",
        (HAlign::Center, VAlign::Baseline) => "C",
        (HAlign::Right, VAlign::Baseline) => "R",
        (HAlign::Left, VAlign::Top) => "TL",
        (HAlign::Center, VAlign::Top) => "TC",
        (HAlign::Right, VAlign::Top) => "TR",
        (HAlign::Left, VAlign::Middle) => "ML",
        (HAlign::Center, VAlign::Middle) => "MC",
        (HAlign::Right, VAlign::Middle) => "MR",
        (HAlign::Left, VAlign::Bottom) => "BL",
        (HAlign::Center, VAlign::Bottom) => "BC",
        (HAlign::Right, VAlign::Bottom) => "BR",
    }
}

/// `t` placed by point `at` with justification `j` (both points at `at`; left-baseline text has
/// no alignment point).
fn placed(t: &Text, j: (HAlign, VAlign), at: Vec2) -> Text {
    let mut n = t.clone();
    (n.halign, n.valign) = j;
    let p = Vec3::new(at.x, at.y, t.insert.z);
    n.insert = p;
    n.align_pt = if j == (HAlign::Left, VAlign::Baseline) { None } else { Some(p) };
    n
}

/// The glyph box of `t` drawn unrotated (in its own frame), and its placement point there.
fn local_box(d: &Drawing, t: &Text) -> (Bounds2, Vec2) {
    let mut flat = t.clone();
    let pivot = t.justify_point();
    // Unrotated about its placement point: the box is then in the text's own frame.
    for q in std::iter::once(&mut flat.insert).chain(flat.align_pt.as_mut()) {
        let r = q.xy().rotate_about(pivot, -t.rotation);
        q.x = r.x;
        q.y = r.y;
    }
    flat.rotation = 0.0;
    let (_, b) = cadcraft_render::place_text_entity(d, &flat, &flat.value);
    (b, pivot)
}

/// `t` with justification `j`, its glyphs where they were. Aligned and Fit text span its glyphs'
/// width along the baseline.
pub fn rejustify(d: &Drawing, t: &Text, j: (HAlign, VAlign)) -> Text {
    if (t.halign, t.valign) == j {
        return t.clone();
    }
    let (old, pivot) = local_box(d, t);
    // An empty or unmeasurable text keeps its placement point.
    if old.is_empty() || !old.min.is_finite() || !old.max.is_finite() {
        return placed(t, j, pivot);
    }
    let to_world = |local: Vec2| local.rotate_about(pivot, t.rotation);
    match j.0 {
        HAlign::Aligned | HAlign::Fit => {
            // From the left end of the baseline, as wide as the glyphs.
            let left = rejustify(d, t, (HAlign::Left, VAlign::Baseline));
            let start = left.insert.xy();
            let width = (old.max.x - old.min.x).max(t.height * 0.1);
            let end = start + Vec2::new(width, 0.0).rotate(t.rotation);
            let mut n = placed(&left, j, start);
            n.align_pt = Some(Vec3::new(end.x, end.y, t.insert.z));
            n
        }
        _ => {
            // Placed by the same point first, then moved back over the old glyphs.
            let mut flat = t.clone();
            flat.rotation = 0.0;
            let trial = placed(&flat, j, pivot);
            let (_, new) = cadcraft_render::place_text_entity(d, &trial, &trial.value);
            let shift = if new.is_empty() { Vec2::ZERO } else { old.min - new.min };
            let at = to_world(pivot + shift);
            if !at.is_finite() {
                return t.clone();
            }
            let mut n = placed(t, j, at);
            n.rotation = t.rotation;
            n
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(rotation: f64) -> Text {
        Text {
            insert: Vec3::new(10.0, 20.0, 0.0),
            align_pt: None,
            height: 2.5,
            value: "MAT BANG".into(),
            rotation,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: HAlign::Left,
            valign: VAlign::Baseline,
        }
    }

    fn world_box(d: &Drawing, t: &Text) -> Bounds2 {
        cadcraft_render::place_text_entity(d, t, &t.value).1
    }

    #[test]
    fn every_justification_keeps_the_text_in_place() {
        let d = Drawing::new_metric();
        for rot in [0.0, 0.7] {
            let t = text(rot);
            let before = world_box(&d, &t);
            for code in JUSTIFY_CODES {
                let j = crate::cmd::draw::justify(code).unwrap();
                let n = rejustify(&d, &t, j);
                assert_eq!(justify_code(&n), code);
                let after = world_box(&d, &n);
                let tol = if matches!(code, "A" | "F") { 0.3 } else { 1e-6 };
                assert!((after.min - before.min).len() < tol && (after.max - before.max).len() < tol, "{code} rot {rot}: {before:?} → {after:?}");
                // And back again.
                let back = rejustify(&d, &n, (HAlign::Left, VAlign::Baseline));
                assert!((back.insert.xy() - t.insert.xy()).len() < tol, "{code}: back at {:?}", back.insert);
            }
        }
    }
}
