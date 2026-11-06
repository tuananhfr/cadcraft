//! Input bursts and camera settling. No document data lives here.

use cadcraft_engine::{View, navigation::Target};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Gesture {
    Wheel,
    Pan,
}

#[derive(Default)]
pub(super) struct Navigation {
    target: Option<Target>,
    gesture: Option<(Gesture, f64)>,
    view: Option<View>,
    moved_at: Option<f64>,
}

impl Navigation {
    /// Changing document/layout/tile/viewport must also release a captured pan.
    pub fn follow(&mut self, target: Target, view: View) -> bool {
        if self.target.as_ref() == Some(&target) && self.view == Some(view) {
            return false;
        }
        self.target = Some(target);
        self.gesture = None;
        self.view = Some(view);
        self.moved_at = None;
        true
    }

    /// True exactly once per drag or wheel burst: the caller records its starting view.
    pub fn step(&mut self, kind: Gesture, now: f64) -> bool {
        let start = self.gesture.is_none_or(|(old, last)| old != kind || (kind == Gesture::Wheel && now - last > 0.25));
        self.gesture = Some((kind, now));
        start
    }

    pub fn release_pan(&mut self) {
        if self.gesture.is_some_and(|(kind, _)| kind == Gesture::Pan) {
            self.gesture = None;
        }
    }

    pub fn cancel(&mut self) {
        self.gesture = None;
    }

    pub fn observe(&mut self, view: View, now: f64) {
        if self.view != Some(view) {
            self.view = Some(view);
            self.moved_at = Some(now);
        }
    }

    /// Show the previous display list while moving, then restore full tessellation once
    /// the camera settles. This bounds synchronous WASM rebuilds to the final camera.
    pub fn settle_remaining(&self, now: f64) -> Option<f64> {
        let remaining = 0.15 - (now - self.moved_at?);
        (remaining > 0.0 && remaining.is_finite()).then_some(remaining)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_history_is_one_entry_per_burst_and_pan_per_drag() {
        let mut n = Navigation::default();
        assert!(n.step(Gesture::Wheel, 0.0));
        for i in 1..=200 {
            assert!(!n.step(Gesture::Wheel, f64::from(i) * 0.01));
        }
        assert!(n.step(Gesture::Wheel, 2.5));
        assert!(n.step(Gesture::Pan, 2.6));
        assert!(!n.step(Gesture::Pan, 3.6));
        n.release_pan();
        assert!(n.step(Gesture::Pan, 3.7));
        n.cancel();
        assert!(n.step(Gesture::Pan, 3.8));
    }

    #[test]
    fn deferred_rebuild_serves_latest_camera_and_eventually_settles() {
        let mut n = Navigation::default();
        let mut view = View::default();
        n.observe(view, 0.0);
        assert!(n.settle_remaining(0.1).is_some());
        for i in 1..=200 {
            view.height *= 0.99;
            n.observe(view, f64::from(i) * 0.01);
            assert!(n.settle_remaining(f64::from(i) * 0.01 + 0.1).is_some());
        }
        n.observe(view, 2.1); // Idle frames do not postpone the final rebuild.
        assert!(n.settle_remaining(2.16).is_none());
    }
}
