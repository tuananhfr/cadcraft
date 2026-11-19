//! The user's work in progress that the engine keeps in the `Session` rather than in a tab, set
//! aside while a pi-core request runs on another tab or opens one in the background, and put back
//! before the next frame.

use cadcraft_engine::doc::Handle;
use cadcraft_engine::geom::{Bounds2, Vec2};
use cadcraft_engine::select::SelectMode;
use cadcraft_engine::snap::tracking::Tracker;
use cadcraft_engine::{PendingWindow, Running, Session, pointmod};

pub struct Parked {
    running: Option<Running>,
    suspended: Option<Running>,
    point_mods: Vec<pointmod::Frame>,
    select_mode: Option<SelectMode>,
    select_single: bool,
    pending_window: Option<PendingWindow>,
    preselect_crossings: Vec<Bounds2>,
    tracking: Tracker,
    // The request's own commands overwrite these; the user's `@dx,dy`, Enter-repeats-command and
    // DIMCONTINUE must still refer to the user's tab afterwards.
    last_point: Vec2,
    last_segment: Option<(Vec2, Vec2)>,
    last_polar: Option<(f64, f64)>,
    last_command: Option<String>,
    last_dim: Option<Handle>,
}

impl Parked {
    /// Leaves the session with no command in progress.
    pub fn take(session: &mut Session) -> Self {
        Parked {
            running: session.running.take(),
            suspended: session.suspended.take(),
            point_mods: std::mem::take(&mut session.point_mods),
            select_mode: session.select_mode.take(),
            select_single: std::mem::take(&mut session.select_single),
            pending_window: session.pending_window.take(),
            preselect_crossings: std::mem::take(&mut session.preselect_crossings),
            tracking: std::mem::take(&mut session.tracking),
            last_point: session.last_point,
            last_segment: session.last_segment,
            last_polar: session.last_polar.take(),
            last_command: session.last_command.clone(),
            last_dim: session.last_dim,
        }
    }

    /// Call only once the request's own command has ended and the user's tab is active again.
    pub fn restore(self, session: &mut Session) {
        session.running = self.running;
        session.suspended = self.suspended;
        session.point_mods = self.point_mods;
        session.select_mode = self.select_mode;
        session.select_single = self.select_single;
        session.pending_window = self.pending_window;
        session.preselect_crossings = self.preselect_crossings;
        session.tracking = self.tracking;
        session.last_point = self.last_point;
        session.last_segment = self.last_segment;
        session.last_polar = self.last_polar;
        session.last_command = self.last_command;
        session.last_dim = self.last_dim;
    }
}
