//! `drawing.goto`: show the user what another program speaks of — objects by handle, a layer,
//! a layout or a window — in the space that holds them: switch to it, select everything named
//! (no cap) and zoom to it. A cost estimate locating a quantity line's objects is its first user.

use cadcraft_doc::{Drawing, Handle, Space};
use cadcraft_geom::{Bounds2, Vec2};
use serde_json::{Value, json};

use crate::cmd::{bad, find_command, point_value};
use crate::{Result, Session};

const CMD: &str = "drawing.goto";
pub(super) const PARAMS: &str = "{handles: [hex]} | {layer, window?: [[x,y],[x,y]] (only what crosses it), space?: current (default; when the layer \
                                 has nothing there, the first space that has) | model | <layout>} | {layout: name} | {window: [[x,y],[x,y]], space?} \
                                 (exactly one, a layer with its window), select?: bool (default true) \
                                 → {space: \"Model\" | layout, selected, missing: [hex] (handles in no space), elsewhere: [hex] (handles in \
                                 another space than the one shown)}: switches to the space holding the objects, selects all of them and zooms \
                                 to them";

/// The space's name as `layout.set` takes it.
fn space_name(sp: &Space) -> String {
    match sp {
        Space::Model => "Model".into(),
        Space::Paper(n) => n.clone(),
    }
}

/// `name` as a space of `d`: `model`, `current` (→ `None`) or a layout, any case.
fn named_space(d: &Drawing, name: &str) -> Result<Option<Space>> {
    if name.eq_ignore_ascii_case("current") {
        return Ok(None);
    }
    if name.eq_ignore_ascii_case("model") {
        return Ok(Some(Space::Model));
    }
    d.layout(name).map(|l| Some(Space::Paper(l.name.clone()))).ok_or_else(|| bad(CMD, format!("no layout `{name}`")))
}

/// Every space of `d`, model first, then the layouts in their order.
fn spaces(d: &Drawing) -> Vec<Space> {
    std::iter::once(Space::Model).chain(d.layouts.iter().map(|l| Space::Paper(l.name.clone()))).collect()
}

/// The objects of `space` on `layer` (any case), only those crossing `window` when one is given.
fn on_layer(d: &Drawing, space: &Space, layer: &str, window: Option<Bounds2>) -> Vec<Handle> {
    match window {
        Some(bx) => crate::select::select_window(d, space, bx, true)
            .into_iter()
            .filter(|h| d.entity(*h).is_some_and(|e| e.common.layer.eq_ignore_ascii_case(layer)))
            .collect(),
        None => d
            .space(space)
            .map(|st| st.iter().filter(|e| e.common.layer.eq_ignore_ascii_case(layer)).map(|e| e.handle).collect())
            .unwrap_or_default(),
    }
}

/// `window` as a box: two corner points.
fn window_of(v: &Value) -> Result<Bounds2> {
    let corners: Option<Vec<Vec2>> = v.as_array().filter(|a| a.len() == 2).and_then(|a| a.iter().map(point_value).collect());
    let Some([a, b]) = corners.as_deref() else { return Err(bad(CMD, "`window` must be two corner points [[x0, y0], [x1, y1]]")) };
    Ok(Bounds2::new(*a, *b))
}

/// Switch to `space` (as `layout.set`, which also clears the selection) unless it is current.
fn show(s: &mut Session, space: &Space) -> Result<()> {
    if s.space() == *space {
        return Ok(());
    }
    let set = find_command("layout.set").ok_or_else(|| bad(CMD, "layout.set is missing"))?;
    (set.run)(s, &json!({ "name": space_name(space) })).map(|_| ())
}

fn zoom_to(s: &mut Session, handles: &[Handle]) -> Result<()> {
    if handles.is_empty() {
        return Ok(());
    }
    let z = find_command("zoom.object").ok_or_else(|| bad(CMD, "zoom.object is missing"))?;
    let hex: Vec<String> = handles.iter().map(|h| h.hex()).collect();
    (z.run)(s, &json!({ "handles": hex })).map(|_| ())
}

fn zoom_mode(s: &mut Session, mode: Value) -> Result<()> {
    let z = find_command("zoom").ok_or_else(|| bad(CMD, "zoom is missing"))?;
    (z.run)(s, &mode).map(|_| ())
}

pub(super) fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let given = |k: &str| p.get(k).filter(|v| !v.is_null());
    let select = given("select").map_or(Ok(true), |v| v.as_bool().ok_or_else(|| bad(CMD, "`select` must be true or false")))?;
    // A layer's window narrows the layer; it is not a second thing asked for.
    let asked = ["handles", "layer", "layout", "window"].iter().filter(|k| given(k).is_some()).count()
        - usize::from(given("layer").is_some() && given("window").is_some());
    if asked != 1 {
        return Err(bad(CMD, "give exactly one of `handles`, `layer`, `layout` or `window`"));
    }
    let text = |k: &str| -> Result<Option<String>> {
        given(k).map(|v| v.as_str().map(str::to_owned).ok_or_else(|| bad(CMD, format!("`{k}` must be a string")))).transpose()
    };
    let space_param = text("space")?;
    let mut missing: Vec<String> = Vec::new();
    let mut elsewhere: Vec<String> = Vec::new();
    let (space, picked): (Space, Vec<Handle>) = if given("handles").is_some() {
        let hs = crate::cmd::targets(s, p)?;
        let d = s.doc()?;
        // The space holding most of them is shown (the current one on a tie); the rest are said.
        let mut by_space: Vec<(Space, Vec<Handle>)> = Vec::new();
        for h in hs {
            match d.space_of(h) {
                None => missing.push(h.hex()),
                Some(sp) => match by_space.iter_mut().find(|(x, _)| *x == sp) {
                    Some((_, v)) => v.push(h),
                    None => by_space.push((sp, vec![h])),
                },
            }
        }
        let current = s.space();
        let best = by_space.iter().enumerate().max_by_key(|(i, (sp, v))| (v.len(), *sp == current, std::cmp::Reverse(*i))).map(|(i, _)| i);
        let Some(best) = best else {
            return Ok(json!({ "space": space_name(&current), "selected": 0, "missing": missing, "elsewhere": elsewhere }));
        };
        let (space, picked) = by_space.swap_remove(best);
        elsewhere = by_space.into_iter().flat_map(|(_, v)| v).map(|h| h.hex()).collect();
        (space, picked)
    } else if let Some(layer) = text("layer")? {
        let window = given("window").map(window_of).transpose()?;
        let on_layer = |d: &Drawing, sp: &Space, layer: &str| on_layer(d, sp, layer, window);
        let d = s.doc()?;
        let wanted = space_param.as_deref().map(|n| named_space(d, n)).transpose()?.flatten();
        match wanted {
            Some(sp) => {
                let hs = on_layer(d, &sp, &layer);
                (sp, hs)
            }
            None => {
                let current = s.space();
                let here = on_layer(d, &current, &layer);
                if !here.is_empty() || space_param.is_some() {
                    (current, here)
                } else {
                    spaces(d)
                        .into_iter()
                        .map(|sp| {
                            let hs = on_layer(d, &sp, &layer);
                            (sp, hs)
                        })
                        .find(|(_, hs)| !hs.is_empty())
                        .unwrap_or((current, Vec::new()))
                }
            }
        }
    } else if let Some(layout) = text("layout")? {
        let sp = named_space(s.doc()?, &layout)?.unwrap_or_else(|| s.space());
        show(s, &sp)?;
        zoom_mode(s, json!({ "mode": "extents" }))?;
        return Ok(json!({ "space": space_name(&sp), "selected": 0, "missing": missing, "elsewhere": elsewhere }));
    } else {
        let bx = window_of(given("window").unwrap_or(&Value::Null))?;
        let (a, b) = (bx.min, bx.max);
        let sp = match space_param.as_deref() {
            Some(n) => named_space(s.doc()?, n)?.unwrap_or_else(|| s.space()),
            None => s.space(),
        };
        show(s, &sp)?;
        zoom_mode(s, json!({ "mode": "window", "p1": [a.x, a.y], "p2": [b.x, b.y] }))?;
        let hs = if select { crate::select::select_window(s.doc()?, &sp, bx, true) } else { Vec::new() };
        let n = hs.len();
        if select {
            s.set_selection(hs);
        }
        return Ok(json!({ "space": space_name(&sp), "selected": n, "missing": missing, "elsewhere": elsewhere }));
    };
    show(s, &space)?;
    zoom_to(s, &picked)?;
    let n = picked.len();
    if select {
        s.set_selection(picked);
    }
    Ok(json!({ "space": space_name(&space), "selected": if select { n } else { 0 }, "found": n, "missing": missing, "elsewhere": elsewhere }))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::Session;

    fn line(s: &mut Session, layer: &str, x: f64) -> String {
        if s.execute("layer.current", &json!({ "name": layer })).is_err() {
            s.execute("layer.new", &json!({ "name": layer, "current": true })).unwrap();
        }
        let r = s.execute("line", &json!({ "points": [[x, 0.0], [x + 10.0, 0.0]] })).unwrap();
        r["handles"][0].as_str().unwrap().to_owned()
    }

    #[test]
    fn goes_to_handles_in_a_layout_and_selects_them_all() {
        let mut s = Session::new();
        let model = line(&mut s, "0", 0.0);
        s.execute("layout.set", &json!({ "name": "Layout1" })).unwrap();
        let paper = line(&mut s, "0", 5.0);
        s.execute("layout.set", &json!({ "name": "Model" })).unwrap();
        let r = s.execute("drawing.goto", &json!({ "handles": [paper, "FFFFF"] })).unwrap();
        assert_eq!(r["space"], "Layout1");
        assert_eq!(r["selected"], 1);
        assert_eq!(r["missing"], json!(["FFFFF"]));
        assert_eq!(s.space(), cadcraft_doc::Space::Paper("Layout1".into()));
        assert_eq!(s.selection().len(), 1);
        let r = s.execute("drawing.goto", &json!({ "handles": [model] })).unwrap();
        assert_eq!(r["space"], "Model");
    }

    #[test]
    fn a_layer_selects_past_any_page_limit() {
        let mut s = Session::new();
        for i in 0..5100 {
            line(&mut s, "HACH", f64::from(i) * 20.0);
        }
        let r = s.execute("drawing.goto", &json!({ "layer": "hach" })).unwrap();
        assert_eq!(r["selected"], 5100);
        assert_eq!(s.selection().len(), 5100);
        assert!(s.execute("drawing.goto", &json!({ "layer": "A", "layout": "B" })).is_err());
    }

    #[test]
    fn a_layer_in_a_window_selects_only_what_crosses_it() {
        let mut s = Session::new();
        for i in 0..10 {
            line(&mut s, "TUONG", f64::from(i) * 100.0);
        }
        line(&mut s, "COT", 0.0);
        // Lines start at 0, 100, … 900, each 10 long: the window [-5, 205] crosses the first three.
        let r = s.execute("drawing.goto", &json!({ "layer": "tuong", "window": [[-5, -5], [205, 5]], "space": "model" })).unwrap();
        assert_eq!(r["found"], 3, "{r}");
        assert_eq!(s.selection().len(), 3);
        assert!(s.execute("drawing.goto", &json!({ "layer": "tuong", "window": [[0, 0]] })).is_err());
    }
}
