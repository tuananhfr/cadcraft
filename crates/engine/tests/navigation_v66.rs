//! V6.6 E01/NAV-01..09: camera accuracy, per-viewport history and geometry isolation.

use std::sync::Arc;

use cadcraft_doc::{Drawing, Space};
use cadcraft_engine::{DocState, Session, View};
use cadcraft_geom::Vec2;
use serde_json::json;

fn session() -> Session {
    let mut s = Session::new();
    s.new_drawing(true);
    s.viewport_px = (1600.0, 900.0);
    s.execute("line", &json!({"points": [[0,0],[100,50]]})).unwrap();
    s
}

fn view(x: f64, h: f64) -> View {
    View { center: Vec2::new(x, x / 2.0), height: h }
}

fn previous(s: &mut Session) {
    s.execute("zoom.previous", &json!({})).unwrap();
}

#[test]
fn two_hundred_wheel_steps_preserve_anchor_and_geometry() {
    for origin in [0.0, 1e6, 1e12] {
        let mut s = session();
        s.state_mut().unwrap().set_view_quiet(view(origin, 100.0));
        let before = s.state().unwrap().clone();
        let start = before.view();
        let about = start.center + Vec2::new(12.0, -20.0);
        let pixel = |v: View| (about - v.center) * (900.0 / v.height);
        let anchor = pixel(start);
        s.state_mut().unwrap().remember_view();
        for i in 0..200 {
            s.zoom_about(if i % 2 == 0 { 1.15 } else { 1.0 / 1.15 }, about).unwrap();
            assert!((pixel(s.state().unwrap().view()) - anchor).len() <= 1.0, "origin {origin}, step {i}");
        }
        previous(&mut s);
        let st = s.state().unwrap();
        assert_eq!(st.view(), start);
        assert!(Arc::ptr_eq(&st.doc, &before.doc));
        assert_eq!(st.revision, before.revision);
        assert_eq!(st.selection, before.selection);
        assert_eq!(st.undo.len(), before.undo.len());
        assert_eq!(st.is_dirty(), before.is_dirty());
    }
}

#[test]
fn scale_clamps_still_preserve_the_cursor_anchor_and_bad_input_is_ignored() {
    let mut s = session();
    for (height, factor) in [(1e-8, 1e20), (1e11, 1e-20)] {
        let start = View { center: Vec2::new(10.0, 20.0), height };
        let about = start.center + Vec2::new(height * 0.2, -height * 0.3);
        s.state_mut().unwrap().set_view_quiet(start);
        s.zoom_about(factor, about).unwrap();
        let after = s.state().unwrap().view();
        let old = (about - start.center) * (900.0 / start.height);
        let new = (about - after.center) * (900.0 / after.height);
        assert!((new - old).len() <= 1.0, "{old:?} -> {new:?}");
        assert!((1e-9..=1e12).contains(&after.height));
    }
    let before = s.state().unwrap().view();
    for f in [0.0, -1.0, f64::NAN, f64::INFINITY, 1.0] {
        s.zoom_about(f, Vec2::ZERO).unwrap();
        assert_eq!(s.state().unwrap().view(), before);
    }
    s.zoom_about(2.0, Vec2::new(f64::NAN, 0.0)).unwrap();
    assert_eq!(s.state().unwrap().view(), before);
}

#[test]
fn previous_views_belong_to_each_layout_and_model_tile() {
    let mut s = session();
    s.state_mut().unwrap().set_view(view(1.0, 10.0));
    s.state_mut().unwrap().set_view(view(2.0, 20.0));
    s.execute("layout.set", &json!({"name":"Layout1"})).unwrap();
    s.state_mut().unwrap().set_view(view(100.0, 1000.0));
    s.state_mut().unwrap().set_view(view(200.0, 2000.0));
    previous(&mut s);
    assert_eq!(s.state().unwrap().view(), view(100.0, 1000.0));
    s.execute("layout.set", &json!({"name":"Model"})).unwrap();
    previous(&mut s);
    assert_eq!(s.state().unwrap().view(), view(1.0, 10.0));

    let st = s.state_mut().unwrap();
    st.tiles.rects = vec![(Vec2::ZERO, Vec2::new(0.5, 1.0)), (Vec2::new(0.5, 0.0), Vec2::new(1.0, 1.0))];
    st.tiles.active = 0;
    st.set_view_quiet(view(3.0, 30.0));
    st.set_view(view(4.0, 40.0));
    st.tiles.active = 1;
    st.set_view_quiet(view(5.0, 50.0));
    st.set_view(view(6.0, 60.0));
    previous(&mut s);
    assert_eq!(s.state().unwrap().view(), view(5.0, 50.0));
    s.state_mut().unwrap().tiles.active = 0;
    previous(&mut s);
    assert_eq!(s.state().unwrap().view(), view(3.0, 30.0));
}

#[test]
fn viewport_history_survives_paper_zoom_without_changing_another_viewport() {
    let mut s = session();
    s.execute("layout.set", &json!({"name":"Layout1"})).unwrap();
    let a = s.execute("mview", &json!({"p1":[20,20],"p2":[120,100]})).unwrap()["viewports"][0].clone();
    let b = s.execute("mview", &json!({"p1":[140,20],"p2":[240,100]})).unwrap()["viewports"][0].clone();
    s.execute("mspace", &json!({"handle":a})).unwrap();
    let first = s.state().unwrap().navigation_view();
    s.execute("zoom", &json!({"mode":"scale","factor":2})).unwrap();
    s.execute("pspace", &json!({})).unwrap();
    s.execute("zoom", &json!({"mode":"scale","factor":3})).unwrap();
    let paper = s.state().unwrap().paper_view();
    s.execute("mspace", &json!({"handle":b})).unwrap();
    s.execute("zoom", &json!({"mode":"scale","factor":4})).unwrap();
    let second = s.state().unwrap().navigation_view();
    s.execute("mspace", &json!({"handle":a})).unwrap();
    previous(&mut s);
    assert!((s.state().unwrap().navigation_view().height - first.height).abs() < 1e-8);
    assert_eq!(s.state().unwrap().paper_view(), paper);
    s.execute("mspace", &json!({"handle":b})).unwrap();
    assert_eq!(s.state().unwrap().navigation_view(), second);
}

#[test]
fn locked_viewport_and_realtime_navigation_do_not_invalidate_geometry() {
    let mut s = session();
    s.execute("layout.set", &json!({"name":"Layout1"})).unwrap();
    let h = s.execute("mview", &json!({"p1":[20,20],"p2":[120,100]})).unwrap()["viewports"][0].clone();
    s.execute("viewport.set", &json!({"handle":h,"locked":true})).unwrap();
    s.execute("mspace", &json!({"handle":h})).unwrap();
    let before = s.state().unwrap().clone();
    s.state_mut().unwrap().remember_view();
    for _ in 0..100 {
        let st = s.state_mut().unwrap();
        let v = st.view();
        st.set_view_quiet(View { center: v.center + Vec2::new(1.0, -2.0), height: v.height });
    }
    s.zoom_about(1.5, Vec2::ZERO).unwrap();
    assert_eq!(s.state().unwrap().active_viewport(), before.active_viewport());
    assert!(Arc::ptr_eq(&s.state().unwrap().doc, &before.doc));
    previous(&mut s);
    assert_eq!(s.state().unwrap().paper_view(), before.paper_view());
    s.cmdline("zoom").unwrap();
    s.cmdline("").unwrap();
    let revision = s.state().unwrap().revision;
    s.realtime_zoom(-50.0).unwrap();
    assert_eq!(s.state().unwrap().revision, revision);
    assert!(Arc::ptr_eq(&s.state().unwrap().doc, &before.doc));
}

#[test]
fn no_op_navigation_does_not_copy_an_unlocked_viewport_drawing() {
    let mut st = DocState::new(Drawing::new_imperial(), "one", None);
    st.space = Space::Model;
    let doc = st.doc.clone();
    st.set_view_quiet(st.view());
    assert!(Arc::ptr_eq(&st.doc, &doc));
}

#[test]
fn extents_warn_about_outliers_without_silently_dropping_them() {
    let mut s = session();
    s.execute("point", &json!({"at":[1e12,1e12]})).unwrap();
    let before = s.state().unwrap().doc.clone();
    s.zoom_extents().unwrap();
    assert!(s.log.iter().any(|m| m.contains("distant objects")));
    assert!(s.state().unwrap().view().height > 1e11, "warning must not silently exclude the point");
    assert!(Arc::ptr_eq(&s.state().unwrap().doc, &before));
}
