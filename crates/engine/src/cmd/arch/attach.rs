//! Where the open ends of walls meet other walls, so that after a wall moves or changes, the walls
//! that ended on it, and its own ends, are brought back onto the walls they met.

use cadcraft_geom::Vec2;

use super::joins::{bands, inside};
use super::wall::{Shape, meet};

/// Geometric tolerance, as a part of the thinner wall's thickness, as the joins have it.
const TOL: f64 = 1e-4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum End {
    Start,
    End,
}

/// An open end of `wall` lying in segment `segment` of `host`, or on the host's own end (an L).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Attachment {
    pub wall: String,
    pub end: End,
    pub host: String,
    pub segment: usize,
}

/// The path point at `end` of an open wall, the direction from it into the wall along its end
/// segment, and the other point of that segment.
pub(crate) fn end_of(wall: &Shape, end: End) -> Option<(Vec2, Vec2, Vec2)> {
    let n = wall.path.len();
    let (at, from) = match end {
        End::Start => (*wall.path.first()?, *wall.path.get(1)?),
        End::End => (*wall.path.last()?, *wall.path.get(n.checked_sub(2)?)?),
    };
    Some((at, (from - at).normalized(), from))
}

/// Every open end among `walls` that meets another of them: one attachment per end, to the host
/// whose end it shares, else to the segment whose band holds it with the centre line nearest.
pub(crate) fn attachments(walls: &[Shape]) -> Vec<Attachment> {
    let mut out = Vec::new();
    for wall in walls.iter().filter(|w| !w.closed) {
        for end in [End::Start, End::End] {
            let Some((at, _, _)) = end_of(wall, end) else { continue };
            let mut best: Option<(f64, &Shape, usize)> = None;
            for host in walls.iter().filter(|h| h.id != wall.id) {
                let eps = wall.thickness.min(host.thickness) * TOL;
                let last = host.segments().len().saturating_sub(1);
                let corner = if host.closed {
                    None
                } else if host.path.first().is_some_and(|p| p.near(at, eps)) {
                    Some(0)
                } else if host.path.last().is_some_and(|p| p.near(at, eps)) {
                    Some(last)
                } else {
                    None
                };
                let held = corner.map(|k| (-1.0, k)).or_else(|| {
                    bands(host, &[None, None])
                        .iter()
                        .zip(host.segments())
                        .enumerate()
                        .filter(|(_, (band, _))| inside(at, &band.corners, -eps))
                        .map(|(k, (_, (p, q)))| {
                            let v = (q - p).normalized();
                            (v.cross(at - (p + v.perp() * host.centre())).abs(), k)
                        })
                        .min_by(|a, b| a.0.total_cmp(&b.0))
                });
                if let Some((d, k)) = held
                    && best.as_ref().is_none_or(|b| d < b.0)
                {
                    best = Some((d, host, k));
                }
            }
            if let Some((_, host, segment)) = best {
                out.push(Attachment { wall: wall.id.clone(), end, host: host.id.clone(), segment });
            }
        }
    }
    out
}

/// Where the end `a` of `wall` goes to meet `host` as they are now: along the wall's end segment
/// to the centre line of the host's segment, or to its path at an L corner. `None` when that
/// leaves the end segment no longer than the wall is thick, or falls off the host's segment
/// grown by the wall's thickness.
pub(crate) fn reattach(a: &Attachment, wall: &Shape, host: &Shape) -> Option<Vec2> {
    let (at, inward, from) = end_of(wall, a.end)?;
    let segments = host.segments();
    let (p, q) = *segments.get(a.segment)?;
    let (v, len, reach) = ((q - p).normalized(), p.dist(q), wall.thickness);
    let on = |off: f64| meet(at, inward, p + v.perp() * off, v);
    let along = |x: Vec2| (x - p).dot(v);
    // Two ends mitred into an L meet on the paths, which are the centre lines only for centred walls.
    let first = a.segment == 0;
    let last = a.segment + 1 == segments.len();
    let corner = on(0.0).filter(|x| !host.closed && ((first && along(*x).abs() <= reach) || (last && (along(*x) - len).abs() <= reach)));
    let to = corner.or_else(|| on(host.centre()))?;
    let keeps = (from - to).dot(inward) > wall.thickness;
    (keeps && (-reach..=len + reach).contains(&along(to))).then_some(to)
}

/// Whether the end `end` of `wall` still lies in `host` or on its end.
pub(crate) fn meets(wall: &Shape, end: End, host: &Shape) -> bool {
    let Some((at, _, _)) = end_of(wall, end) else { return false };
    let eps = wall.thickness.min(host.thickness) * TOL;
    let on_end = !host.closed && [host.path.first(), host.path.last()].into_iter().flatten().any(|p| p.near(at, eps));
    on_end || bands(host, &[None, None]).iter().any(|b| inside(at, &b.corners, -eps))
}

#[cfg(test)]
mod tests {
    use super::super::ops::Justify;
    use super::*;

    fn wall(id: &str, path: &[[f64; 2]], thickness: f64) -> Shape {
        let path = path.iter().map(|p| Vec2::new(p[0], p[1])).collect();
        Shape { id: id.into(), path, thickness, justify: Justify::Center, closed: false, seq: 0, plan: None, base: 0.0, height: None }
    }

    #[test]
    fn a_tee_and_an_l_are_found() {
        let w1 = wall("w1", &[[0.0, 0.0], [6000.0, 0.0]], 200.0);
        let w2 = wall("w2", &[[3000.0, 0.0], [3000.0, 4000.0]], 100.0);
        let w3 = wall("w3", &[[6000.0, 0.0], [6000.0, 3000.0]], 200.0);
        let found = attachments(&[w1, w2, w3]);
        let att = |wall: &str, end, host: &str| Attachment { wall: wall.into(), end, host: host.into(), segment: 0 };
        assert_eq!(found, vec![att("w1", End::End, "w3"), att("w2", End::Start, "w1"), att("w3", End::Start, "w1")]);
    }

    #[test]
    fn an_end_follows_its_host_and_lets_go_when_it_falls_off() {
        let w2 = wall("w2", &[[3000.0, 0.0], [3000.0, 4000.0]], 100.0);
        let a = Attachment { wall: "w2".into(), end: End::Start, host: "w1".into(), segment: 0 };
        let down = wall("w1", &[[0.0, -500.0], [6000.0, -500.0]], 200.0);
        assert_eq!(reattach(&a, &w2, &down), Some(Vec2::new(3000.0, -500.0)));
        let away = wall("w1", &[[10000.0, 0.0], [16000.0, 0.0]], 200.0);
        assert_eq!(reattach(&a, &w2, &away), None);
        let past = wall("w1", &[[0.0, 3950.0], [6000.0, 3950.0]], 200.0);
        assert_eq!(reattach(&a, &w2, &past), None, "the end segment would be 50 long");
    }
}
