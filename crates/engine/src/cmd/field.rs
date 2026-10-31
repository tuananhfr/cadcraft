//! FIELD and UPDATEFIELD (UbotCAD V5.8.1 #30): text showing a property of an object (area,
//! length, a point, a dimension's measurement, another attribute's text) or a formula of such
//! values, on a TEXT, MTEXT or block attribute. Fields are worked out again after every command
//! that changes the drawing (see [`crate::assoc::after_command`]), as AutoCAD's fields; a text
//! edited by hand drops its field.

use std::sync::Arc;

use cadcraft_doc::{Drawing, Entity, EntityKind, Field, FieldNode, FieldProp, FieldValue, Handle, MText, NumFormat, SELF};
use cadcraft_geom::Vec3;
use serde_json::{Value, json};

use super::*;
use crate::{Accept, Input, Interactive, Prompt, Result, Session, Step};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("field", "Field", run_field)
            .menu(&["Insert", "Field..."])
            .params(
                "{object: handle, property: area|perimeter|length|position|x|y|startPoint|endPoint|radius|diameter|measurement|textString, \
                 at?: [x,y] (a new MTEXT) | text?: handle (an existing TEXT or MTEXT) | insert?: handle + tag (a block attribute; \
                 object = the same block follows its copies), height?, precision? (default LUPREC), factor? (e.g. 0.000001 for mm² to m²), \
                 prefix?, suffix?} → {handle, value}: the text shows the property and follows the object",
            )
            .interactive(|_| Ok(Box::new(FieldM::default()))),
        CommandSpec::new("updatefield", "Update Fields", run_updatefield)
            .menu(&["Tools", "Update Fields"])
            .params("{handles?} (texts or blocks; default: the selection, else every field) → {updated}"),
    ]
}

/// The value of `prop` of an object, if it has one.
pub(crate) fn prop_value(d: &Drawing, k: &EntityKind, prop: FieldProp) -> Option<FieldValue> {
    let num = |v: f64| v.is_finite().then_some(FieldValue::Number(v));
    let pt = |p: Vec3| Some(FieldValue::Point([p.x, p.y, p.z]));
    match prop {
        FieldProp::Area => num(super::inquiry::kind_area(k)?.0),
        FieldProp::Perimeter => num(super::inquiry::kind_area(k)?.1),
        FieldProp::Length => match k {
            EntityKind::Circle(_) | EntityKind::Region(_) | EntityKind::Hatch(_) => None,
            _ => num(super::curves::Chain::of(k)?.len()),
        },
        FieldProp::Position => pt(base_point(k)?),
        FieldProp::StartPoint | FieldProp::EndPoint => {
            let start = prop == FieldProp::StartPoint;
            match k {
                EntityKind::Line(l) => pt(if start { l.a } else { l.b }),
                EntityKind::Polyline3d(p) => pt(*if start { p.points.first() } else { p.points.last() }?),
                EntityKind::LwPolyline(p) => {
                    let v = if start { p.vertices.first() } else { p.vertices.last() }?;
                    pt(Vec3::new(v.p.x, v.p.y, p.elevation))
                }
                _ => {
                    let c = super::curves::Chain::of(k)?;
                    let p = if start { c.start() } else { c.end() }?;
                    pt(Vec3::new(p.x, p.y, 0.0))
                }
            }
        }
        FieldProp::Radius | FieldProp::Diameter => {
            let r = match k {
                EntityKind::Circle(c) => c.radius,
                EntityKind::Arc(a) => a.radius,
                _ => return None,
            };
            num(if prop == FieldProp::Diameter { 2.0 * r } else { r })
        }
        FieldProp::Measurement => {
            let EntityKind::Dimension(dm) = k else { return None };
            let st = d.dim_style(&dm.style).cloned().unwrap_or_default();
            num(cadcraft_render::dimension_geometry(dm, &st, 1.0).measurement)
        }
        FieldProp::TextString => match k {
            EntityKind::Text(t) => Some(FieldValue::Text(t.value.clone())),
            EntityKind::MText(m) => Some(FieldValue::Text(cadcraft_fonts::plain_mtext(&m.contents))),
            _ => None,
        },
    }
}

/// The point a position field shows: a centre, insertion point, location or first point.
fn base_point(k: &EntityKind) -> Option<Vec3> {
    Some(match k {
        EntityKind::Point(p) => p.p,
        EntityKind::Circle(c) => c.center,
        EntityKind::Arc(a) => a.center,
        EntityKind::Ellipse(e) => e.center,
        EntityKind::Text(t) => t.insert,
        EntityKind::MText(m) => m.insert,
        EntityKind::Insert(i) => i.insert,
        EntityKind::Line(l) => l.a,
        EntityKind::LwPolyline(p) => {
            let v = p.vertices.first()?;
            Vec3::new(v.p.x, v.p.y, p.elevation)
        }
        EntityKind::Polyline3d(p) => *p.points.first()?,
        _ => return None,
    })
}

/// The properties `k` has, in keyword order.
fn props_of(d: &Drawing, k: &EntityKind) -> Vec<FieldProp> {
    FieldProp::ALL.into_iter().filter(|p| prop_value(d, k, *p).is_some()).collect()
}

/// What a field is worked out in: the drawing, the object holding it ([`SELF`]) and the
/// drawing's LUPREC for formats without a precision.
struct Ctx<'a> {
    d: &'a Drawing,
    host: Option<&'a Entity>,
    luprec: u8,
}

impl Ctx<'_> {
    fn object(&self, h: Handle) -> Option<&EntityKind> {
        if h == SELF { self.host.map(|e| &e.kind) } else { self.d.entity(h).map(|e| &e.kind) }
    }
    fn value(&self, n: &FieldNode, depth: usize) -> Option<FieldValue> {
        match n {
            FieldNode::Prop { object, prop, .. } => prop_value(self.d, self.object(*object)?, *prop),
            FieldNode::Attrib { insert, tag } => {
                let EntityKind::Insert(i) = self.object(*insert)? else { return None };
                i.attribs.iter().find(|a| a.tag.eq_ignore_ascii_case(tag)).map(|a| FieldValue::Text(a.text.value.clone()))
            }
            FieldNode::Expr { expr, nodes, .. } => {
                if depth > 16 {
                    return None;
                }
                let args: Vec<Option<f64>> = nodes.iter().map(|n| self.number(n, depth + 1)).collect();
                cadcraft_doc::eval_expr(expr, &args).map(FieldValue::Number)
            }
        }
    }
    fn number(&self, n: &FieldNode, depth: usize) -> Option<f64> {
        let v = self.value(n, depth)?;
        match format_of(n) {
            Some(f) => f.as_number(&v),
            None => NumFormat::default().as_number(&v),
        }
    }
    fn text(&self, n: &FieldNode) -> String {
        match (self.value(n, 0), format_of(n)) {
            (Some(v), Some(f)) => f.show(&v, self.luprec),
            (Some(v), None) => NumFormat::default().show(&v, self.luprec),
            (None, _) => "####".into(),
        }
    }
    /// The text of `f`; values escaped for MTEXT contents when `mtext`.
    fn field(&self, f: &Field, mtext: bool) -> String {
        let texts: Vec<String> = f.nodes.iter().map(|n| self.text(n)).map(|t| if mtext { mtext_escape(&t) } else { t }).collect();
        Field::fill(&f.template, &texts)
    }
}

fn format_of(n: &FieldNode) -> Option<&NumFormat> {
    match n {
        FieldNode::Prop { format, .. } | FieldNode::Expr { format, .. } => Some(format),
        FieldNode::Attrib { .. } => None,
    }
}

fn luprec(d: &Drawing) -> u8 {
    d.header.i64("LUPREC", 4).clamp(0, i64::from(cadcraft_doc::MAX_FIELD_PRECISION)) as u8
}

/// `t` as MTEXT contents (the backslash and braces escaped).
fn mtext_escape(t: &str) -> String {
    t.replace('\\', "\\\\").replace('{', "\\{").replace('}', "\\}")
}

/// What a TEXT or MTEXT holds now.
fn text_of(k: &EntityKind) -> Option<&str> {
    match k {
        EntityKind::Text(t) => Some(&t.value),
        EntityKind::MText(m) => Some(&m.contents),
        _ => None,
    }
}

fn set_text(k: &mut EntityKind, v: &str) {
    match k {
        EntityKind::Text(t) => t.value = v.to_string(),
        EntityKind::MText(m) => m.contents = v.to_string(),
        _ => {}
    }
}

fn set_attrib_text(a: &mut cadcraft_doc::Attrib, v: &str) {
    a.text.value = v.to_string();
    if let Some(m) = &mut a.multiline {
        m.read_as = v.to_string();
        m.mtext.contents = mtext_escape(v);
    }
}

/// What to do with one field: write a new text, or drop it (its text was edited by hand).
enum Change {
    Write(String),
    Drop,
}

fn decide(current: &str, f: &Field, now: String) -> Option<Change> {
    if !f.shown.is_empty() && current != f.shown {
        return Some(Change::Drop);
    }
    // A value that can't be worked out where AutoCAD's could neither ("#####") stays as it is.
    if now.contains("####") && current.contains("####") {
        return None;
    }
    (now != current || f.shown != now).then_some(Change::Write(now))
}

/// Work out the fields of the texts and blocks `only` (all when `None`) again; the number of
/// fields changed.
pub(crate) fn refresh(doc: &mut Arc<Drawing>, only: Option<&[Handle]>) -> usize {
    // Attributes reading other attributes settle in a few passes.
    let mut total = 0;
    for _ in 0..4 {
        let n = refresh_once(doc, only);
        total += n;
        if n == 0 {
            break;
        }
    }
    total
}

fn refresh_once(doc: &mut Arc<Drawing>, only: Option<&[Handle]>) -> usize {
    let wanted = |h: &Handle| only.is_none_or(|o| o.contains(h));
    let d: &Drawing = doc;
    let lp = luprec(d);
    let mut texts: Vec<(Handle, Change)> = Vec::new();
    for (t, f) in d.fields.iter().filter(|(t, _)| wanted(t)) {
        let Some(e) = d.entity(*t) else { continue };
        let Some(current) = text_of(&e.kind) else { continue };
        let ctx = Ctx { d, host: Some(e), luprec: lp };
        if let Some(c) = decide(current, f, ctx.field(f, matches!(e.kind, EntityKind::MText(_)))) {
            texts.push((*t, c));
        }
    }
    let mut attribs: Vec<(Handle, usize, Change)> = Vec::new();
    let stores = std::iter::once(&d.model).chain(d.layouts.iter().map(|l| &l.entities));
    for e in stores.flat_map(|s| s.iter()) {
        let EntityKind::Insert(i) = &e.kind else { continue };
        if !wanted(&e.handle) || i.attribs.iter().all(|a| a.field.is_none()) {
            continue;
        }
        let ctx = Ctx { d, host: Some(e), luprec: lp };
        for (k, a) in i.attribs.iter().enumerate() {
            let Some(f) = &a.field else { continue };
            if let Some(c) = decide(&a.text.value, f, ctx.field(f, false)) {
                attribs.push((e.handle, k, c));
            }
        }
    }
    if texts.is_empty() && attribs.is_empty() {
        return 0;
    }
    let n = texts.len() + attribs.len();
    let d = Arc::make_mut(doc);
    for (t, c) in texts {
        match c {
            Change::Write(v) => {
                let _ = d.modify_entity(t, |e| set_text(&mut e.kind, &v));
                if let Some(f) = d.fields.get_mut(&t) {
                    f.shown = v;
                }
            }
            Change::Drop => {
                d.fields.remove(&t);
            }
        }
    }
    for (h, k, c) in attribs {
        let _ = d.modify_entity(h, |e| {
            let EntityKind::Insert(i) = &mut e.kind else { return };
            let Some(a) = i.attribs.get_mut(k) else { return };
            match c {
                Change::Write(v) => {
                    set_attrib_text(a, &v);
                    if let Some(f) = &mut a.field {
                        f.shown = v;
                    }
                }
                Change::Drop => a.field = None,
            }
        });
    }
    n
}

fn handle_of(cmd: &str, p: &Value, key: &str) -> Result<Option<Handle>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => super::curves::handle_value(v).map(Some).ok_or_else(|| bad(cmd, format!("`{key}`: {v} is not an object handle"))),
    }
}

/// Where a new field goes.
enum Host {
    New(cadcraft_geom::Vec2),
    Text(Handle),
    Attrib(Handle, usize),
}

fn run_field(s: &mut Session, p: &Value) -> Result<Value> {
    let d = s.doc()?;
    let host = if let Some(t) = handle_of("field", p, "text")? {
        if !d.entity(t).is_some_and(|e| matches!(e.kind, EntityKind::Text(_) | EntityKind::MText(_))) {
            return Err(bad("field", "`text` must be a TEXT or MTEXT"));
        }
        Host::Text(t)
    } else if let Some(ins) = handle_of("field", p, "insert")? {
        let tag = str_param(p, "tag").ok_or_else(|| bad("field", "`tag` is required with `insert`"))?;
        let Some(EntityKind::Insert(i)) = d.entity(ins).map(|e| &e.kind) else { return Err(bad("field", "`insert` must be a block reference")) };
        let k = i
            .attribs
            .iter()
            .position(|a| a.tag.eq_ignore_ascii_case(tag))
            .ok_or_else(|| bad("field", format!("the block has no attribute {tag}")))?;
        Host::Attrib(ins, k)
    } else {
        Host::New(point_req("field", p, "at")?)
    };
    let mut object = handle_of("field", p, "object")?.ok_or_else(|| bad("field", "`object` is required"))?;
    let name = str_param(p, "property").ok_or_else(|| bad("field", "`property` is required"))?;
    let (prop, coords) = match name.trim().to_ascii_lowercase().as_str() {
        "x" => (FieldProp::Position, 1),
        "y" => (FieldProp::Position, 2),
        "z" => (FieldProp::Position, 4),
        _ => (
            FieldProp::parse(name).ok_or_else(|| {
                bad(
                    "field",
                    "`property` must be area, perimeter, length, position, x, y, startPoint, endPoint, radius, diameter, measurement or textString",
                )
            })?,
            3,
        ),
    };
    let src = d.entity(object).ok_or_else(|| bad("field", "no such object"))?;
    if prop_value(d, &src.kind, prop).is_none() {
        return Err(bad("field", format!("the object has no {}", prop.name())));
    }
    let precision = match p.get("precision") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_u64().filter(|n| *n <= u64::from(cadcraft_doc::MAX_FIELD_PRECISION)).ok_or_else(|| bad("field", "`precision` must be 0 to 8"))?
                as u8,
        ),
    };
    let factor = f64_or(p, "factor", 1.0);
    if !factor.is_finite() || factor == 0.0 {
        return Err(bad("field", "`factor` must be a non-zero number"));
    }
    // A block attribute showing its own block follows the block's copies.
    if let Host::Attrib(ins, _) = host
        && ins == object
    {
        object = SELF;
    }
    let format = NumFormat {
        precision,
        factor,
        prefix: str_param(p, "prefix").unwrap_or_default().to_string(),
        suffix: str_param(p, "suffix").unwrap_or_default().to_string(),
        coords,
        ..NumFormat::default()
    };
    let mut field = Field::simple(object, prop, format);
    let lp = luprec(d);
    let (handle, value) = match host {
        Host::Attrib(ins, k) => {
            let value = Ctx { d, host: d.entity(ins).map(|e| &**e), luprec: lp }.field(&field, false);
            field.shown.clone_from(&value);
            s.doc_mut()?.modify_entity(ins, |e| {
                if let EntityKind::Insert(i) = &mut e.kind
                    && let Some(a) = i.attribs.get_mut(k)
                {
                    set_attrib_text(a, &value);
                    a.field = Some(field);
                }
            })?;
            (ins, value)
        }
        Host::Text(t) => {
            let e = d.entity(t).map(|e| &**e);
            let mtext = e.is_some_and(|e| matches!(e.kind, EntityKind::MText(_)));
            let value = Ctx { d, host: e, luprec: lp }.field(&field, mtext);
            field.shown.clone_from(&value);
            let dm = s.doc_mut()?;
            dm.modify_entity(t, |e| set_text(&mut e.kind, &value))?;
            dm.fields.insert(t, field);
            (t, value)
        }
        Host::New(at) => {
            let value = Ctx { d, host: None, luprec: lp }.field(&field, true);
            let height = f64_or(p, "height", d.header.f64("TEXTSIZE", 0.2));
            if !(height > 0.0 && height.is_finite()) {
                return Err(bad("field", "height must be positive"));
            }
            let style = d.header.str("TEXTSTYLE", "Standard");
            field.shown.clone_from(&value);
            let h = s.add_entity(EntityKind::MText(MText {
                insert: super::helpers::v3(at),
                height,
                width: 0.0,
                attach: 1,
                rotation: 0.0,
                style,
                contents: value.clone(),
                line_spacing: 1.0,
                line_spacing_exact: false,
                columns: None,
            }))?;
            s.doc_mut()?.fields.insert(h, field);
            (h, value)
        }
    };
    Ok(json!({ "handle": handle.hex(), "value": value }))
}

fn run_updatefield(s: &mut Session, p: &Value) -> Result<Value> {
    let hs = targets(s, p)?;
    let st = s.state_mut()?;
    let n = refresh(&mut st.doc, (!hs.is_empty()).then_some(&hs[..]));
    Ok(json!({ "updated": n, "message": format!("{n} field(s) updated.") }))
}

#[derive(Default)]
struct FieldM {
    object: Option<Handle>,
    props: Vec<FieldProp>,
    prop: Option<(FieldProp, u8)>,
}

/// The keyword offered for a property.
fn keyword(p: FieldProp) -> &'static str {
    match p {
        FieldProp::Area => "Area",
        FieldProp::Perimeter => "Perimeter",
        FieldProp::Length => "Length",
        FieldProp::Position => "Coordinates",
        FieldProp::StartPoint => "Start",
        FieldProp::EndPoint => "End",
        FieldProp::Radius => "Radius",
        FieldProp::Diameter => "Diameter",
        FieldProp::Measurement => "Measurement",
        FieldProp::TextString => "Text",
    }
}

impl FieldM {
    fn keywords(&self) -> Vec<&'static str> {
        let mut kws: Vec<&str> = self.props.iter().map(|p| keyword(*p)).collect();
        if self.props.contains(&FieldProp::Position) {
            kws.extend(["X", "Y"]);
        }
        kws
    }
}

impl Interactive for FieldM {
    fn name(&self) -> &'static str {
        "FIELD"
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        if self.object.is_none() {
            return Prompt::new("Select object", Accept::SELECT);
        }
        if self.prop.is_none() {
            let kws = self.keywords();
            let mut pr = Prompt::new("Enter property", Accept::TEXT).kw(&kws);
            if let Some(first) = kws.first() {
                pr = pr.default(*first);
            }
            return pr;
        }
        Prompt::new("Specify insertion point", Accept::POINT)
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        let Some(object) = self.object else {
            match i {
                Input::Pick(hs) => {
                    let Some(h) = hs.first().copied() else { return Ok(Step::Continue) };
                    let d = s.doc()?;
                    let props = d.entity(h).map(|e| props_of(d, &e.kind)).unwrap_or_default();
                    if props.is_empty() {
                        s.echo("The object has no area, length or position.");
                    } else {
                        self.object = Some(h);
                        self.props = props;
                    }
                }
                Input::Enter => return Ok(Step::Done),
                _ => s.echo("*Invalid selection*"),
            }
            return Ok(Step::Continue);
        };
        let Some((prop, coords)) = self.prop else {
            let chosen = match i {
                Input::Enter => self.props.first().map(|p| (*p, 3)),
                Input::Text(t) | Input::Keyword(t) => match t.trim().to_ascii_lowercase().as_str() {
                    "x" => Some((FieldProp::Position, 1)),
                    "y" => Some((FieldProp::Position, 2)),
                    _ => FieldProp::parse(&t).map(|p| (p, 3)),
                }
                .filter(|(p, _)| self.props.contains(p)),
                _ => return Ok(Step::Continue),
            };
            match chosen {
                Some(p) => self.prop = Some(p),
                None => s.echo("Invalid option keyword."),
            }
            return Ok(Step::Continue);
        };
        match i {
            Input::Point(at) => {
                let property = match coords {
                    1 => "x",
                    2 => "y",
                    _ => prop.name(),
                };
                let r = run_field(s, &json!({ "object": object.hex(), "property": property, "at": [at.x, at.y] }))?;
                if let Some(v) = r["value"].as_str() {
                    s.echo(format!("Field: {v}"));
                }
                Ok(Step::Done)
            }
            Input::Enter => Ok(Step::Done),
            _ => Ok(Step::Continue),
        }
    }
}
