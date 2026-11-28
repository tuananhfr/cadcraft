//! Drawing access from LISP: `command`, system variables, entity lists (`entget`, `entmake`,
//! `entmod`, `entdel`, `entlast`, `entnext`, `handent`), selection sets (`ssget` and friends),
//! symbol tables (`tblsearch`, `tblnext`) and unit conversions (`rtos`, `angtos`, `distof`,
//! `angtof`).
//!
//! Entity lists use the DXF groups the file reader and writer use (through
//! [`crate::cmd::file::entity_codec`]), so what `entget` shows is what a DXF file holds, except
//! for angles, which are radians in a list and degrees in a file.

use std::sync::{Arc, Mutex};

use cadcraft_doc::{Entity, Handle, Space};
use cadcraft_dxf::Tag;
use cadcraft_geom::Vec2;

use super::LispError;
use super::builtins::args_err;
use super::eval::{Ctx, Flow, Need};
use super::value::{PickSet, Value, to_text};
use crate::{Input, Session};

fn arity(a: &[Value], min: usize, max: usize) -> Result<(), LispError> {
    if a.len() < min {
        return Err(args_err(true));
    }
    if a.len() > max {
        return Err(args_err(false));
    }
    Ok(())
}

fn ename(v: &Value) -> Result<Handle, LispError> {
    match v {
        Value::Ename(h) => Ok(*h),
        other => Err(LispError::bad_arg("lentityp", other)),
    }
}

fn string(v: &Value) -> Result<String, LispError> {
    match v {
        Value::Str(s) => Ok(s.to_string()),
        other => Err(LispError::bad_arg("stringp", other)),
    }
}

fn pickset(v: &Value) -> Result<PickSet, LispError> {
    match v {
        Value::PickSet(p) => Ok(p.clone()),
        other => Err(LispError::bad_arg("lselsetp", other)),
    }
}

fn new_pickset(ctx: &mut Ctx<'_>, items: Vec<Handle>) -> Value {
    let id = ctx.env.next_pickset;
    ctx.env.next_pickset = ctx.env.next_pickset.wrapping_add(1);
    Value::PickSet(PickSet { id, items: Arc::new(Mutex::new(items)) })
}

fn items(p: &PickSet) -> Vec<Handle> {
    p.items.lock().map(|v| v.clone()).unwrap_or_default()
}

// ---------------- command ----------------

/// A command whose plain name opens a palette runs in its command-line form from `(command)`,
/// as in AutoCAD: `(command "_xref" "_R" "kt*")` answers -XREF's prompts.
fn command_line_form(name: &str) -> String {
    let bare = name.trim().trim_start_matches(['_', '.']);
    if bare.starts_with('-') {
        return name.to_string();
    }
    match crate::cmd::resolve_alias(&bare.to_ascii_lowercase()).as_str() {
        "xref" => format!("{}-xref", &name.trim()[..name.trim().len() - bare.len()]),
        _ => name.to_string(),
    }
}

/// `(command arg…)`: arguments go to the command line as typed input: a string starts a command
/// or answers a prompt ("" is Enter), a number or a point is entered, an entity name or a
/// selection set picks objects, and `pause` waits for the user. A command not finished by the
/// arguments stays active for the next `command` call. No arguments: cancel the active command.
pub fn command(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    if a.is_empty() {
        if ctx.s.running.is_some() {
            ctx.s.cancel();
        }
        return Ok(Flow::Value(Value::Nil));
    }
    for (i, arg) in a.iter().enumerate() {
        ctx.s.command_cancelled = false;
        match arg {
            Value::Nil => {}
            Value::Str(s) if &**s == "\\" => {
                // `pause`: the user answers this prompt, then the rest goes in.
                if ctx.s.running.is_some() {
                    let rest = a[i + 1..].to_vec();
                    let f = super::eval::lookup(ctx.env, &super::value::Sym::new("COMMAND"));
                    return Ok(if rest.is_empty() { Flow::Wait(Need::Pause) } else { Flow::WaitThen(Need::Pause, f, rest) });
                }
            }
            Value::Str(s) => {
                let answering = ctx.s.running.is_some();
                let r = if !answering {
                    if s.trim().is_empty() { Ok(()) } else { ctx.s.start(&command_line_form(s)) }
                } else if s.is_empty() {
                    ctx.s.input(Input::Enter)
                } else {
                    ctx.s.typed_by_lisp = true;
                    let r = ctx.s.typed(s);
                    ctx.s.typed_by_lisp = false;
                    r
                };
                if let Err(e) = r {
                    ctx.s.echo(e.to_string());
                    // A prompt that can't take the text ("AcDbEntity" for a point) stops the
                    // routine; an unknown command name does not (AutoCAD).
                    if answering {
                        ctx.s.command_cancelled = true;
                    }
                }
            }
            Value::Int(_) | Value::Real(_) => {
                if ctx.s.running.is_some() {
                    let text = match arg {
                        Value::Int(n) => n.to_string(),
                        Value::Real(r) => format!("{r}"),
                        _ => String::new(),
                    };
                    if let Err(e) = ctx.s.typed(&text) {
                        ctx.s.echo(e.to_string());
                        ctx.s.command_cancelled = true;
                    }
                }
            }
            Value::Ename(h) => feed(ctx.s, Input::Pick(vec![*h])),
            Value::PickSet(p) => feed(ctx.s, Input::Pick(items(p))),
            Value::Cons(_) => {
                if let Some(p) = arg.as_point() {
                    feed(ctx.s, Input::Point(Vec2::new(p[0], p[1])));
                } else if let Value::Ename(h) = arg.car() {
                    // An `entsel` result: (ename point).
                    feed(ctx.s, Input::Pick(vec![h]));
                } else {
                    return Err(LispError::bad_arg("command argument", arg));
                }
            }
            other => return Err(LispError::bad_arg("command argument", other)),
        }
        // The command refused this input or cancelled itself at it: the routine stops (AutoCAD),
        // rather than the rest of the arguments answering other prompts or starting commands.
        if std::mem::take(&mut ctx.s.command_cancelled) {
            // The command still asking again goes too.
            if ctx.s.running.is_some() {
                let _ = ctx.s.input(Input::Cancel);
                ctx.s.command_cancelled = false;
            }
            return Err(LispError::new("Function cancelled"));
        }
    }
    Ok(Flow::Value(Value::Nil))
}

fn feed(s: &mut Session, input: Input) {
    if s.running.is_some()
        && let Err(e) = s.input(input)
    {
        s.echo(e.to_string());
    }
}

// ---------------- system variables ----------------

/// A JSON value as LISP: integers, reals, strings, lists (points).
pub fn from_json(v: &serde_json::Value) -> Value {
    match v {
        serde_json::Value::Null => Value::Nil,
        serde_json::Value::Bool(b) => Value::Int(i32::from(*b)),
        serde_json::Value::Number(n) => match n.as_i64().and_then(|i| i32::try_from(i).ok()) {
            Some(i) => Value::Int(i),
            None => Value::Real(n.as_f64().unwrap_or(0.0)),
        },
        serde_json::Value::String(s) => Value::str(s),
        serde_json::Value::Array(items) => Value::list(items.iter().map(from_json).collect::<Vec<_>>()),
        serde_json::Value::Object(_) => Value::str(&v.to_string()),
    }
}

/// A LISP value as JSON (for `setvar`).
pub fn to_json(v: &Value) -> serde_json::Value {
    match v {
        Value::Nil => serde_json::Value::Null,
        Value::Int(i) => serde_json::json!(i),
        Value::Real(r) => serde_json::json!(r),
        Value::Str(s) => serde_json::json!(&**s),
        Value::Cons(_) => serde_json::Value::Array(v.iter().map(|x| to_json(&x)).collect()),
        other => serde_json::json!(to_text(other, false)),
    }
}

pub fn getvar(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 1, 1)?;
    let name = string(&a[0])?;
    Ok(Flow::Value(crate::sysvars::get(ctx.s, &name).map(|v| from_json(&v)).unwrap_or_default()))
}

pub fn setvar(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 2, 2)?;
    let name = string(&a[0])?;
    match crate::sysvars::set(ctx.s, &name, &to_json(&a[1])) {
        Ok(()) => Ok(Flow::Value(a[1].clone())),
        Err(_) => Err(LispError::new(format!("AutoCAD variable setting rejected: {} {}", to_text(&a[0], true), to_text(&a[1], true)))),
    }
}

// ---------------- entity lists ----------------

/// Groups whose value is a point: 10–18, 110–112, 210, 1010–1013 (x), with y and z 10 and 20
/// higher.
fn point_group(code: i32) -> bool {
    (10..=18).contains(&code) || (110..=112).contains(&code) || code == 210 || (1010..=1013).contains(&code)
}

/// Groups 50–58 are angles: degrees in a DXF file, radians in entity lists (DXF Reference,
/// group code value types). `f` converts each one; an MTEXT's 50 after its column type (75) is
/// a column height.
fn convert_angles(kind: &str, tags: &mut [Tag], f: fn(f64) -> f64) {
    let mtext = kind.eq_ignore_ascii_case("MTEXT");
    for t in tags {
        if mtext && t.code == 75 {
            break;
        }
        if !(50..=58).contains(&t.code) {
            continue;
        }
        let v = match t.value {
            cadcraft_dxf::Value::Real(r) => r,
            cadcraft_dxf::Value::Int(i) => i as f64,
            _ => continue,
        };
        t.value = cadcraft_dxf::Value::Real(f(v));
    }
}

fn tag_value(t: &Tag) -> Value {
    match &t.value {
        cadcraft_dxf::Value::Str(s) | cadcraft_dxf::Value::Hex(s) => Value::str(s),
        cadcraft_dxf::Value::Real(r) => Value::Real(*r),
        cadcraft_dxf::Value::Int(i) => Value::Int(i32::try_from(*i).unwrap_or(if *i < 0 { i32::MIN } else { i32::MAX })),
        cadcraft_dxf::Value::Bool(b) => Value::Int(i32::from(*b)),
    }
}

/// DXF groups as an association list: points combined into lists `(10 x y z)`.
fn groups_to_list(tags: &[Tag]) -> Vec<Value> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(t) = tags.get(i) {
        if point_group(t.code) {
            let x = tag_value(t).as_number().unwrap_or(0.0);
            let y = tags.get(i + 1).filter(|n| n.code == t.code + 10).and_then(|n| tag_value(n).as_number());
            let z = tags.get(i + 2).filter(|n| n.code == t.code + 20 && y.is_some()).and_then(|n| tag_value(n).as_number());
            match (y, z) {
                (Some(y), Some(z)) => {
                    out.push(Value::list(vec![Value::Int(t.code), Value::Real(x), Value::Real(y), Value::Real(z)]));
                    i += 3;
                }
                (Some(y), None) => {
                    out.push(Value::list(vec![Value::Int(t.code), Value::Real(x), Value::Real(y)]));
                    i += 2;
                }
                _ => {
                    out.push(Value::cons(Value::Int(t.code), Value::Real(x)));
                    i += 1;
                }
            }
            continue;
        }
        out.push(Value::cons(Value::Int(t.code), tag_value(t)));
        i += 1;
    }
    out
}

/// An association list back to DXF groups (points split into x, y, z groups). The type
/// (`0`), the entity name (`-1`), the handle (`5`), the owner (`330`) and the layout (`410`) are
/// left out: they aren't the entity's to set.
fn list_to_groups(list: &Value) -> Result<(String, Vec<Tag>), LispError> {
    let mut kind = None;
    let mut tags = Vec::new();
    for item in list.iter() {
        let Value::Cons(c) = &item else { return Err(LispError::bad_arg("listp", &item)) };
        let Value::Int(code) = c.car else { return Err(LispError::bad_arg("fixnump", &c.car)) };
        let v = c.cdr.clone();
        match code {
            0 => {
                kind = Some(match &v {
                    Value::Str(s) => s.to_ascii_uppercase(),
                    other => return Err(LispError::bad_arg("stringp", other)),
                })
            }
            -1 | 5 | 330 | 360 | 410 | 102 => {}
            // Extended data: (-3 ("APP" (1000 . "…") …) …).
            -3 => {
                for app in v.iter() {
                    let Value::Str(name) = app.car() else { return Err(LispError::bad_arg("stringp", &app.car())) };
                    tags.push(Tag::s(1001, &*name));
                    for g in app.cdr().iter() {
                        let Value::Int(c) = g.car() else { return Err(LispError::bad_arg("fixnump", &g.car())) };
                        push_group(&mut tags, c, &g.cdr())?;
                    }
                }
            }
            _ => push_group(&mut tags, code, &v)?,
        }
    }
    Ok((kind.ok_or_else(|| LispError::new("bad DXF group: no entity type (0)"))?, tags))
}

fn push_group(tags: &mut Vec<Tag>, code: i32, v: &Value) -> Result<(), LispError> {
    if point_group(code) && matches!(v, Value::Cons(_)) {
        let p = v.as_point().ok_or_else(|| LispError::bad_arg("2D/3D point", v))?;
        tags.push(Tag::f(code, p[0]));
        tags.push(Tag::f(code + 10, p[1]));
        tags.push(Tag::f(code + 20, p[2]));
        return Ok(());
    }
    tags.push(match v {
        Value::Int(i) => Tag::i(code, i64::from(*i)),
        Value::Real(r) => Tag::f(code, *r),
        Value::Str(s) => Tag::s(code, &**s),
        Value::Ename(h) => Tag::s(code, h.hex()),
        other => return Err(LispError::bad_arg("DXF group value", other)),
    });
    Ok(())
}

fn codec() -> Result<&'static crate::cmd::file::EntityCodec, LispError> {
    crate::cmd::file::entity_codec().ok_or_else(|| LispError::new("entity lists are not available in this build"))
}

fn space_of(d: &cadcraft_doc::Drawing, h: Handle) -> Option<Space> {
    d.space_of(h)
}

pub fn entget(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 1, 2)?;
    let h = ename(&a[0])?;
    let Ok(d) = ctx.s.doc() else { return Ok(Flow::Value(Value::Nil)) };
    let layout_of = |p: Handle| match space_of(d, p) {
        Some(Space::Paper(name)) => name,
        _ => "Model".into(),
    };
    if let Some((parent, at)) = sub_of(h) {
        let Some(e) = d.entity(parent) else { return Ok(Flow::Value(Value::Nil)) };
        let mut recs = (codec()?.records)(d, e);
        let n = attrib_count(d, parent);
        let idx = match at {
            Some(i) if i < n => 1 + i,
            None if n > 0 => 1 + n,
            _ => return Ok(Flow::Value(Value::Nil)),
        };
        let Some((kind, mut tags)) = (idx < recs.len()).then(|| recs.swap_remove(idx)) else { return Ok(Flow::Value(Value::Nil)) };
        convert_angles(&kind, &mut tags, f64::to_radians);
        let xdata = split_xdata(&mut tags);
        let mut list = entity_list(h, &kind, &tags, &layout_of(parent), Some(parent));
        if at.is_none() {
            // A SEQEND names the object it ends.
            list.push(Value::cons(Value::Int(-2), Value::Ename(parent)));
        }
        list.extend(xdata_list(&xdata, a.get(1)));
        return Ok(Flow::Value(Value::list(list)));
    }
    let Some(e) = d.entity(h) else { return Ok(Flow::Value(Value::Nil)) };
    let (kind, mut tags) = (codec()?.groups)(d, e);
    convert_angles(&kind, &mut tags, f64::to_radians);
    let xdata = split_xdata(&mut tags);
    let mut list = entity_list(h, &kind, &tags, &layout_of(h), None);
    list.extend(xdata_list(&xdata, a.get(1)));
    Ok(Flow::Value(Value::list(list)))
}

/// Take the extended data (from the first `1001`) off the groups.
fn split_xdata(tags: &mut Vec<Tag>) -> Vec<Tag> {
    let at = tags.iter().position(|t| t.code == 1001).unwrap_or(tags.len());
    tags.split_off(at)
}

/// The application names of extended data, upper case.
fn xdata_apps(xdata: &[Tag]) -> Vec<String> {
    xdata.iter().filter(|t| t.code == 1001).map(|t| t.str().to_uppercase()).collect()
}

/// The extended data `(entget e apps)` asked for, as AutoCAD lists it: `(-3 ("APP" (1000 . "…")
/// …) …)`; nothing without an application list (as AutoCAD) or when no application matches.
fn xdata_list(xdata: &[Tag], apps: Option<&Value>) -> Option<Value> {
    let patterns: Vec<String> = apps?.iter().filter_map(|v| match v {
        Value::Str(s) => Some(s.to_uppercase()),
        _ => None,
    }).collect();
    let mut out = vec![Value::Int(-3)];
    let mut i = 0;
    while i < xdata.len() {
        let end = xdata[i + 1..].iter().position(|t| t.code == 1001).map_or(xdata.len(), |j| i + 1 + j);
        let app = xdata[i].str();
        if patterns.iter().any(|p| p.split(',').any(|w| super::builtins::wild_match(&app.to_uppercase(), w.trim()))) {
            let mut items = vec![Value::str(&app)];
            items.extend(groups_to_list(&xdata[i + 1..end]));
            out.push(Value::list(items));
        }
        i = end;
    }
    (out.len() > 1).then(|| Value::list(out))
}

/// An entity list: the name, the type, the owner of a sub-entity, then the groups with the
/// layout name after the AcDbEntity marker, as AutoCAD lists them.
fn entity_list(h: Handle, kind: &str, tags: &[Tag], layout: &str, owner: Option<Handle>) -> Vec<Value> {
    let mut items = vec![Value::cons(Value::Int(-1), Value::Ename(h)), Value::cons(Value::Int(0), Value::str(kind))];
    if let Some(o) = owner {
        items.push(Value::cons(Value::Int(330), Value::Ename(o)));
    }
    let mut placed_layout = false;
    for v in groups_to_list(tags) {
        let after_marker = !placed_layout && v.car().as_number() == Some(100.0) && matches!(v.cdr(), Value::Str(ref s) if &**s == "AcDbEntity");
        items.push(v);
        if after_marker {
            items.push(Value::cons(Value::Int(410), Value::str(layout)));
            placed_layout = true;
        }
    }
    items
}

// ---------------- sub-entities: a block reference's attributes and its SEQEND ----------------

/// A block reference's attributes and its SEQEND have no handles of their own here; their entity
/// names carry the top bit, the reference's handle and the place (attribute 1, 2, … or SEQEND).
const SUB: u64 = 1 << 63;
const SEQEND_AT: u64 = 0xFFFF;

fn sub_name(parent: Handle, at: u64) -> Handle {
    Handle(SUB | (parent.0 << 16) | at)
}

/// The reference and the attribute index (`None`: its SEQEND) a sub-entity name stands for.
fn sub_of(h: Handle) -> Option<(Handle, Option<usize>)> {
    if h.0 & SUB == 0 {
        return None;
    }
    let at = h.0 & 0xFFFF;
    let index = match at {
        0 => return None,
        SEQEND_AT => None,
        i => Some(i as usize - 1),
    };
    Some((Handle((h.0 & !SUB) >> 16), index))
}

/// How many attributes a block reference has (0 for anything else).
fn attrib_count(d: &cadcraft_doc::Drawing, h: Handle) -> usize {
    match d.entity(h).map(|e| &e.kind) {
        Some(cadcraft_doc::EntityKind::Insert(i)) if h.0 < 1 << 47 => i.attribs.len().min(SEQEND_AT as usize - 1),
        _ => 0,
    }
}

/// `entmod` of an attribute: its groups replace the attribute in its block reference.
fn entmod_attrib(ctx: &mut Ctx<'_>, list: &Value, parent: Handle, index: usize) -> Result<Flow, LispError> {
    let (kind, mut tags) = list_to_groups(list)?;
    if !kind.eq_ignore_ascii_case("ATTRIB") {
        return Ok(Flow::Value(Value::Nil));
    }
    convert_angles(&kind, &mut tags, f64::to_degrees);
    let Ok(d) = ctx.s.doc() else { return Ok(Flow::Value(Value::Nil)) };
    let Some(layer) = d.entity(parent).map(|e| e.common.layer.clone()) else { return Ok(Flow::Value(Value::Nil)) };
    let new = (codec()?.attrib)(&tags, &layer);
    let d = ctx.s.doc_mut().map_err(|e| LispError::new(e.to_string()))?;
    let mut done = false;
    let _ = d.modify_entity(parent, |e| {
        if let cadcraft_doc::EntityKind::Insert(ins) = &mut e.kind
            && let Some(a) = ins.attribs.get_mut(index)
        {
            let field = if a.text.value == new.text.value { a.field.take() } else { None };
            *a = cadcraft_doc::Attrib { constant: a.constant, prompt: std::mem::take(&mut a.prompt), field, ..new };
            done = true;
        }
    });
    if done {
        ctx.s.touch();
    }
    Ok(Flow::Value(if done { list.clone() } else { Value::Nil }))
}

/// The entity a list describes, as the reader makes it; a missing layer (8) is the current one.
///
/// `keep`: the extended data the object had (entmod): an application the list doesn't name keeps
/// its data, as in AutoCAD.
fn entity_from_list(ctx: &Ctx<'_>, list: &Value, keep: &[Tag]) -> Result<(String, cadcraft_doc::Common, cadcraft_doc::EntityKind), LispError> {
    let (kind, mut tags) = list_to_groups(list)?;
    let named = xdata_apps(&tags);
    let mut i = 0;
    while i < keep.len() {
        let end = keep[i + 1..].iter().position(|t| t.code == 1001).map_or(keep.len(), |j| i + 1 + j);
        if keep[i].code == 1001 && !named.contains(&keep[i].str().to_uppercase()) {
            tags.extend_from_slice(&keep[i..end]);
        }
        i = end;
    }
    convert_angles(&kind, &mut tags, f64::to_degrees);
    if !tags.iter().any(|t| t.code == 8) {
        let layer = crate::sysvars::get(ctx.s, "CLAYER").and_then(|v| v.as_str().map(str::to_string)).unwrap_or_else(|| "0".into());
        tags.insert(0, Tag::s(8, layer));
    }
    match (codec()?.entity)(&kind, &tags) {
        // A type the reader only carries through (an unknown or invalid name) isn't made.
        Some((_, cadcraft_doc::EntityKind::Unknown(_))) | None => Err(LispError::new(format!("bad DXF group: {kind} can't be made from this list"))),
        // A block reference to a block the drawing doesn't have isn't made (AutoCAD: nil).
        Some((_, cadcraft_doc::EntityKind::Insert(ins))) if ctx.s.doc().is_ok_and(|d| d.block(&ins.block).is_none()) => {
            Err(LispError::new(format!("bad DXF group: (2 . \"{}\")", ins.block)))
        }
        Some((common, k)) => Ok((kind, common, k)),
    }
}

/// Entity writes made from LISP are content edits, so the edit policy applies to them as to commands.
fn gate(ctx: &Ctx<'_>) -> Result<(), LispError> {
    ctx.s.check_edit().map_err(|e| LispError::new(e.to_string()))
}

/// Add the object an entity list describes; its handle, or `None` when the list doesn't make one.
fn make_entity(ctx: &mut Ctx<'_>, a: &[Value]) -> Result<Option<cadcraft_doc::Handle>, LispError> {
    arity(a, 0, 1)?;
    gate(ctx)?;
    let Some(list) = a.first().filter(|v| !v.is_nil()) else { return Ok(None) };
    let Ok((_, common, kind)) = entity_from_list(ctx, list, &[]) else { return Ok(None) };
    let space = ctx.s.space();
    let Ok(d) = ctx.s.doc_mut() else { return Ok(None) };
    // A layer entmake names that doesn't exist yet is created.
    d.ensure_layer(&common.layer);
    let h = d.add(&space, common, kind).ok();
    if h.is_some() {
        ctx.s.touch();
    }
    Ok(h)
}

/// `(entmake list)`: the list, or nil.
pub fn entmake(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    let made = make_entity(ctx, &a)?.is_some();
    Ok(Flow::Value(if made { a[0].clone() } else { Value::Nil }))
}

/// `(entmakex list)`: as `entmake`, returning the new object's name.
pub fn entmakex(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    Ok(Flow::Value(make_entity(ctx, &a)?.map_or(Value::Nil, Value::Ename)))
}

pub fn entmod(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 1, 1)?;
    gate(ctx)?;
    let list = &a[0];
    let Some(Value::Ename(h)) = list.iter().find(|v| v.car().as_number() == Some(-1.0)).map(|v| v.cdr()) else {
        return Err(LispError::bad_arg("lentityp", &Value::Nil));
    };
    if let Some((parent, at)) = sub_of(h) {
        return match at {
            Some(i) => entmod_attrib(ctx, list, parent, i),
            None => Ok(Flow::Value(Value::Nil)),
        };
    }
    let Some(old) = ctx.s.doc().ok().and_then(|d| d.entity(h)).cloned() else { return Ok(Flow::Value(Value::Nil)) };
    let keep = match ctx.s.doc() {
        Ok(d) => {
            let (_, mut tags) = (codec()?.groups)(d, &old);
            split_xdata(&mut tags)
        }
        Err(_) => Vec::new(),
    };
    let (kind_name, common, mut kind) = match entity_from_list(ctx, list, &keep) {
        Ok(x) => x,
        Err(_) => return Ok(Flow::Value(Value::Nil)),
    };
    // An INSERT's list doesn't hold its attributes (they are entities after it): they stay as
    // they were, where they were (AutoCAD).
    if let (cadcraft_doc::EntityKind::Insert(new), cadcraft_doc::EntityKind::Insert(was)) = (&mut kind, &old.kind)
        && new.attribs.is_empty()
    {
        new.attribs = was.attribs.clone();
    }
    // entmod changes an entity, never its type.
    if !kind_name.eq_ignore_ascii_case(old.kind.dxf_name()) {
        return Ok(Flow::Value(Value::Nil));
    }
    let Ok(d) = ctx.s.doc_mut() else { return Ok(Flow::Value(Value::Nil)) };
    d.ensure_layer(&common.layer);
    let ok = d
        .modify_entity(h, |e| {
            e.common = common;
            e.kind = kind;
        })
        .is_ok();
    if ok {
        ctx.s.touch();
    }
    Ok(Flow::Value(if ok { list.clone() } else { Value::Nil }))
}

/// `(entupd ename)`: redraw an entity (the canvas redraws on its own).
pub fn entupd(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 1, 1)?;
    let h = ename(&a[0])?;
    ctx.s.touch();
    let exists = |d: &cadcraft_doc::Drawing| match sub_of(h) {
        Some((parent, _)) => attrib_count(d, parent) > 0,
        None => d.entity(h).is_some(),
    };
    Ok(Flow::Value(if ctx.s.doc().is_ok_and(exists) { Value::Ename(h) } else { Value::Nil }))
}

/// `(entdel ename)`: delete an entity, or bring back one this routine's drawing deleted.
pub fn entdel(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 1, 1)?;
    gate(ctx)?;
    let h = ename(&a[0])?;
    let Ok(d) = ctx.s.doc_mut() else { return Ok(Flow::Value(Value::Nil)) };
    if let Some(space) = d.space_of(h) {
        if let Some(e) = d.remove_entity(h) {
            ctx.env.deleted.insert(h, (space, e));
            ctx.s.touch();
            return Ok(Flow::Value(Value::Ename(h)));
        }
        return Ok(Flow::Value(Value::Nil));
    }
    match ctx.env.deleted.remove(&h) {
        Some((space, e)) => {
            let restored = d.space_mut(&space).map(|store| store.push(Entity::clone(&e))).is_some();
            ctx.s.touch();
            Ok(Flow::Value(if restored { Value::Ename(h) } else { Value::Nil }))
        }
        None => Ok(Flow::Value(Value::Nil)),
    }
}

/// Every entity's handle in creation order (model space and layouts), cached per drawing.
fn handles_in_order(ctx: &mut Ctx<'_>) -> Arc<Vec<Handle>> {
    let Ok(st) = ctx.s.state() else { return Arc::default() };
    let key = Arc::as_ptr(&st.doc) as usize;
    if let Some((k, v)) = &ctx.env.order
        && *k == key
    {
        return v.clone();
    }
    let d = &st.doc;
    let mut v: Vec<Handle> = d.model.handles();
    for l in &d.layouts {
        v.extend(l.entities.handles());
    }
    v.sort_unstable();
    let v = Arc::new(v);
    ctx.env.order = Some((key, v.clone()));
    v
}

pub fn entlast(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 0, 0)?;
    Ok(Flow::Value(handles_in_order(ctx).last().map(|h| Value::Ename(*h)).unwrap_or_default()))
}

pub fn entnext(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 0, 1)?;
    let order = handles_in_order(ctx);
    let next = match a.first() {
        None | Some(Value::Nil) => order.first().copied(),
        Some(v) => {
            let h = ename(v)?;
            let after = |h: Handle| order.get(order.partition_point(|x| *x <= h)).copied();
            let Ok(d) = ctx.s.doc() else { return Ok(Flow::Value(Value::Nil)) };
            // A block reference with attributes is followed by them and its SEQEND.
            match sub_of(h) {
                Some((parent, Some(i))) => {
                    let n = attrib_count(d, parent);
                    (i < n).then(|| sub_name(parent, if i + 1 < n { i as u64 + 2 } else { SEQEND_AT }))
                }
                Some((parent, None)) => after(parent),
                None if attrib_count(d, h) > 0 => Some(sub_name(h, 1)),
                None => after(h),
            }
        }
    };
    Ok(Flow::Value(next.map(Value::Ename).unwrap_or_default()))
}

pub fn handent(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 1, 1)?;
    let s = string(&a[0])?;
    let h = Handle::parse_hex(&s).filter(|h| ctx.s.doc().is_ok_and(|d| d.entity(*h).is_some()));
    Ok(Flow::Value(h.map(Value::Ename).unwrap_or_default()))
}

// ---------------- selection sets ----------------

/// `(ssget [mode] [pt1 [pt2]] [filter])`. Modes: "X" every entity, "L" the last, "P" the
/// previous selection, "I" the implied (pickfirst) one, "W"/"C" window and crossing with two
/// points, "F" fence, "WP"/"CP" polygons with a point list. With no mode the pickfirst
/// selection, or the user selects objects. The filter is a list of DXF groups (`-4` operators,
/// wildcards). nil when nothing matches.
pub fn ssget(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    let mut args = a.into_iter().peekable();
    let mode = match args.peek() {
        Some(Value::Str(s)) => {
            let m = s.trim_start_matches(['_', '+', '.', ':']).to_ascii_uppercase();
            args.next();
            Some(m)
        }
        _ => None,
    };
    let rest: Vec<Value> = args.collect();
    // A trailing list of dotted pairs is the filter.
    let (pts, filter) = match rest.last() {
        Some(f @ Value::Cons(_)) if f.car().car().as_number().is_some() && f.car().as_point().is_none() => {
            (rest[..rest.len() - 1].to_vec(), Some(f.clone()))
        }
        _ => (rest, None),
    };
    let point = |i: usize| -> Result<Vec2, LispError> {
        let v = pts.get(i).ok_or_else(|| args_err(true))?;
        let p = v.as_point().ok_or_else(|| LispError::bad_arg("2D/3D point", v))?;
        Ok(Vec2::new(p[0], p[1]))
    };
    let s = &mut *ctx.s;
    let all = |s: &Session, all_spaces: bool| -> Vec<Handle> {
        let Ok(d) = s.doc() else { return Vec::new() };
        if all_spaces {
            let mut v = d.model.handles();
            for l in &d.layouts {
                v.extend(l.entities.handles());
            }
            v
        } else {
            d.space(&s.state().map(|st| st.edit_space()).unwrap_or(Space::Model)).map(|st| st.handles()).unwrap_or_default()
        }
    };
    let space = s.state().map(|st| st.edit_space()).unwrap_or(Space::Model);
    // "X" and "A" list the newest object first, as AutoCAD does.
    let newest_first = |mut v: Vec<Handle>| {
        v.sort_unstable_by(|a, b| b.cmp(a));
        v
    };
    let mut found: Vec<Handle> = match mode.as_deref() {
        Some("X") => newest_first(all(s, true)),
        // All: what ALL at "Select objects" takes (this space, on layers that are on and thawed).
        Some("A") => {
            let Ok(d) = s.doc() else { return Ok(Flow::Value(Value::Nil)) };
            newest_first(d.space(&space).map(|st| st.iter().filter(|e| d.is_visible(e)).map(|e| e.handle).collect()).unwrap_or_default())
        }
        Some("L") => {
            let order = handles_in_order(ctx);
            order.last().copied().into_iter().collect()
        }
        Some("P") => ctx.s.state().map(|st| st.previous_selection.clone()).unwrap_or_default(),
        // What the SELECT of an interactive `ssget` collected: as in AutoCAD, the objects are
        // not left selected.
        Some(SELECTED) => {
            ctx.s.set_selection(Vec::new());
            let got = ctx.s.state().map(|st| st.previous_selection.clone()).unwrap_or_default();
            if let Some(before) = ctx.s.lisp.ssget_previous.take()
                && got.is_empty()
                && let Ok(st) = ctx.s.state_mut()
            {
                st.previous_selection = before;
            }
            got
        }
        Some("I") => ctx.s.selection(),
        Some("W") | Some("C") => {
            let (p1, p2) = (point(0)?, point(1)?);
            let bx = cadcraft_geom::Bounds2::from_points([p1, p2]);
            let crossing = mode.as_deref() == Some("C");
            let Ok(d) = ctx.s.doc() else { return Ok(Flow::Value(Value::Nil)) };
            let hs = crate::select::select_window(d, &space, bx, crossing);
            if crossing {
                remember_crossing(ctx.s, &hs, vec![bx.min, Vec2::new(bx.max.x, bx.min.y), bx.max, Vec2::new(bx.min.x, bx.max.y)]);
            }
            hs
        }
        Some("F") | Some("WP") | Some("CP") => {
            let poly: Vec<Vec2> =
                pts.first().map(|l| l.iter().filter_map(|p| p.as_point().map(|q| Vec2::new(q[0], q[1]))).collect()).unwrap_or_default();
            let s = &*ctx.s;
            let Ok(d) = s.doc() else { return Ok(Flow::Value(Value::Nil)) };
            match mode.as_deref() {
                Some("F") => crate::select::select_fence(d, &space, &poly),
                m => {
                    let hs = crate::select::select_polygon(d, &space, &poly, m == Some("CP"));
                    if m == Some("CP") {
                        remember_crossing(ctx.s, &hs, poly);
                    }
                    hs
                }
            }
        }
        Some(":S") | None => {
            let implied = ctx.s.selection();
            if !implied.is_empty() {
                implied
            } else if pts.is_empty() {
                // The user selects objects; the result arrives when SELECT ends.
                return Ok(Flow::Value(Value::Nil)).and_then(|_| interactive_ssget(ctx, filter));
            } else {
                // A point: the object there.
                let p = point(0)?;
                let s = &*ctx.s;
                let ap = s.settings.pickbox.max(1.0) * s.pixel_size();
                let Ok(d) = s.doc() else { return Ok(Flow::Value(Value::Nil)) };
                crate::select::pick(d, &space, p, ap).into_iter().collect()
            }
        }
        Some(m) => return Err(LispError::new(format!("bad argument value: ssget mode {m}"))),
    };
    if let Some(f) = &filter {
        let d = ctx.s.doc().map_err(|e| LispError::new(e.to_string()))?;
        let f = parse_filter(f)?;
        found.retain(|h| d.entity(*h).is_some_and(|e| matches_filter(d, e, &f)));
    }
    if found.is_empty() {
        return Ok(Flow::Value(Value::Nil));
    }
    Ok(Flow::Value(new_pickset(ctx, found)))
}

/// A crossing selection `ssget` made: a STRETCH given it stretches with its window (AutoCAD).
fn remember_crossing(s: &mut Session, hs: &[Handle], outline: Vec<Vec2>) {
    let mut set = hs.to_vec();
    set.sort_unstable();
    s.lisp_crossing = Some((set, outline));
}

/// The internal `ssget` mode that takes what SELECT collected.
const SELECTED: &str = "P%SELECTED";

/// `ssget` asking the user: the SELECT command collects the objects.
fn interactive_ssget(ctx: &mut Ctx<'_>, filter: Option<Value>) -> Result<Flow, LispError> {
    // Inside a command a routine left running (`(command "change")` then `(ssget)`), the
    // selection runs within it, as a transparent command does, and the command carries on after.
    if ctx.s.running.is_some() {
        if ctx.s.suspended.is_some() {
            return Ok(Flow::Value(Value::Nil));
        }
        ctx.s.suspended = ctx.s.running.take();
    }
    let before = ctx.s.state_mut().map(|st| std::mem::take(&mut st.previous_selection)).unwrap_or_default();
    if let Err(e) = ctx.s.start("select") {
        if ctx.s.running.is_none() {
            ctx.s.running = ctx.s.suspended.take();
        }
        if let Ok(st) = ctx.s.state_mut() {
            st.previous_selection = before;
        }
        return Err(LispError::new(e.to_string()));
    }
    ctx.s.lisp.ssget_previous = Some(before);
    let f = super::eval::lookup(ctx.env, &super::value::Sym::new("SSGET"));
    // When SELECT ends, its objects are the previous selection.
    let mut args = vec![Value::str(SELECTED)];
    args.extend(filter);
    Ok(Flow::WaitThen(Need::Select, f, args))
}

/// A parsed `ssget` filter.
enum Filter {
    /// One group to test, with the relational operator of a preceding `(-4 . "op")`.
    Group {
        code: i32,
        value: Value,
        op: String,
    },
    And(Vec<Filter>),
    Or(Vec<Filter>),
    Xor(Vec<Filter>),
    Not(Box<Filter>),
}

fn parse_filter(list: &Value) -> Result<Filter, LispError> {
    let items = list.to_vec();
    let mut i = 0;
    let mut out = Vec::new();
    while i < items.len() {
        out.push(parse_filter_item(&items, &mut i, 0)?);
    }
    Ok(Filter::And(out))
}

fn parse_filter_item(items: &[Value], i: &mut usize, depth: usize) -> Result<Filter, LispError> {
    if depth > 64 {
        return Err(LispError::new("bad ssget filter: nested too deeply"));
    }
    let Some(item) = items.get(*i) else { return Err(LispError::new("bad ssget filter")) };
    *i += 1;
    let code = item.car().as_number().map(|c| c as i32).ok_or_else(|| LispError::bad_arg("ssget filter", item))?;
    let value = item.cdr();
    if code != -4 {
        return Ok(Filter::Group { code, value, op: "=".into() });
    }
    let op = match &value {
        Value::Str(s) => s.to_ascii_uppercase(),
        other => return Err(LispError::bad_arg("stringp", other)),
    };
    let group = |items: &[Value], i: &mut usize, depth: usize, end: &str| -> Result<Vec<Filter>, LispError> {
        let mut v = Vec::new();
        loop {
            let Some(next) = items.get(*i) else { return Err(LispError::new(format!("bad ssget filter: no {end}"))) };
            if next.car().as_number() == Some(-4.0) && matches!(next.cdr(), Value::Str(ref s) if s.eq_ignore_ascii_case(end)) {
                *i += 1;
                return Ok(v);
            }
            v.push(parse_filter_item(items, i, depth + 1)?);
        }
    };
    Ok(match op.as_str() {
        "<AND" => Filter::And(group(items, i, depth, "AND>")?),
        "<OR" => Filter::Or(group(items, i, depth, "OR>")?),
        "<XOR" => Filter::Xor(group(items, i, depth, "XOR>")?),
        "<NOT" => {
            let mut v = group(items, i, depth, "NOT>")?;
            Filter::Not(Box::new(if v.len() == 1 { v.remove(0) } else { Filter::And(v) }))
        }
        _ => {
            // A relational operator applies to the next group.
            let Some(next) = items.get(*i) else { return Err(LispError::new("bad ssget filter")) };
            *i += 1;
            let code = next.car().as_number().map(|c| c as i32).ok_or_else(|| LispError::bad_arg("ssget filter", next))?;
            Filter::Group { code, value: next.cdr(), op }
        }
    })
}

fn matches_filter(d: &cadcraft_doc::Drawing, e: &Entity, f: &Filter) -> bool {
    let groups = || match crate::cmd::file::entity_codec() {
        Some(c) => {
            let (kind, mut tags) = (c.groups)(d, e);
            convert_angles(&kind, &mut tags, f64::to_radians);
            let mut l = vec![Value::cons(Value::Int(0), Value::str(&kind))];
            l.extend(groups_to_list(&tags));
            l
        }
        None => vec![Value::cons(Value::Int(0), Value::str(e.kind.dxf_name())), Value::cons(Value::Int(8), Value::str(&e.common.layer))],
    };
    let groups = groups();
    eval_filter(&groups, f)
}

fn eval_filter(groups: &[Value], f: &Filter) -> bool {
    match f {
        Filter::And(v) => v.iter().all(|x| eval_filter(groups, x)),
        Filter::Or(v) => v.iter().any(|x| eval_filter(groups, x)),
        Filter::Xor(v) => v.iter().filter(|x| eval_filter(groups, x)).count() == 1,
        Filter::Not(x) => !eval_filter(groups, x),
        Filter::Group { code, value, op } => {
            let found: Vec<Value> = groups.iter().filter(|g| g.car().as_number() == Some(f64::from(*code))).map(Value::cdr).collect();
            if found.is_empty() {
                // A group the entity doesn't have: layer 0 / colour BYLAYER defaults count.
                return match (code, value) {
                    (62, Value::Int(256)) => op == "=",
                    _ => false,
                };
            }
            found.iter().any(|have| group_matches(have, value, op))
        }
    }
}

fn group_matches(have: &Value, want: &Value, op: &str) -> bool {
    if op == "*" {
        return true;
    }
    match (have, want) {
        (Value::Str(h), Value::Str(w)) => {
            // Strings match as wildcards, case-insensitively (type and layer names).
            let hit = super::builtins::wild_match(&h.to_uppercase(), &w.to_uppercase());
            if op == "!=" || op == "/=" || op == "<>" { !hit } else { hit }
        }
        _ => {
            if let (Some(h), Some(w)) = (have.as_number(), want.as_number()) {
                return compare(h, w, op);
            }
            if let (Some(h), Some(w)) = (have.as_point(), want.as_point()) {
                // Points: an operator per coordinate ("<,>,*") or one for all.
                let ops: Vec<&str> = op.split(',').map(str::trim).collect();
                return (0..3).all(|i| compare(h[i], w[i], ops.get(i).or(ops.first()).copied().unwrap_or("=")));
            }
            super::value::equal(have, want, 0.0)
        }
    }
}

fn compare(h: f64, w: f64, op: &str) -> bool {
    match op {
        "=" => h == w,
        "!=" | "/=" | "<>" => h != w,
        "<" => h < w,
        "<=" => h <= w,
        ">" => h > w,
        ">=" => h >= w,
        "&" => (h as i64) & (w as i64) != 0,
        "&=" => (h as i64) & (w as i64) == (w as i64),
        "*" => true,
        _ => h == w,
    }
}

pub fn ssadd(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 0, 2)?;
    match (a.first(), a.get(1)) {
        (None, _) => Ok(Flow::Value(new_pickset(ctx, Vec::new()))),
        (Some(e), None) => {
            let h = ename(e)?;
            Ok(Flow::Value(new_pickset(ctx, vec![h])))
        }
        (Some(e), Some(ss)) => {
            let h = ename(e)?;
            let p = pickset(ss)?;
            if let Ok(mut v) = p.items.lock()
                && !v.contains(&h)
            {
                v.push(h);
            }
            Ok(Flow::Value(ss.clone()))
        }
    }
}

pub fn ssdel(_ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 2, 2)?;
    let h = ename(&a[0])?;
    let p = pickset(&a[1])?;
    let removed = p.items.lock().map(|mut v| {
        let n = v.len();
        v.retain(|x| *x != h);
        n != v.len()
    });
    Ok(Flow::Value(if removed.unwrap_or(false) { a[1].clone() } else { Value::Nil }))
}

pub fn sslength(_ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 1, 1)?;
    Ok(Flow::Value(Value::Int(i32::try_from(items(&pickset(&a[0])?).len()).unwrap_or(i32::MAX))))
}

pub fn ssname(_ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 2, 2)?;
    let p = pickset(&a[0])?;
    let i = a[1].as_number().ok_or_else(|| LispError::bad_arg("numberp", &a[1]))?;
    if i < 0.0 {
        return Ok(Flow::Value(Value::Nil));
    }
    Ok(Flow::Value(items(&p).get(i as usize).map(|h| Value::Ename(*h)).unwrap_or_default()))
}

pub fn ssmemb(_ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 2, 2)?;
    let h = ename(&a[0])?;
    Ok(Flow::Value(if items(&pickset(&a[1])?).contains(&h) { Value::Ename(h) } else { Value::Nil }))
}

pub fn sssetfirst(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 1, 2)?;
    let sel = match a.get(1) {
        Some(Value::PickSet(p)) => items(p),
        _ => Vec::new(),
    };
    ctx.s.set_selection(sel);
    Ok(Flow::Value(Value::list(a)))
}

pub fn ssgetfirst(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 0, 0)?;
    let sel = ctx.s.selection();
    let ss = if sel.is_empty() { Value::Nil } else { new_pickset(ctx, sel) };
    Ok(Flow::Value(Value::list(vec![Value::Nil, ss])))
}

// ---------------- symbol tables ----------------

fn color_index(c: cadcraft_color::Color) -> i32 {
    match c {
        cadcraft_color::Color::Index(i) => i32::from(i),
        cadcraft_color::Color::ByBlock => 0,
        cadcraft_color::Color::ByLayer => 256,
        cadcraft_color::Color::True(_) => 7,
    }
}

/// The records of a symbol table, as `tblsearch` lists them.
fn table_records(d: &cadcraft_doc::Drawing, table: &str) -> Vec<Value> {
    let pair = |c: i32, v: Value| Value::cons(Value::Int(c), v);
    match table {
        "LAYER" => d
            .layers
            .iter()
            .map(|l| {
                let flags = i32::from(l.frozen) | (i32::from(l.locked) << 2);
                let color = color_index(l.color);
                Value::list(vec![
                    pair(0, Value::str("LAYER")),
                    pair(2, Value::str(&l.name)),
                    pair(70, Value::Int(flags)),
                    pair(62, Value::Int(if l.on { color } else { -color })),
                    pair(6, Value::str(&l.linetype)),
                ])
            })
            .collect(),
        "LTYPE" => d
            .linetypes
            .iter()
            .map(|l| {
                Value::list(vec![
                    pair(0, Value::str("LTYPE")),
                    pair(2, Value::str(&l.name)),
                    pair(70, Value::Int(0)),
                    pair(3, Value::str(&l.description)),
                ])
            })
            .collect(),
        "STYLE" => d
            .text_styles
            .iter()
            .map(|s| {
                Value::list(vec![
                    pair(0, Value::str("STYLE")),
                    pair(2, Value::str(&s.name)),
                    pair(70, Value::Int(0)),
                    pair(40, Value::Real(s.height)),
                    pair(41, Value::Real(s.width_factor)),
                    pair(3, Value::str(&s.font)),
                ])
            })
            .collect(),
        "BLOCK" => d
            .blocks
            .values()
            .map(|b| {
                Value::list(vec![
                    pair(0, Value::str("BLOCK")),
                    pair(2, Value::str(&b.name)),
                    pair(70, Value::Int(0)),
                    Value::list(vec![Value::Int(10), Value::Real(b.base.x), Value::Real(b.base.y), Value::Real(b.base.z)]),
                ])
            })
            .collect(),
        "DIMSTYLE" => d
            .dim_styles
            .iter()
            .map(|s| Value::list(vec![pair(0, Value::str("DIMSTYLE")), pair(2, Value::str(&s.name)), pair(70, Value::Int(0))]))
            .collect(),
        "APPID" => vec![Value::list(vec![pair(0, Value::str("APPID")), pair(2, Value::str("ACAD")), pair(70, Value::Int(0))])],
        _ => Vec::new(),
    }
}

fn record_name(r: &Value) -> String {
    r.iter().find(|p| p.car().as_number() == Some(2.0)).map(|p| to_text(&p.cdr(), false)).unwrap_or_default()
}

pub fn tblsearch(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 2, 3)?;
    let table = string(&a[0])?.to_ascii_uppercase();
    let name = string(&a[1])?;
    let Ok(d) = ctx.s.doc() else { return Ok(Flow::Value(Value::Nil)) };
    let records = table_records(d, &table);
    let found = records.iter().position(|r| record_name(r).eq_ignore_ascii_case(&name));
    if let Some(i) = found
        && a.get(2).is_some_and(|v| !v.is_nil())
    {
        ctx.env.tblnext.insert(table.clone(), i + 1);
    }
    Ok(Flow::Value(found.and_then(|i| records.get(i).cloned()).unwrap_or_default()))
}

pub fn tblnext(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 1, 2)?;
    let table = string(&a[0])?.to_ascii_uppercase();
    let rewind = a.get(1).is_some_and(|v| !v.is_nil());
    let Ok(d) = ctx.s.doc() else { return Ok(Flow::Value(Value::Nil)) };
    let records = table_records(d, &table);
    let i = if rewind { 0 } else { ctx.env.tblnext.get(&table).copied().unwrap_or(0) };
    ctx.env.tblnext.insert(table, i + 1);
    Ok(Flow::Value(records.get(i).cloned().unwrap_or_default()))
}

// ---------------- units ----------------

fn int_var(s: &Session, name: &str, default: i64) -> i64 {
    crate::sysvars::get(s, name).and_then(|v| v.as_i64()).unwrap_or(default)
}

/// `(rtos number [mode [precision]])`: as LUNITS/LUPREC by default; decimal results honour
/// DIMZIN's zero suppression (4 leading, 8 trailing).
pub fn rtos(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 1, 3)?;
    let v = a[0].as_number().ok_or_else(|| LispError::bad_arg("numberp", &a[0]))?;
    let mode = match a.get(1) {
        Some(Value::Int(m)) => i64::from(*m),
        _ => int_var(ctx.s, "LUNITS", 2),
    };
    let prec = match a.get(2) {
        Some(Value::Int(p)) => i64::from(*p),
        _ => int_var(ctx.s, "LUPREC", 4),
    };
    if !(1..=5).contains(&mode) {
        return Err(LispError::new(format!("bad argument value: rtos mode {mode}")));
    }
    let text = if mode == 2 {
        let dimzin = int_var(ctx.s, "DIMZIN", 0);
        decimal(v, prec.clamp(0, 8) as usize, dimzin)
    } else {
        crate::units::format_distance(v, mode, prec)
    };
    Ok(Flow::Value(Value::str(&text)))
}

fn decimal(v: f64, prec: usize, dimzin: i64) -> String {
    let mut s = format!("{v:.prec$}");
    if s.starts_with("-0") && s.trim_start_matches(['-', '0', '.']).is_empty() {
        s = s.trim_start_matches('-').to_string();
    }
    if dimzin & 8 != 0 && s.contains('.') {
        s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    if dimzin & 4 != 0 {
        if let Some(r) = s.strip_prefix("0.") {
            s = format!(".{r}");
        } else if let Some(r) = s.strip_prefix("-0.") {
            s = format!("-.{r}");
        }
    }
    s
}

pub fn angtos(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 1, 3)?;
    let v = a[0].as_number().ok_or_else(|| LispError::bad_arg("numberp", &a[0]))?;
    let mode = match a.get(1) {
        Some(Value::Int(m)) => i64::from(*m),
        _ => int_var(ctx.s, "AUNITS", 0),
    };
    let prec = match a.get(2) {
        Some(Value::Int(p)) => i64::from(*p),
        _ => int_var(ctx.s, "AUPREC", 0),
    };
    Ok(Flow::Value(Value::str(&crate::units::format_angle(v, mode, prec))))
}

pub fn distof(_ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 1, 2)?;
    let s = string(&a[0])?;
    Ok(Flow::Value(crate::units::parse_distance(&s).map(Value::Real).unwrap_or_default()))
}

pub fn angtof(ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 1, 2)?;
    let s = string(&a[0])?;
    Ok(Flow::Value(ctx.s.angle_settings().direction(&s).map(Value::Real).unwrap_or_default()))
}

/// `(trans pt from to [disp])`: points are in the world system throughout (no UCS yet).
pub fn trans(_ctx: &mut Ctx<'_>, a: Vec<Value>) -> Result<Flow, LispError> {
    arity(&a, 3, 4)?;
    let p = a[0].as_point().ok_or_else(|| LispError::bad_arg("2D/3D point", &a[0]))?;
    Ok(Flow::Value(Value::point(&p)))
}

/// What `(load name)` reads: a file loaded through APPLOAD (the web), or one on disk, with
/// `.lsp` added when the name has no extension.
pub fn load_source(s: &Session, name: &str) -> Option<String> {
    if crate::remote::remote_input() {
        return None;
    }
    if let Some(t) = s.lisp_file(name) {
        return Some(t);
    }
    // Without an extension AutoCAD tries .vlx, .fas, then .lsp.
    let candidates = if std::path::Path::new(name).extension().is_none() {
        vec![format!("{name}.vlx"), format!("{name}.fas"), format!("{name}.lsp"), name.to_string()]
    } else {
        vec![name.to_string()]
    };
    // As given, then in the folders of the files loaded, the support folder, the drawing's folder.
    s.lisp_find(&candidates).and_then(|p| super::builtins::read_source_file(&p.to_string_lossy()))
}
