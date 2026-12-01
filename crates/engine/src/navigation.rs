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

/// The extents of the main part of `space` and how many objects lie far outside it, for the view
/// a drawing opens in. ZOOM Extents keeps every object; this leaves out the few strays a long-lived
/// drawing gathers far from the rest (a block millions of units away, copies dropped near 0,0),
/// which shrink the drawing to a dot when it is fitted whole.
///
/// The main part: the boxes of the objects whose centres lie within 2–98 % of all centres on each
/// axis, grown by their own size on every side; every object centred in there counts, whole. The
/// rest is left out only when the drawing has 20 objects or more and leaving it out at least
/// halves the size fitted; otherwise the result is the whole extents with nothing left out.
pub(crate) fn main_extents(doc: &cadcraft_doc::Drawing, space: &Space) -> (cadcraft_geom::Bounds2, usize) {
    use cadcraft_geom::Bounds2;
    let mut blocks = cadcraft_doc::BlockBounds::default();
    let boxes: Vec<Bounds2> = doc
        .space(space)
        .map(|store| {
            store
                .iter()
                .filter(|e| doc.is_visible(e))
                .map(|e| cadcraft_doc::entity_bounds_cached(doc, e, 0, &mut blocks))
                .filter(|b| !b.is_empty() && b.min.is_finite() && b.max.is_finite())
                .collect()
        })
        .unwrap_or_default();
    let all = boxes.iter().fold(Bounds2::EMPTY, |a, b| a.union(b));
    let n = boxes.len();
    if n < 20 {
        return (all, 0);
    }
    let range = |f: fn(&Bounds2) -> f64| {
        let mut v: Vec<f64> = boxes.iter().map(f).collect();
        v.sort_unstable_by(f64::total_cmp);
        let last = (n - 1) as f64;
        (v[(last * 0.02).ceil() as usize], v[(last * 0.98).floor() as usize])
    };
    let (x0, x1) = range(|b| b.center().x);
    let (y0, y1) = range(|b| b.center().y);
    let core_centres = Bounds2::new(Vec2::new(x0, y0), Vec2::new(x1, y1));
    let core = boxes.iter().filter(|b| core_centres.contains(b.center())).fold(Bounds2::EMPTY, |a, b| a.union(b));
    let around = core.expand(core.width().max(core.height()));
    let (mut main, mut kept) = (Bounds2::EMPTY, 0);
    for b in boxes.iter().filter(|b| around.contains(b.center())) {
        main = main.union(b);
        kept += 1;
    }
    let size = |b: &Bounds2| b.width().max(b.height());
    if kept == n || main.is_empty() || size(&main) * 2.0 > size(&all) {
        return (all, 0);
    }
    (main, n - kept)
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
