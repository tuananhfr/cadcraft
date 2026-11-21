//! Runs and landings of a stair, ported from UbotBIM's crates/core/src/stairs.rs (MIT OR Apache-2.0).

use cadcraft_geom::{Vec2, shoelace};

/// A run: from the middle of its foot, `start`, along unit `u`, `length` long, from height `z.0`
/// up to `z.1`. A stair's has `risers` risers, its first at its start and its last at its end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Run {
    pub start: Vec2,
    pub u: Vec2,
    pub length: f64,
    #[allow(dead_code, reason = "stairs in sections read the heights")]
    pub z: (f64, f64),
    pub risers: u32,
}

impl Run {
    pub(crate) fn end(&self) -> Vec2 {
        self.start + self.u * self.length
    }

    /// Its outline, `width` wide, counter-clockwise.
    pub(crate) fn ring(&self, width: f64) -> Vec<Vec2> {
        let n = self.u.perp() * (width / 2.0);
        vec![self.start - n, self.end() - n, self.end() + n, self.start + n]
    }
}

/// A landing: its outline, counter-clockwise, and its height.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pad {
    pub ring: Vec<Vec2>,
    #[allow(dead_code, reason = "stairs in sections read the heights")]
    pub z: f64,
}

/// A stair's runs and landings, how wide they are, and its walk line: up the middle of each run,
/// from its foot to its top, and across each landing, with the height of each point.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Layout {
    pub runs: Vec<Run>,
    pub pads: Vec<Pad>,
    pub walk: Vec<(Vec2, f64)>,
    pub width: f64,
}

/// The unit vector `angle` degrees counter-clockwise from +x, exact along the axes so a stair
/// drawn square to them stays on whole coordinates.
fn heading(angle: f64) -> Vec2 {
    let quarter = angle / 90.0;
    if quarter == quarter.round() {
        return match quarter.rem_euclid(4.0) as u8 {
            0 => Vec2::new(1.0, 0.0),
            1 => Vec2::new(0.0, 1.0),
            2 => Vec2::new(-1.0, 0.0),
            _ => Vec2::new(0.0, -1.0),
        };
    }
    Vec2::from_angle(angle.to_radians())
}

/// Runs of `(length, heights, risers)` from `start` toward `angle` degrees, `width` wide, and a
/// landing after each but the last, as deep as they're wide, the next run going on as `turns` say:
/// straight on (0), left or right (90, -90), or back beside it, to its left or right (180, -180).
pub(crate) fn chain(start: Vec2, angle: f64, width: f64, runs: Vec<(f64, (f64, f64), u32)>, turns: &[f64]) -> Layout {
    let (mut at, mut u) = (start, heading(angle));
    let mut out = Layout { runs: Vec::new(), pads: Vec::new(), walk: Vec::new(), width };
    for (i, (length, z, risers)) in runs.into_iter().enumerate() {
        let run = Run { start: at, u, length, z, risers };
        out.walk.extend([(run.start, z.0), (run.end(), z.1)]);
        out.runs.push(run);
        let Some(&turn) = turns.get(i) else { break };
        let (e, n, w) = (run.end(), u.perp(), width);
        // Across the landing from the run's right edge to its left, and how far it reaches past the
        // run: to the next run's far edge, beside it when it turns back.
        let side = n * if turn > 0.0 { 1.0 } else { -1.0 };
        let (ring, via, next, dir) = if turn == 0.0 {
            (vec![e - n * (w / 2.0), e - n * (w / 2.0) + u * w, e + n * (w / 2.0) + u * w, e + n * (w / 2.0)], vec![], e + u * w, u)
        } else if turn.abs() == 90.0 {
            let ring = vec![e - n * (w / 2.0), e - n * (w / 2.0) + u * w, e + n * (w / 2.0) + u * w, e + n * (w / 2.0)];
            (ring, vec![e + u * (w / 2.0)], e + u * (w / 2.0) + side * (w / 2.0), side)
        } else {
            let ring = vec![e - side * (w / 2.0), e - side * (w / 2.0) + u * w, e + side * (1.5 * w) + u * w, e + side * (1.5 * w)];
            (ring, vec![e + u * (w / 2.0), e + u * (w / 2.0) + side * w], e + side * w, u * -1.0)
        };
        out.pads.push(Pad { ring: ccw(ring), z: z.1 });
        out.walk.extend(via.into_iter().map(|p| (p, z.1)));
        (at, u) = (next, dir);
    }
    out
}

fn ccw(ring: Vec<Vec2>) -> Vec<Vec2> {
    if shoelace(&ring) < 0.0 { ring.into_iter().rev().collect() } else { ring }
}

#[cfg(test)]
mod tests {
    use cadcraft_geom::Bounds2;

    use super::*;

    fn two_runs(turn: f64) -> Layout {
        chain(Vec2::ZERO, 0.0, 1000.0, vec![(2340.0, (0.0, 1800.0), 10), (2340.0, (1800.0, 3600.0), 10)], &[turn])
    }

    #[test]
    fn a_half_landing_turns_back() {
        let l = two_runs(180.0);
        assert_eq!(l.runs[1].start, Vec2::new(2340.0, 1000.0));
        assert_eq!(l.runs[1].u, Vec2::new(-1.0, 0.0));
        let bb = Bounds2::from_points(l.pads[0].ring.iter().copied());
        assert_eq!((bb.min, bb.max), (Vec2::new(2340.0, -500.0), Vec2::new(3340.0, 1500.0)));
    }

    #[test]
    fn a_quarter_landing_turns_left() {
        assert_eq!(two_runs(90.0).runs[1].u, Vec2::new(0.0, 1.0));
    }
}
