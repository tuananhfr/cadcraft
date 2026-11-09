//! Session-only navigation history. Camera changes never enter the geometry undo stack.

use cadcraft_doc::{Handle, Space};
use cadcraft_geom::Vec2;

use crate::{DocState, View};

/// A diagnostic only: never remove an outlier from Extents or change the drawing to
/// make it fit. Absolute GIS coordinates alone are not an outlier; the extent span
/// must exceed a bounded sample's typical entity span by six orders of magnitude.
pub(crate) fn far_extents(doc: &cadcraft_doc::Drawing, space: &Space, ext: &cadcraft_geom::Bounds2) -> bool {
    let Some(store) = doc.space(space) else { return false };
    let mut spans: Vec<f64> = store
        .iter()
        .filter(|e| doc.is_visible(e))
        .take(512)
        .filter_map(|e| {
            let b = cadcraft_doc::entity_bounds(doc, e, 0);
            let span = b.width().max(b.height());
            (!b.is_empty() && span.is_finite()).then_some(span.max(1e-9))
        })
        .collect();
    if spans.len() < 2 {
        return false;
    }
    spans.sort_unstable_by(f64::total_cmp);
    let typical = spans.get(spans.len() / 2).copied().unwrap_or(1.0);
    ext.width().max(ext.height()) / typical > 1e6
}

/// The camera being navigated. A tab owns its history; layouts, model tiles and MVIEWs
/// within it must not borrow each other's previous views.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub document: u64,
    space: Space,
    viewport: Option<Handle>,
    locked: bool,
    tile: Option<(Vec2, Vec2)>,
}

/// Bounded per-camera history, most recently used camera last.
#[derive(Clone, Debug)]
pub struct History {
    entries: Vec<(Target, Vec<View>)>,
    limit: usize,
}

impl Default for History {
    fn default() -> Self {
        Self { entries: Vec::new(), limit: 50 }
    }
}

impl History {
    const CAMERAS: usize = 64;

    pub fn set_limit(&mut self, limit: usize) {
        let limit = limit.clamp(1, 100);
        if self.limit == limit {
            return;
        }
        self.limit = limit;
        for (_, views) in &mut self.entries {
            if views.len() > limit {
                drop(views.drain(..views.len() - limit));
            }
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    fn push(&mut self, target: Target, view: View) {
        let mut views = self.entries.iter().position(|(t, _)| *t == target).map(|i| self.entries.remove(i).1).unwrap_or_default();
        if views.last() != Some(&view) {
            views.push(view);
            if views.len() > self.limit {
                views.remove(0);
            }
        }
        self.entries.push((target, views));
        if self.entries.len() > Self::CAMERAS {
            self.entries.remove(0);
        }
    }

    fn pop(&mut self, target: &Target) -> Option<View> {
        self.entries.iter_mut().find(|(t, _)| t == target)?.1.pop()
    }

    fn discard(&mut self, target: &Target, view: View) {
        if let Some((_, views)) = self.entries.iter_mut().find(|(t, _)| t == target)
            && views.last() == Some(&view)
        {
            views.pop();
        }
    }
}

impl DocState {
    pub fn navigation_target(&self) -> Target {
        let vp = self.active_viewport();
        Target {
            document: self.uid,
            space: self.space.clone(),
            viewport: vp.as_ref().map(|(h, _)| *h),
            locked: vp.as_ref().is_some_and(|(_, v)| v.locked),
            tile: (self.space == Space::Model).then(|| self.tiles.rects.get(self.tiles.active).copied()).flatten(),
        }
    }

    /// Store a logical viewport view, rather than a screen view whose meaning changes if
    /// the paper sheet is later zoomed. Locked viewports navigate the sheet itself.
    pub fn navigation_view(&self) -> View {
        self.zoom_viewport().map_or_else(|| self.paper_view(), |vp| View { center: vp.view_center, height: vp.view_height })
    }

    /// Start a wheel burst, pan drag or realtime zoom with exactly one previous view.
    pub fn remember_view(&mut self) {
        self.view_history.push(self.navigation_target(), self.navigation_view());
    }

    pub(crate) fn remember_navigation_view(&mut self, view: View) {
        self.view_history.push(self.navigation_target(), view);
    }

    pub(crate) fn discard_navigation_view(&mut self, view: View) {
        self.view_history.discard(&self.navigation_target(), view);
    }

    pub(crate) fn restore_navigation_view(&mut self, view: View) {
        if let Some(vp) = self.zoom_viewport() {
            let paper = self.paper_view();
            let k = view.height / vp.height;
            self.set_view_quiet(View { center: view.center + (paper.center - vp.center.xy()) * k, height: paper.height * k });
        } else {
            self.put_paper_view(view);
        }
    }

    pub(crate) fn previous_view(&mut self) -> bool {
        let Some(view) = self.view_history.pop(&self.navigation_target()) else { return false };
        self.restore_navigation_view(view);
        true
    }
}
