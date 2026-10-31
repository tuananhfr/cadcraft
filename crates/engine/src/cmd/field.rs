//! FIELD and UPDATEFIELD (UbotCAD V5.8.1 #30): a multiline text showing the area, perimeter,
//! length, position or radius of an object, worked out again after every command that changes
//! the drawing (see [`crate::assoc::after_command`]), as AutoCAD's object property fields.

use std::sync::Arc;

use cadcraft_doc::{Drawing, EntityKind, Field, FieldProp, FieldValue, Handle, MText};
use cadcraft_geom::Vec2;
use serde_json::{Value, json};

use super::*;
use crate::{Accept, Input, Interactive, Prompt, Result, Session, Step};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("field", "Field", run_field)
            .menu(&["Insert", "Field..."])
            .params(
                "{object: handle, property: area|perimeter|length|position|x|y|radius|diameter, at?: [x,y] (a new MTEXT) | text?: handle \
                 (an existing TEXT or MTEXT), height?, precision? (default LUPREC), factor? (e.g. 0.000001 for mm² to m²), prefix?, suffix?} \
                 → {handle, value}: the text shows the property and follows the object",
            )
            .interactive(|_| Ok(Box::new(FieldM::default()))),
        CommandSpec::new("updatefield", "Update Fields", run_updatefield)
            .menu(&["Tools", "Update Fields"])
            .params("{handles?} (default: the selection, else every field) → {updated}"),
    ]
}

/// The value of `prop` of an object, if it has one.
pub(crate) fn prop_value(k: &EntityKind, prop: FieldProp) -> Option<FieldValue> {
    let num = |v: f64| v.is_finite().then_some(FieldValue::Number(v));
    match prop {
        FieldProp::Area => num(super::inquiry::kind_area(k)?.0),
        FieldProp::Perimeter => num(super::inquiry::kind_area(k)?.1),
        FieldProp::Length => match k {
            EntityKind::Circle(_) | EntityKind::Region(_) | EntityKind::Hatch(_) => None,
            _ => num(super::curves::Chain::of(k)?.len()),
        },
        FieldProp::Position => base_point(k).map(|p| FieldValue::Point(p.x, p.y)),
        FieldProp::X => num(base_point(k)?.x),
        FieldProp::Y => num(base_point(k)?.y),
        FieldProp::Radius | FieldProp::Diameter => {
            let r = match k {
                EntityKind::Circle(c) => c.radius,
                EntityKind::Arc(a) => a.radius,
                _ => return None,
            };
            num(if prop == FieldProp::Diameter { 2.0 * r } else { r })
        }
    }
}

/// The point a position field shows: a centre, insertion point, location or first point.
fn base_point(k: &EntityKind) -> Option<Vec2> {
    Some(match k {
        EntityKind::Point(p) => p.p.xy(),
        EntityKind::Circle(c) => c.center.xy(),
        EntityKind::Arc(a) => a.center.xy(),
        EntityKind::Ellipse(e) => e.center.xy(),
        EntityKind::Text(t) => t.insert.xy(),
        EntityKind::MText(m) => m.insert.xy(),
        EntityKind::Insert(i) => i.insert.xy(),
        EntityKind::Line(l) => l.a.xy(),
        EntityKind::LwPolyline(p) => p.vertices.first()?.p,
        EntityKind::Polyline3d(p) => p.points.first()?.xy(),
        _ => return None,
    })
}

/// The properties `k` has, in keyword order.
fn props_of(k: &EntityKind) -> Vec<FieldProp> {
    FieldProp::ALL.into_iter().filter(|p| prop_value(k, *p).is_some()).collect()
}

/// The text a field shows now.
pub(crate) fn shown(d: &Drawing, f: &Field) -> String {
    f.display(d.entity(f.object).and_then(|e| prop_value(&e.kind, f.prop)))
}

/// `t` as MTEXT contents (the backslash and braces escaped).
fn mtext_escape(t: &str) -> String {
    t.replace('\\', "\\\\").replace('{', "\\{").replace('}', "\\}")
}

/// What a TEXT or MTEXT holds now, in the form [`set_text`] writes.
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
        EntityKind::MText(m) => m.contents = mtext_escape(v),
        _ => {}
    }
}

fn stored(k: &EntityKind, v: &str) -> String {
    if matches!(k, EntityKind::MText(_)) { mtext_escape(v) } else { v.to_string() }
}

/// Work out the fields of the texts `only` (all when `None`) again; the number of texts changed.
pub(crate) fn refresh(doc: &mut Arc<Drawing>, only: Option<&[Handle]>) -> usize {
    if doc.fields.is_empty() {
        return 0;
    }
    let changes: Vec<(Handle, String)> = doc
        .fields
        .iter()
        .filter(|(t, _)| only.is_none_or(|o| o.contains(t)))
        .filter_map(|(t, f)| {
            let e = doc.entity(*t)?;
            let v = shown(doc, f);
            (text_of(&e.kind)? != stored(&e.kind, &v)).then_some((*t, v))
        })
        .collect();
    if changes.is_empty() {
        return 0;
    }
    let d = Arc::make_mut(doc);
    for (t, v) in &changes {
        let _ = d.modify_entity(*t, |e| set_text(&mut e.kind, v));
    }
    changes.len()
}

fn handle_of(cmd: &str, p: &Value, key: &str) -> Result<Option<Handle>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => super::curves::handle_value(v).map(Some).ok_or_else(|| bad(cmd, format!("`{key}`: {v} is not an object handle"))),
    }
}

fn run_field(s: &mut Session, p: &Value) -> Result<Value> {
    let object = handle_of("field", p, "object")?.ok_or_else(|| bad("field", "`object` is required"))?;
    let name = str_param(p, "property").ok_or_else(|| bad("field", "`property` is required"))?;
    let prop =
        FieldProp::parse(name).ok_or_else(|| bad("field", "`property` must be area, perimeter, length, position, x, y, radius or diameter"))?;
    let d = s.doc()?;
    let src = d.entity(object).ok_or_else(|| bad("field", "no such object"))?;
    if prop_value(&src.kind, prop).is_none() {
        return Err(bad("field", format!("the object has no {}", prop.name())));
    }
    let precision = match p.get("precision") {
        None | Some(Value::Null) => d.header.i64("LUPREC", 4).clamp(0, i64::from(Field::MAX_PRECISION)) as u8,
        Some(v) => v.as_u64().filter(|n| *n <= u64::from(Field::MAX_PRECISION)).ok_or_else(|| bad("field", "`precision` must be 0 to 8"))? as u8,
    };
    let factor = f64_or(p, "factor", 1.0);
    if !factor.is_finite() || factor == 0.0 {
        return Err(bad("field", "`factor` must be a non-zero number"));
    }
    let field = Field {
        object,
        prop,
        precision,
        factor,
        prefix: str_param(p, "prefix").unwrap_or_default().to_string(),
        suffix: str_param(p, "suffix").unwrap_or_default().to_string(),
    };
    let value = shown(d, &field);
    let text = match handle_of("field", p, "text")? {
        Some(t) => {
            if !d.entity(t).is_some_and(|e| matches!(e.kind, EntityKind::Text(_) | EntityKind::MText(_))) {
                return Err(bad("field", "`text` must be a TEXT or MTEXT"));
            }
            s.doc_mut()?.modify_entity(t, |e| set_text(&mut e.kind, &value))?;
            t
        }
        None => {
            let at = point_req("field", p, "at")?;
            let height = f64_or(p, "height", d.header.f64("TEXTSIZE", 0.2));
            if !(height > 0.0 && height.is_finite()) {
                return Err(bad("field", "height must be positive"));
            }
            let style = d.header.str("TEXTSTYLE", "Standard");
            s.add_entity(EntityKind::MText(MText {
                insert: super::helpers::v3(at),
                height,
                width: 0.0,
                attach: 1,
                rotation: 0.0,
                style,
                contents: mtext_escape(&value),
                line_spacing: 1.0,
                line_spacing_exact: false,
                columns: None,
            }))?
        }
    };
    s.doc_mut()?.fields.insert(text, field);
    Ok(json!({ "handle": text.hex(), "value": value }))
}

fn run_updatefield(s: &mut Session, p: &Value) -> Result<Value> {
    let hs = targets(s, p)?;
    let st = s.state_mut()?;
    let only: Vec<Handle> = hs.into_iter().filter(|h| st.doc.fields.contains_key(h)).collect();
    let n = refresh(&mut st.doc, (!only.is_empty()).then_some(&only[..]));
    Ok(json!({ "updated": n, "message": format!("{n} field(s) updated.") }))
}

#[derive(Default)]
struct FieldM {
    object: Option<Handle>,
    props: Vec<FieldProp>,
    prop: Option<FieldProp>,
}

/// The keyword offered for a property.
fn keyword(p: FieldProp) -> &'static str {
    match p {
        FieldProp::Area => "Area",
        FieldProp::Perimeter => "Perimeter",
        FieldProp::Length => "Length",
        FieldProp::Position => "Coordinates",
        FieldProp::X => "X",
        FieldProp::Y => "Y",
        FieldProp::Radius => "Radius",
        FieldProp::Diameter => "Diameter",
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
            let kws: Vec<&str> = self.props.iter().map(|p| keyword(*p)).collect();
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
                    let props = s.doc()?.entity(h).map(|e| props_of(&e.kind)).unwrap_or_default();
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
        let Some(prop) = self.prop else {
            let chosen = match i {
                Input::Enter => self.props.first().copied(),
                Input::Text(t) | Input::Keyword(t) => FieldProp::parse(&t).filter(|p| self.props.contains(p)),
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
                let r = run_field(s, &json!({ "object": object.hex(), "property": prop.name(), "at": [at.x, at.y] }))?;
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
