//! SHEET.MAKE: a paper layout ready to print (contract S-C5): its page setup, the standard's title
//! block or a built-in border, and one locked viewport per view of the model at its scale. A view
//! shows its window with the grid bubbles, dimensions and plan title drawn around it, and leaves
//! the redline layers out. It runs the layout commands through the session and is one undo step;
//! on an error the drawing is as before.

mod extent;
mod redline;

use std::collections::BTreeMap;

use cadcraft_doc::{EntityKind, HAlign, Handle, Line, LwPolyline, Text, VAlign};
use cadcraft_geom::{Bounds2, PolyVertex, Vec2};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::arch::{Entry, ensure_vn, model_per_paper_mm};
use super::standard::parse_scale;
use super::{CommandSpec, bad};
use crate::{Result, Session};

const ID: &str = "sheet.make";

const PARAMS: &str = "{name: layout name, paper: \"A0\"|\"A1\"|\"A2\"|\"A3\"|\"A4\" | {width, height} (mm), landscape?: bool (default true), \
                      plot_style?: plot style table, replace?: bool (replace a layout of that name), \
                      title_block?: {block, scale: above 0, at: [x,y] paper mm, area?: [[x0,y0],[x1,y1]] paper mm (where views go), attributes?: {TAG: value}}, \
                      title_texts?: {title?, number?, scale?, designer?, date?} (written in the built-in title block when there is no title block), \
                      views: [{window: [[x0,y0],[x1,y1]] model (grown to the grid bubbles, dimensions and plan title of what is in it), scale: \"1:N\", \
                      at?: [x,y] paper mm centre}] (1 to 8; one view is centred in the drawing area beside the title box, more are packed left to right, \
                      top aligned; a view larger than the drawing area fails with SHEET_TOO_SMALL and the scale that fits; layer PICORE-REDLINE and \
                      layers named for redlines or markup are frozen in every viewport)} \
                      → {layout, title_block: handle | null, views: [{handle, scale, size_mm: [w,h], at: [x,y]}], warnings: [{code, message}]}";

const MAX_VIEWS: usize = 8;
/// Space between packed views, and between them and the drawing area's edges.
const GAP_MM: f64 = 10.0;
/// The built-in border's distance from the sheet edge: wider on the left for binding.
const BORDER_LEFT_MM: f64 = 10.0;
const BORDER_MM: f64 = 5.0;
/// The printable area's margins, so a border 5 mm in prints whole.
const MARGIN_MM: f64 = 5.0;
const TITLE_BOX_MM: [f64; 2] = [180.0, 40.0];
const TITLE_TEXT_MM: f64 = 5.0;
const TEXT_MM: f64 = 2.5;

/// The scales `SHEET_TOO_SMALL` offers, the first one large enough.
const FITTING_SCALES: [u32; 23] =
    [1, 2, 5, 10, 20, 25, 50, 75, 100, 125, 150, 200, 250, 500, 1000, 2000, 2500, 5000, 10_000, 20_000, 25_000, 50_000, 100_000];

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec::new(ID, "Make Sheet", run).params(PARAMS)]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    name: String,
    paper: Value,
    landscape: Option<bool>,
    plot_style: Option<String>,
    replace: Option<bool>,
    title_block: Option<RawTitleBlock>,
    title_texts: Option<TitleTexts>,
    views: Vec<RawView>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTitleBlock {
    block: String,
    scale: f64,
    at: [f64; 2],
    area: Option<[[f64; 2]; 2]>,
    #[serde(default)]
    attributes: BTreeMap<String, String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct TitleTexts {
    title: Option<String>,
    number: Option<String>,
    scale: Option<String>,
    designer: Option<String>,
    date: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawView {
    window: [[f64; 2]; 2],
    scale: String,
    at: Option<[f64; 2]>,
}

enum Paper {
    /// An ISO size the page setup knows by name.
    Named(&'static str),
    Custom {
        width: f64,
        height: f64,
    },
}

struct Sheet {
    name: String,
    paper: Paper,
    /// The sheet as it lies, in mm.
    size: Vec2,
    landscape: bool,
    plot_style: Option<String>,
    replace: bool,
    title_block: Option<RawTitleBlock>,
    title_texts: TitleTexts,
    views: Vec<View>,
}

struct View {
    window: Bounds2,
    k: u32,
    at: Option<Vec2>,
}

/// Where views may go on the sheet, and the part of it the title block takes.
struct Frame {
    title_block: Option<Handle>,
    area: Bounds2,
    keep_out: Option<Bounds2>,
}

/// ISO sizes in mm, landscape.
const PAPERS: [(&str, f64, f64); 5] = [("A0", 1189.0, 841.0), ("A1", 841.0, 594.0), ("A2", 594.0, 420.0), ("A3", 420.0, 297.0), ("A4", 297.0, 210.0)];

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let sheet = parse(p)?;
    let existing = s.doc()?.layout(&sheet.name).map(|l| l.name.clone());
    if existing.is_some() && !sheet.replace {
        return Err(bad(ID, format!("a layout named `{}` exists; pass replace: true to replace it", sheet.name)));
    }
    let entry = Entry::take(s)?;
    let (space, mspace) = (s.state()?.space.clone(), s.state()?.mspace);
    let made = make(s, &sheet, existing.as_deref());
    let failed = made.is_err();
    entry.restore(s, failed);
    if failed && let Ok(st) = s.state_mut() {
        st.space = space;
        st.mspace = mspace;
    }
    made
}

fn parse(p: &Value) -> Result<Sheet> {
    let raw = Raw::deserialize(p).map_err(|e| bad(ID, e.to_string()))?;
    let (paper, long, short, landscape) = paper(&raw.paper, raw.landscape)?;
    let size = if landscape { Vec2::new(long, short) } else { Vec2::new(short, long) };
    if raw.views.is_empty() || raw.views.len() > MAX_VIEWS {
        return Err(bad(ID, format!("`views` must hold 1 to {MAX_VIEWS} views")));
    }
    let views = raw.views.iter().enumerate().map(|(i, v)| view(i + 1, v)).collect::<Result<Vec<_>>>()?;
    if let Some(tb) = &raw.title_block {
        if !(tb.scale.is_finite() && tb.scale > 0.0) {
            return Err(bad(ID, "`title_block.scale` must be above 0"));
        }
        let finite = tb.at.iter().chain(tb.area.iter().flatten().flatten()).all(|v| v.is_finite());
        if !finite {
            return Err(bad(ID, "`title_block` points must be finite numbers"));
        }
    }
    Ok(Sheet {
        name: raw.name.trim().to_string(),
        paper,
        size,
        landscape,
        plot_style: raw.plot_style,
        replace: raw.replace.unwrap_or(false),
        title_block: raw.title_block,
        title_texts: raw.title_texts.unwrap_or_default(),
        views,
    })
}

/// The paper, its long and short sides in mm, and whether it lies landscape. A custom size lies
/// as its width and height say unless `landscape` is given.
fn paper(v: &Value, landscape: Option<bool>) -> Result<(Paper, f64, f64, bool)> {
    let wrong = || bad(ID, "`paper` must be A0, A1, A2, A3, A4 or {width, height} in mm");
    match v {
        Value::String(name) => {
            let wanted = name.trim();
            let (name, long, short) = PAPERS.iter().copied().find(|(n, ..)| n.eq_ignore_ascii_case(wanted)).ok_or_else(wrong)?;
            Ok((Paper::Named(name), long, short, landscape.unwrap_or(true)))
        }
        Value::Object(o) if o.len() == 2 => {
            let side = |k: &str| o.get(k).and_then(Value::as_f64).filter(|v| v.is_finite() && *v >= 1.0 && *v <= cadcraft_doc::MAX_PAPER_MM);
            let (Some(width), Some(height)) = (side("width"), side("height")) else { return Err(wrong()) };
            Ok((Paper::Custom { width, height }, width.max(height), width.min(height), landscape.unwrap_or(width >= height)))
        }
        _ => Err(wrong()),
    }
}

/// What the sheet's paper is called in a message.
fn paper_name(sheet: &Sheet) -> String {
    match sheet.paper {
        Paper::Named(name) => format!("the {name} sheet"),
        Paper::Custom { width, height } => format!("the {width:.0} x {height:.0} mm sheet"),
    }
}

fn view(i: usize, v: &RawView) -> Result<View> {
    let k = parse_scale(&v.scale).ok_or_else(|| bad(ID, format!("view {i}: `scale` must be \"1:N\" with N from 1 to 100000")))?;
    let [a, b] = v.window.map(|[x, y]| Vec2::new(x, y));
    let window = Bounds2::new(a, b);
    if !(a.is_finite() && b.is_finite()) || window.width() <= 1e-9 || window.height() <= 1e-9 {
        return Err(bad(ID, format!("view {i}: `window` is empty")));
    }
    let at = v.at.map(|[x, y]| Vec2::new(x, y));
    if at.is_some_and(|p| !p.is_finite()) {
        return Err(bad(ID, format!("view {i}: `at` must be finite numbers")));
    }
    Ok(View { window, k, at })
}

/// A layout name no layout has, to build the replacement in before the old one goes.
fn spare_name(s: &Session, name: &str) -> Result<String> {
    let d = s.doc()?;
    (1..=10_000).map(|i| format!("{name} ({i})")).find(|n| d.layout(n).is_none()).ok_or_else(|| bad(ID, "no free layout name"))
}

fn make(s: &mut Session, sheet: &Sheet, replaced: Option<&str>) -> Result<Value> {
    let building = match replaced {
        Some(_) => spare_name(s, &sheet.name)?,
        None => sheet.name.clone(),
    };
    s.execute("layout.new", &json!({"name": building, "viewport": false}))?;
    let building = s.doc()?.layout(&building).map(|l| l.name.clone()).ok_or_else(|| bad(ID, "the new layout is missing"))?;
    page_setup(s, sheet, &building)?;
    let mut warnings = Vec::new();
    let frame = in_paper(s, &building, |s| frame(s, sheet, &mut warnings))?;
    let views = place_views(s, sheet, &building, &frame, &mut warnings)?;
    let name = match replaced {
        Some(old) => {
            let order = s.doc()?.layout(old).map(|l| l.tab_order);
            s.execute("layout.delete", &json!({"name": old}))?;
            s.execute("layout.rename", &json!({"from": building, "to": sheet.name}))?;
            let d = s.doc_mut()?;
            // The replacement takes the old sheet's place among the tabs.
            if let (Some(order), Some(l)) = (order, d.layouts.iter_mut().find(|l| l.name.eq_ignore_ascii_case(&sheet.name))) {
                l.tab_order = order;
            }
            sheet.name.clone()
        }
        None => building,
    };
    let warnings: Vec<Value> = warnings.into_iter().map(|(code, message)| json!({"code": code, "message": message})).collect();
    Ok(json!({
        "layout": name,
        "title_block": frame.title_block.map(|h| h.hex()),
        "views": views,
        "warnings": warnings,
    }))
}

fn page_setup(s: &mut Session, sheet: &Sheet, layout: &str) -> Result<()> {
    let mut setup = Map::new();
    setup.insert("layout".into(), json!(layout));
    match sheet.paper {
        Paper::Named(name) => setup.insert("paper".into(), json!(name)),
        Paper::Custom { width, height } => {
            setup.insert("width".into(), json!(width));
            setup.insert("height".into(), json!(height))
        }
    };
    setup.insert("landscape".into(), json!(sheet.landscape));
    setup.insert("margins".into(), json!([MARGIN_MM, MARGIN_MM, MARGIN_MM, MARGIN_MM]));
    setup.insert("lineweights".into(), json!(true));
    if let Some(table) = &sheet.plot_style {
        setup.insert("plotStyleTable".into(), json!(table));
    }
    s.execute("pagesetup", &Value::Object(setup))?;
    // Every size in the contract is paper mm, whatever the drawing's MEASUREMENT says.
    if let Some(l) = s.doc_mut()?.layouts.iter_mut().find(|l| l.name == layout) {
        l.page.paper_mm = true;
    }
    Ok(())
}

/// Run `f` with the layout as the current space, so the commands it runs draw on the sheet.
fn in_paper<T>(s: &mut Session, layout: &str, f: impl FnOnce(&mut Session) -> Result<T>) -> Result<T> {
    let st = s.state_mut()?;
    let (space, mspace) = (std::mem::replace(&mut st.space, cadcraft_doc::Space::Paper(layout.to_string())), st.mspace.take());
    let out = f(s);
    if let Ok(st) = s.state_mut() {
        st.space = space;
        st.mspace = mspace;
    }
    out
}

/// The title block, or the built-in border when there is none or its block is missing.
fn frame(s: &mut Session, sheet: &Sheet, warnings: &mut Vec<(&'static str, String)>) -> Result<Frame> {
    let printable = Bounds2::new(Vec2::new(MARGIN_MM, MARGIN_MM), sheet.size - Vec2::new(MARGIN_MM, MARGIN_MM));
    if let Some(tb) = &sheet.title_block {
        let found = s.doc()?.block(tb.block.trim()).map(|b| b.name.clone());
        match found {
            Some(block) => {
                let attribs: Map<String, Value> = tb.attributes.iter().map(|(t, v)| (t.clone(), json!(v))).collect();
                let out = s.execute("insert", &json!({"name": block, "at": tb.at, "scale": tb.scale, "attribs": attribs}))?;
                let unknown: Vec<String> =
                    out["unknownTags"].as_array().into_iter().flatten().filter_map(Value::as_str).map(|t| format!("`{t}`")).collect();
                if !unknown.is_empty() {
                    let (noun, what) = if unknown.len() == 1 { ("attribute", "its value was") } else { ("attributes", "their values were") };
                    warnings.push(("UNKNOWN_ATTRIBUTE", format!("block `{}` has no {noun} {}; {what} not set", block, unknown.join(", "))));
                }
                let handle = out["handle"].as_str().and_then(Handle::parse_hex);
                if let Some(h) = handle {
                    clear_unset_attributes(s, h, &tb.attributes)?;
                }
                let area = tb.area.map(|[a, b]| Bounds2::new(Vec2::new(a[0], a[1]), Vec2::new(b[0], b[1]))).unwrap_or(printable);
                return Ok(Frame { title_block: handle, area, keep_out: None });
            }
            None => warnings.push((
                "SYMBOL_BUILTIN",
                format!("title block `{}` is not in the drawing; a built-in border and title box were drawn", tb.block.trim()),
            )),
        }
    }
    built_in(s, sheet)
}

/// Empty every attribute of title block `h` that `given` has no value for (tags in any case):
/// a standard's title block keeps a past project's client, names and placeholders as defaults.
/// Constant attributes stay.
fn clear_unset_attributes(s: &mut Session, h: Handle, given: &BTreeMap<String, String>) -> Result<()> {
    s.doc_mut()?.modify_entity(h, |e| {
        if let EntityKind::Insert(ins) = &mut e.kind {
            for a in ins.attribs.iter_mut().filter(|a| !a.constant && !given.keys().any(|k| k.eq_ignore_ascii_case(&a.tag))) {
                a.text.value.clear();
            }
        }
    })?;
    Ok(())
}

/// A border 10 mm in on the left and 5 mm on the other sides, and a 180 x 40 mm title box in its
/// bottom-right corner holding the title texts.
fn built_in(s: &mut Session, sheet: &Sheet) -> Result<Frame> {
    let border = Bounds2::new(Vec2::new(BORDER_LEFT_MM, BORDER_MM), sheet.size - Vec2::new(BORDER_MM, BORDER_MM));
    rectangle(s, border)?;
    let [w, h] = TITLE_BOX_MM;
    let corner = Vec2::new(border.max.x - w, border.min.y);
    let title_box = Bounds2::new(corner, corner + Vec2::new(w, h));
    rectangle(s, title_box)?;
    let middle = corner.y + h / 2.0;
    s.add_entity(line(Vec2::new(corner.x, middle), Vec2::new(title_box.max.x, middle)))?;
    let cell = w / 4.0;
    for i in 1..4 {
        let x = corner.x + cell * f64::from(i);
        s.add_entity(line(Vec2::new(x, corner.y), Vec2::new(x, middle)))?;
    }
    let t = &sheet.title_texts;
    let mut texts = vec![(t.title.as_deref(), Vec2::new(corner.x + 3.0, corner.y + h * 0.75), TITLE_TEXT_MM)];
    for (i, value) in [&t.number, &t.scale, &t.designer, &t.date].into_iter().enumerate() {
        texts.push((value.as_deref(), Vec2::new(corner.x + cell * i as f64 + 3.0, corner.y + h / 4.0), TEXT_MM));
    }
    let texts: Vec<_> = texts.into_iter().filter_map(|(v, at, height)| Some((v.map(str::trim).filter(|v| !v.is_empty())?, at, height))).collect();
    if !texts.is_empty() {
        let style = ensure_vn(s.doc_mut()?);
        for (value, at, height) in texts {
            s.add_entity(EntityKind::Text(Text {
                insert: at.to3(0.0),
                align_pt: Some(at.to3(0.0)),
                height,
                value: value.to_string(),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: style.clone(),
                halign: HAlign::Left,
                valign: VAlign::Middle,
            }))?;
        }
    }
    Ok(Frame { title_block: None, area: border, keep_out: Some(title_box) })
}

fn rectangle(s: &mut Session, r: Bounds2) -> Result<Handle> {
    let corners = [r.min, Vec2::new(r.max.x, r.min.y), r.max, Vec2::new(r.min.x, r.max.y)];
    s.add_entity(EntityKind::LwPolyline(LwPolyline {
        vertices: corners.into_iter().map(PolyVertex::new).collect(),
        closed: true,
        const_width: 0.0,
        elevation: 0.0,
        plinegen: false,
    }))
}

fn line(a: Vec2, b: Vec2) -> EntityKind {
    EntityKind::Line(Line { a: a.to3(0.0), b: b.to3(0.0) })
}

/// The parts of the drawing area a view may be centred in, each `GAP_MM` inside: the whole area,
/// or with a title box in it, the bands beside and above it.
fn free_areas(frame: &Frame) -> Vec<Bounds2> {
    let area = frame.area;
    let bands = match frame.keep_out {
        None => vec![area],
        Some(k) => vec![
            Bounds2::new(area.min, Vec2::new(k.min.x, area.max.y)),
            Bounds2::new(Vec2::new(k.max.x, area.min.y), area.max),
            Bounds2::new(Vec2::new(area.min.x, k.max.y), area.max),
            Bounds2::new(area.min, Vec2::new(area.max.x, k.min.y)),
        ],
    };
    bands.into_iter().map(|b| b.expand(-GAP_MM)).filter(|b| b.width() > 0.0 && b.height() > 0.0).collect()
}

/// The centre of the largest free area `size` fits in.
fn centred(frame: &Frame, size: Vec2) -> Option<Vec2> {
    free_areas(frame)
        .into_iter()
        .filter(|b| b.width() + 1e-6 >= size.x && b.height() + 1e-6 >= size.y)
        .max_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
        .map(|b| b.center())
}

/// A view larger than every free area: refused with the first of [`FITTING_SCALES`] it would fit
/// one at.
fn too_small(sheet: &Sheet, frame: &Frame, i: usize, v: &View, size: Vec2) -> Result<()> {
    let need = free_areas(frame).iter().map(|b| (size.x / b.width()).max(size.y / b.height())).fold(f64::INFINITY, f64::min);
    if need <= 1.0 + 1e-9 {
        return Ok(());
    }
    let wanted = f64::from(v.k) * need;
    let fits = FITTING_SCALES.iter().find(|n| f64::from(**n) + 1e-9 >= wanted);
    let hint = match fits {
        Some(n) => format!("1:{n} fits, or use a larger paper"),
        None => "no scale up to 1:100000 fits; use a larger paper".to_string(),
    };
    Err(bad(
        ID,
        format!(
            "SHEET_TOO_SMALL: view {i} ({:.0} x {:.0} mm at 1:{}) does not fit {}'s drawing area; {hint}",
            size.x,
            size.y,
            v.k,
            paper_name(sheet)
        ),
    ))
}

/// One locked viewport per view, showing its window grown to the annotation around it: at its
/// `at`; else a single view centred in the drawing area beside the title box, and several packed
/// in rows from the drawing area's top left, a new row when the next view would pass the right
/// edge.
fn place_views(s: &mut Session, sheet: &Sheet, layout: &str, frame: &Frame, warnings: &mut Vec<(&'static str, String)>) -> Result<Vec<Value>> {
    let area = frame.area;
    let (left, mut cursor, mut row) = (area.min.x + GAP_MM, Vec2::new(area.min.x + GAP_MM, area.max.y - GAP_MM), 0.0_f64);
    let frozen = redline::frozen(s.doc()?);
    let mut out = Vec::new();
    for (i, v) in sheet.views.iter().enumerate() {
        let per_mm = model_per_paper_mm(s.doc()?, f64::from(v.k));
        let window = extent::annotated(s.doc()?, v.window);
        let size = Vec2::new(window.width() / per_mm, window.height() / per_mm);
        too_small(sheet, frame, i + 1, v, size)?;
        let at = match (v.at, sheet.views.len()) {
            (Some(at), _) => at,
            (None, 1) => centred(frame, size).unwrap_or_else(|| area.center()),
            (None, _) => {
                if cursor.x > left && cursor.x + size.x > area.max.x - GAP_MM {
                    cursor = Vec2::new(left, cursor.y - row - GAP_MM);
                    row = 0.0;
                }
                let at = Vec2::new(cursor.x + size.x / 2.0, cursor.y - size.y / 2.0);
                cursor.x += size.x + GAP_MM;
                row = row.max(size.y);
                at
            }
        };
        let rect = Bounds2::new(at - size / 2.0, at + size / 2.0);
        let clashes = frame.keep_out.is_some_and(|k| k.expand(-1e-6).intersects(&rect));
        if !area.expand(1e-6).contains_box(&rect) || clashes {
            warnings.push((
                "VIEW_OVERFLOW",
                format!("view {} ({:.0} x {:.0} mm at 1:{}) does not fit the sheet's drawing area", i + 1, size.x, size.y, v.k),
            ));
        }
        let made = s.execute("mview", &json!({"layout": layout, "p1": [rect.min.x, rect.min.y], "p2": [rect.max.x, rect.max.y]}))?;
        let handle = made["viewports"][0].as_str().ok_or_else(|| bad(ID, "the viewport was not made"))?.to_string();
        let center = window.center();
        s.execute(
            "viewport.set",
            &json!({"handle": handle, "scale": 1.0 / per_mm, "center": [center.x, center.y], "locked": true, "freeze": frozen}),
        )?;
        out.push(json!({"handle": handle, "scale": format!("1:{}", v.k), "size_mm": [size.x, size.y], "at": [at.x, at.y]}));
    }
    Ok(out)
}
