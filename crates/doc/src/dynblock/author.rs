//! Making dynamic blocks in the Block Editor (UbotCAD V5.8.1 #21): parameters, actions and
//! visibility states are written as the objects AutoCAD keeps them in — an evaluation graph in the
//! `ACAD_ENHANCEDBLOCK` dictionary of the block's BLOCK_RECORD, each parameter with its grips —
//! so [`super::dynamic_block`] reads them like a dynamic block made in AutoCAD, and references to
//! the block get its grips and custom properties. Points are in block coordinates.

use std::collections::HashSet;

use cadcraft_geom::{Bounds2, Vec2};

use super::{ParameterKind, ValueSet, VisibilityState, dynamic_block};
use crate::foreign::ForeignObject;
use crate::{Drawing, Entity, EntityKind, Handle, RawTag};

/// The dictionary entry naming a block's evaluation graph.
const ENHANCED: &str = "ACAD_ENHANCEDBLOCK";

/// A parameter to add.
#[derive(Clone, Debug, PartialEq)]
pub enum NewParameter {
    /// A distance between two points; its value set limits the values references may take.
    Linear { base: Vec2, end: Vec2, label: String, values: ValueSet },
    /// A position.
    Point { at: Vec2, label: String },
    /// Named sets of visible objects; it starts with one state showing everything.
    Visibility { at: Vec2, label: String },
    /// A reflection line (base to end) with two states, not flipped and flipped.
    Flip { base: Vec2, end: Vec2, label: String },
}

/// An action to add, following parameter `parameter` (its graph id): at its base point when
/// `base_point`, else at its end point (a point parameter has only its position).
#[derive(Clone, Debug, PartialEq)]
pub enum NewAction {
    /// Moves the parts of `objects` inside `frame`: the listed vertices of a line or polyline,
    /// else the whole object (see [`stretch_part`]).
    Stretch { parameter: i32, base_point: bool, frame: Vec<Vec2>, objects: Vec<(Handle, Option<Vec<i32>>)>, at: Vec2 },
    /// Moves `objects`.
    Move { parameter: i32, base_point: bool, objects: Vec<Handle>, at: Vec2 },
    /// Turns `objects` over about flip parameter `parameter`'s line when its state changes.
    Flip { parameter: i32, objects: Vec<Handle>, at: Vec2 },
}

fn tag(code: i32, value: impl Into<String>) -> RawTag {
    RawTag { code, value: value.into() }
}

fn num(v: f64) -> String {
    if v.is_finite() { format!("{v}") } else { "0".into() }
}

fn point(out: &mut Vec<RawTag>, x: i32, p: Vec2) {
    out.extend([tag(x, num(p.x)), tag(x + 10, num(p.y)), tag(x + 20, "0")]);
}

fn record_key(block: &str) -> (String, String) {
    ("BLOCK_RECORD".to_string(), block.trim().to_ascii_uppercase())
}

fn object(d: &Drawing, h: Handle) -> Option<&ForeignObject> {
    d.foreign.objects.iter().find(|o| o.handle == h)
}

fn object_mut(d: &mut Drawing, h: Handle) -> Option<&mut ForeignObject> {
    std::sync::Arc::make_mut(&mut d.foreign).objects.iter_mut().find(|o| o.handle == h)
}

/// The object entry `key` of dictionary `dict` names.
fn entry(d: &Drawing, dict: Handle, key: &str) -> Option<Handle> {
    let o = object(d, dict)?;
    let mut tags = o.tags.iter();
    while let Some(t) = tags.next() {
        if t.code == 3 && t.value.eq_ignore_ascii_case(key) {
            return tags.next().filter(|t| t.code == 350 || t.code == 360).and_then(|t| Handle::parse_hex(&t.value));
        }
    }
    None
}

/// Block `block`'s extension dictionary and evaluation graph, when it has them.
fn graph(d: &Drawing, block: &str) -> Option<(Handle, Handle)> {
    let xdict = d.foreign.records.get(&record_key(block))?.xdict?;
    let g = entry(d, xdict, ENHANCED)?;
    object(d, g).filter(|o| o.kind.eq_ignore_ascii_case("ACAD_EVALUATION_GRAPH")).map(|_| (xdict, g))
}

/// The CLASS records AutoCAD needs to read the objects written here.
const CLASSES: &[(&str, &str)] = &[
    ("ACAD_EVALUATION_GRAPH", "AcDbEvalGraph"),
    ("BLOCKLINEARPARAMETER", "AcDbBlockLinearParameter"),
    ("BLOCKPOINTPARAMETER", "AcDbBlockPointParameter"),
    ("BLOCKVISIBILITYPARAMETER", "AcDbBlockVisibilityParameter"),
    ("BLOCKLINEARGRIP", "AcDbBlockLinearGrip"),
    ("BLOCKXYGRIP", "AcDbBlockXYGrip"),
    ("BLOCKVISIBILITYGRIP", "AcDbBlockVisibilityGrip"),
    ("BLOCKSTRETCHACTION", "AcDbBlockStretchAction"),
    ("BLOCKMOVEACTION", "AcDbBlockMoveAction"),
];

fn ensure_class(d: &mut Drawing, dxf: &str) {
    let Some((_, cpp)) = CLASSES.iter().find(|(n, _)| *n == dxf) else { return };
    let f = std::sync::Arc::make_mut(&mut d.foreign);
    if f.classes.iter().any(|c| c.iter().any(|t| t.code == 1 && t.value.eq_ignore_ascii_case(dxf))) {
        return;
    }
    f.classes.push(vec![tag(1, dxf), tag(2, *cpp), tag(3, "ObjectDBX Classes"), tag(90, "1152"), tag(91, "0"), tag(280, "0"), tag(281, "0")]);
}

/// Block `block`'s evaluation graph, made (with the extension dictionary that holds it) when the
/// block has none.
fn ensure_graph(d: &mut Drawing, block: &str) -> Handle {
    if let Some((_, g)) = graph(d, block) {
        return g;
    }
    let key = record_key(block);
    let record = d.foreign.targets.iter().find(|(_, k)| **k == key).map(|(h, _)| *h);
    let record = record.unwrap_or_else(|| {
        let h = d.new_handle();
        std::sync::Arc::make_mut(&mut d.foreign).targets.insert(h, key.clone());
        h
    });
    let g = d.new_handle();
    let xdict = d.foreign.records.get(&key).and_then(|x| x.xdict).filter(|x| object(d, *x).is_some());
    let xdict = match xdict {
        Some(x) => {
            if let Some(o) = object_mut(d, x) {
                o.tags.extend([tag(3, ENHANCED), tag(360, g.hex())]);
            }
            x
        }
        None => {
            let x = d.new_handle();
            let tags = vec![
                tag(5, x.hex()),
                tag(330, record.hex()),
                tag(100, "AcDbDictionary"),
                tag(280, "1"),
                tag(281, "1"),
                tag(3, ENHANCED),
                tag(360, g.hex()),
            ];
            let f = std::sync::Arc::make_mut(&mut d.foreign);
            f.objects.push(ForeignObject { handle: x, kind: "DICTIONARY".into(), tags });
            f.records.entry(key).or_default().xdict = Some(x);
            x
        }
    };
    let tags = vec![
        tag(5, g.hex()),
        tag(102, "{ACAD_REACTORS"),
        tag(330, xdict.hex()),
        tag(102, "}"),
        tag(330, xdict.hex()),
        tag(100, "AcDbEvalGraph"),
        tag(96, "0"),
        tag(97, "0"),
    ];
    std::sync::Arc::make_mut(&mut d.foreign).objects.push(ForeignObject { handle: g, kind: "ACAD_EVALUATION_GRAPH".into(), tags });
    ensure_class(d, "ACAD_EVALUATION_GRAPH");
    g
}

/// The graph's nodes: (graph id, object).
fn nodes(d: &Drawing, g: Handle) -> Vec<(i32, Handle)> {
    let Some(o) = object(d, g) else { return Vec::new() };
    let mut out = Vec::new();
    let mut id = None;
    for t in &o.tags {
        match t.code {
            95 => id = t.value.trim().parse().ok(),
            360 => {
                if let (Some(i), Some(h)) = (id.take(), Handle::parse_hex(&t.value)) {
                    out.push((i, h));
                }
            }
            _ => {}
        }
    }
    out
}

/// Write the graph's node list `list` (the groups before it are kept).
fn write_nodes(d: &mut Drawing, g: Handle, list: &[(i32, Handle)]) {
    let Some(o) = object_mut(d, g) else { return };
    let at = o.tags.iter().position(|t| t.code == 100 && t.value.eq_ignore_ascii_case("AcDbEvalGraph")).map_or(o.tags.len(), |i| i + 1);
    o.tags.truncate(at);
    let last = list.iter().map(|(i, _)| *i).max().unwrap_or(0);
    o.tags.extend([tag(96, last.to_string()), tag(97, last.to_string())]);
    for (k, (id, h)) in list.iter().enumerate() {
        o.tags.extend([tag(91, k.to_string()), tag(93, "32"), tag(95, id.to_string()), tag(360, h.hex())]);
        o.tags.extend((0..4).map(|_| tag(92, "-1")));
    }
}

/// The first groups of every graph member: its graph id and its name in the block editor.
fn head(h: Handle, g: Handle, node: i32, element: &str) -> Vec<RawTag> {
    vec![
        tag(5, h.hex()),
        tag(330, g.hex()),
        tag(100, "AcDbEvalExpr"),
        tag(90, node.to_string()),
        tag(98, "33"),
        tag(99, "232"),
        tag(100, "AcDbBlockElement"),
        tag(300, element),
        tag(98, "33"),
        tag(99, "232"),
        tag(1071, "0"),
    ]
}

/// Add members `(kind, handle, groups after the head, name)` to block `block`'s graph, numbered
/// from the next free graph id in order; returns their ids.
fn add_members(d: &mut Drawing, block: &str, members: Vec<(&str, Handle, String, Box<dyn FnOnce(&[i32]) -> Vec<RawTag>>)>) -> Vec<i32> {
    let g = ensure_graph(d, block);
    let mut list = nodes(d, g);
    let first = list.iter().map(|(i, _)| *i).max().unwrap_or(0) + 1;
    let ids: Vec<i32> = (0..members.len()).map(|k| first + k as i32).collect();
    for (k, (kind, h, element, body)) in members.into_iter().enumerate() {
        let mut tags = head(h, g, ids[k], &element);
        tags.extend(body(&ids));
        std::sync::Arc::make_mut(&mut d.foreign).objects.push(ForeignObject { handle: h, kind: kind.to_string(), tags });
        ensure_class(d, kind);
        list.push((ids[k], h));
    }
    write_nodes(d, g, &list);
    ids
}

/// A label no parameter of the block has yet: `stem1`, `stem2`…
pub fn free_label(d: &Drawing, block: &str, stem: &str) -> String {
    let used: HashSet<String> = dynamic_block(d, block)
        .map(|m| m.parameters.iter().filter_map(|p| p.kind.label().map(str::to_ascii_uppercase)).collect())
        .unwrap_or_default();
    (1..).map(|n| format!("{stem}{n}")).find(|l| !used.contains(&l.to_ascii_uppercase())).unwrap_or_default()
}

/// Add parameter `p` to block `block`; returns its graph id. Its grips are shown in every
/// visibility state.
pub fn add_parameter(d: &mut Drawing, block: &str, p: NewParameter) -> Result<i32, String> {
    let m = dynamic_block(d, block);
    let label = match &p {
        NewParameter::Linear { label, .. } | NewParameter::Point { label, .. } | NewParameter::Visibility { label, .. } | NewParameter::Flip { label, .. } => {
            label.trim().to_string()
        }
    };
    if label.is_empty() {
        return Err("A parameter needs a name.".into());
    }
    if m.as_ref().is_some_and(|m| m.parameters.iter().any(|q| q.kind.label().is_some_and(|l| l.eq_ignore_ascii_case(&label)))) {
        return Err(format!("The block already has a parameter named \"{label}\"."));
    }
    let visibility = m.as_ref().and_then(|m| m.parameters.iter().find(|q| matches!(q.kind, ParameterKind::Visibility { .. }))).cloned();
    let handles = [d.new_handle(), d.new_handle(), d.new_handle()];
    let (ph, g1, g2) = (handles[0], handles[1], handles[2]);
    let ids = match p {
        NewParameter::Linear { base, end, values, .. } => {
            if base.dist(end) < 1e-9 {
                return Err("The parameter's two points must differ.".into());
            }
            let u = (end - base) * (1.0 / base.dist(end));
            let lbl = label.clone();
            let grip = move |at: Vec2, dir: Vec2| {
                move |ids: &[i32]| {
                    let mut t = vec![tag(100, "AcDbBlockGrip"), tag(91, ids[0].to_string()), tag(92, ids[0].to_string())];
                    point(&mut t, 1010, at);
                    t.extend([
                        tag(280, "0"),
                        tag(93, "-1"),
                        tag(100, "AcDbBlockLinearGrip"),
                        tag(140, num(dir.x)),
                        tag(141, num(dir.y)),
                        tag(142, "0"),
                    ]);
                    t
                }
            };
            add_members(
                d,
                block,
                vec![
                    (
                        "BLOCKLINEARPARAMETER",
                        ph,
                        "Linear".into(),
                        Box::new(move |ids: &[i32]| {
                            let mut t = vec![tag(100, "AcDbBlockParameter"), tag(280, "1"), tag(281, "0"), tag(100, "AcDbBlock2PtParameter")];
                            point(&mut t, 1010, base);
                            point(&mut t, 1011, end);
                            t.extend([tag(170, "2"), tag(91, ids[1].to_string()), tag(91, ids[2].to_string())]);
                            t.extend([tag(171, "0"), tag(172, "0"), tag(173, "0"), tag(174, "0"), tag(177, "0")]);
                            t.extend([tag(100, "AcDbBlockLinearParameter"), tag(305, lbl), tag(306, ""), tag(140, "0"), tag(307, "")]);
                            value_set(&mut t, &values);
                            t
                        }),
                    ),
                    ("BLOCKLINEARGRIP", g1, "Grip".into(), Box::new(grip(base, u * -1.0))),
                    ("BLOCKLINEARGRIP", g2, "Grip".into(), Box::new(grip(end, u))),
                ],
            )
        }
        NewParameter::Flip { base, end, .. } => {
            if base.dist(end) < 1e-9 {
                return Err("The parameter's two points must differ.".into());
            }
            let lbl = label.clone();
            let dir = end - base;
            add_members(
                d,
                block,
                vec![
                    (
                        "BLOCKFLIPPARAMETER",
                        ph,
                        "Flip".into(),
                        Box::new(move |ids: &[i32]| {
                            let mut t = vec![tag(100, "AcDbBlockParameter"), tag(280, "1"), tag(281, "0"), tag(100, "AcDbBlock2PtParameter")];
                            point(&mut t, 1010, base);
                            point(&mut t, 1011, end);
                            t.extend([tag(170, "4"), tag(91, ids[1].to_string()), tag(91, "0"), tag(91, "0"), tag(91, "0")]);
                            t.extend([tag(171, "0"), tag(172, "0"), tag(173, "0"), tag(174, "0"), tag(177, "0")]);
                            t.extend([tag(100, "AcDbBlockFlipParameter"), tag(305, lbl), tag(306, ""), tag(307, "Not flipped"), tag(308, "Flipped")]);
                            point(&mut t, 1012, (base + end) * 0.5);
                            t.extend([tag(309, "UpdatedFlip"), tag(96, ids[1].to_string())]);
                            t
                        }),
                    ),
                    (
                        "BLOCKFLIPGRIP",
                        g1,
                        "Grip".into(),
                        Box::new(move |ids: &[i32]| {
                            let mut t = vec![tag(100, "AcDbBlockGrip"), tag(91, ids[0].to_string()), tag(92, ids[0].to_string())];
                            point(&mut t, 1010, base);
                            t.extend([tag(280, "0"), tag(93, "-1"), tag(100, "AcDbBlockFlipGrip"), tag(140, num(dir.x)), tag(141, num(dir.y)), tag(142, "0")]);
                            t.push(tag(93, ids[0].to_string()));
                            t
                        }),
                    ),
                ],
            )
        }
        NewParameter::Point { at, .. } => {
            let lbl = label.clone();
            add_members(
                d,
                block,
                vec![
                    (
                        "BLOCKPOINTPARAMETER",
                        ph,
                        "Point".into(),
                        Box::new(move |ids: &[i32]| {
                            let mut t = vec![tag(100, "AcDbBlockParameter"), tag(280, "1"), tag(281, "0"), tag(100, "AcDbBlock1PtParameter")];
                            point(&mut t, 1010, at);
                            t.extend([tag(93, ids[1].to_string()), tag(170, "0"), tag(171, "0")]);
                            t.extend([tag(100, "AcDbBlockPointParameter"), tag(303, lbl), tag(304, "")]);
                            point(&mut t, 1011, at);
                            t
                        }),
                    ),
                    ("BLOCKXYGRIP", g1, "Grip".into(), Box::new(move |ids: &[i32]| grip_body(ids[0], at, "AcDbBlockXYGrip"))),
                ],
            )
        }
        NewParameter::Visibility { at, .. } => {
            if visibility.is_some() {
                return Err("The block already has a visibility parameter; add states to it with BVSTATE.".into());
            }
            // One state, everything shown; the parameters and actions already there are active in it.
            let active: Vec<Handle> = m.as_ref().map(members).unwrap_or_default();
            let lbl = label.clone();
            let ids = add_members(
                d,
                block,
                vec![
                    (
                        "BLOCKVISIBILITYPARAMETER",
                        ph,
                        "Visibility".into(),
                        Box::new(move |ids: &[i32]| {
                            let mut t = vec![tag(100, "AcDbBlockParameter"), tag(280, "1"), tag(281, "0"), tag(100, "AcDbBlock1PtParameter")];
                            point(&mut t, 1010, at);
                            t.extend([tag(93, ids[1].to_string()), tag(170, "0"), tag(171, "0")]);
                            t
                        }),
                    ),
                    ("BLOCKVISIBILITYGRIP", g1, "Grip".into(), Box::new(move |ids: &[i32]| grip_body(ids[0], at, "AcDbBlockVisibilityGrip"))),
                ],
            );
            let state = VisibilityState { name: "VisibilityState0".into(), visible: Vec::new(), active };
            write_visibility(d, ph, &lbl, "", &[], &[state]);
            return Ok(ids[0]);
        }
    };
    // The new parameter and its grips are active in every visibility state.
    if let Some(v) = visibility {
        let new: Vec<Handle> = match ids.len() {
            3 => vec![ph, g1, g2],
            _ => vec![ph, g1],
        };
        activate(d, block, v.node, &new);
    }
    Ok(ids[0])
}

fn grip_body(param: i32, at: Vec2, marker: &str) -> Vec<RawTag> {
    let mut t = vec![tag(100, "AcDbBlockGrip"), tag(91, param.to_string()), tag(92, param.to_string())];
    point(&mut t, 1010, at);
    t.extend([tag(280, "0"), tag(93, "-1"), tag(100, marker)]);
    t
}

/// A value set: flags (96), minimum, maximum, increment (141–143), the listed values (175, 144).
fn value_set(t: &mut Vec<RawTag>, v: &ValueSet) {
    t.extend([tag(96, v.flags.to_string()), tag(141, num(v.minimum)), tag(142, num(v.maximum)), tag(143, num(v.increment))]);
    t.push(tag(175, v.list.len().to_string()));
    t.extend(v.list.iter().map(|x| tag(144, num(*x))));
}

/// Every parameter, action and grip object of `m`.
fn members(m: &super::DynamicBlock) -> Vec<Handle> {
    m.parameters.iter().map(|p| p.handle).chain(m.actions.iter().map(|a| a.handle)).chain(m.grip_objects.iter().map(|(_, h)| *h)).collect()
}

/// Make `new` (graph members) active in every state of visibility parameter `node`.
fn activate(d: &mut Drawing, block: &str, node: i32, new: &[Handle]) {
    let Some(m) = dynamic_block(d, block) else { return };
    let Some(p) = m.parameters.iter().find(|p| p.node == node) else { return };
    let ParameterKind::Visibility { label, description, controlled, states, .. } = &p.kind else { return };
    let states: Vec<VisibilityState> = states
        .iter()
        .map(|s| {
            let mut s = s.clone();
            for h in new {
                if !s.active.contains(h) {
                    s.active.push(*h);
                }
            }
            s
        })
        .collect();
    write_visibility(d, p.handle, label, description, controlled, &states);
}

/// Rewrite visibility parameter object `h`'s states: the groups from its
/// `AcDbBlockVisibilityParameter` marker on.
fn write_visibility(d: &mut Drawing, h: Handle, label: &str, description: &str, controlled: &[Handle], states: &[VisibilityState]) {
    let Some(o) = object_mut(d, h) else { return };
    if let Some(at) = o.tags.iter().position(|t| t.code == 100 && t.value.eq_ignore_ascii_case("AcDbBlockVisibilityParameter")) {
        o.tags.truncate(at);
    }
    let t = &mut o.tags;
    t.extend([tag(100, "AcDbBlockVisibilityParameter"), tag(281, "1"), tag(301, label), tag(302, description), tag(91, "0")]);
    t.push(tag(93, controlled.len().to_string()));
    t.extend(controlled.iter().map(|h| tag(331, h.hex())));
    t.push(tag(92, states.len().to_string()));
    for s in states {
        t.push(tag(303, s.name.clone()));
        t.push(tag(94, s.visible.len().to_string()));
        t.extend(s.visible.iter().map(|h| tag(332, h.hex())));
        t.push(tag(95, s.active.len().to_string()));
        t.extend(s.active.iter().map(|h| tag(333, h.hex())));
    }
}

/// Block `block`'s visibility parameter: (graph id, objects it controls, states).
pub fn visibility(d: &Drawing, block: &str) -> Option<(i32, Vec<Handle>, Vec<VisibilityState>)> {
    let m = dynamic_block(d, block)?;
    m.parameters.into_iter().find_map(|p| match p.kind {
        ParameterKind::Visibility { controlled, states, .. } => Some((p.node, controlled, states)),
        _ => None,
    })
}

/// Set block `block`'s visibility states: `controlled` the objects whose visibility they decide
/// (the others are always shown), `states` each with the objects it shows (and the parameters and
/// actions active in it, kept as they were for states of the same name).
pub fn set_visibility(d: &mut Drawing, block: &str, controlled: Vec<Handle>, states: Vec<VisibilityState>) -> Result<(), String> {
    let m = dynamic_block(d, block).ok_or("The block has no visibility parameter.")?;
    let p = m.parameters.iter().find(|p| matches!(p.kind, ParameterKind::Visibility { .. })).ok_or("The block has no visibility parameter.")?;
    let ParameterKind::Visibility { label, description, .. } = &p.kind else { return Err("The block has no visibility parameter.".into()) };
    if states.is_empty() {
        return Err("A visibility parameter needs at least one state.".into());
    }
    let mut seen = HashSet::new();
    for s in &states {
        if s.name.trim().is_empty() || !seen.insert(s.name.trim().to_ascii_uppercase()) {
            return Err(format!("Visibility state names must be unique and not empty (\"{}\").", s.name));
        }
    }
    write_visibility(d, p.handle, label, description, &controlled, &states);
    Ok(())
}

/// Add action `a` to block `block`; returns its graph id.
pub fn add_action(d: &mut Drawing, block: &str, a: NewAction) -> Result<i32, String> {
    let m = dynamic_block(d, block).ok_or("The block has no parameters; add one with BPARAMETER first.")?;
    let (parameter, base_point, at) = match &a {
        NewAction::Stretch { parameter, base_point, at, .. } | NewAction::Move { parameter, base_point, at, .. } => (*parameter, *base_point, *at),
        NewAction::Flip { parameter, at, .. } => (*parameter, false, *at),
    };
    let p = m.parameters.iter().find(|p| p.node == parameter).ok_or("No such parameter.")?;
    let (x, y) = match (&p.kind, &a) {
        (ParameterKind::Flip { .. }, NewAction::Flip { .. }) => ("", ""),
        (_, NewAction::Flip { .. }) => return Err("A flip action follows a flip parameter.".into()),
        (ParameterKind::Linear { .. }, _) if base_point => ("BaseXDelta", "BaseYDelta"),
        (ParameterKind::Linear { .. }, _) => ("EndXDelta", "EndYDelta"),
        (ParameterKind::Point { .. }, _) => ("XDelta", "YDelta"),
        _ => return Err("Stretch and move actions follow a linear or point parameter.".into()),
    };
    let h = d.new_handle();
    let stem = match a {
        NewAction::Stretch { .. } => "Stretch",
        NewAction::Move { .. } => "Move",
        NewAction::Flip { .. } => "Flip",
    };
    let count = m.actions.iter().filter(|q| q.name.to_ascii_lowercase().starts_with(&stem.to_ascii_lowercase())).count();
    let element = if count == 0 { stem.to_string() } else { format!("{stem}{}", count + 1) };
    let (kind, element, body): (&str, String, Vec<RawTag>) = match a {
        NewAction::Stretch { frame, objects, .. } => {
            if objects.is_empty() {
                return Err("No objects are inside the stretch frame.".into());
            }
            if frame.len() < 2 {
                return Err("A stretch frame needs two corners.".into());
            }
            let mut t = action_head(objects.iter().map(|(h, _)| *h), at);
            t.extend([tag(100, "AcDbBlockStretchAction"), tag(92, parameter.to_string()), tag(93, parameter.to_string()), tag(301, x), tag(302, y)]);
            t.push(tag(72, frame.len().to_string()));
            for p in &frame {
                t.extend([tag(1011, num(p.x)), tag(1021, num(p.y))]);
            }
            let partial: Vec<&(Handle, Option<Vec<i32>>)> = objects.iter().filter(|(_, v)| v.is_some()).collect();
            t.push(tag(73, partial.len().to_string()));
            for (h, v) in partial {
                let v = v.as_deref().unwrap_or_default();
                t.extend([tag(331, h.hex()), tag(74, v.len().to_string())]);
                t.extend(v.iter().map(|i| tag(94, i.to_string())));
            }
            t.extend([tag(75, "0"), tag(140, "1"), tag(141, "0"), tag(280, "0")]);
            ("BLOCKSTRETCHACTION", element, t)
        }
        NewAction::Move { objects, .. } => {
            if objects.is_empty() {
                return Err("Select the objects to move.".into());
            }
            let mut t = action_head(objects.into_iter(), at);
            t.extend([tag(100, "AcDbBlockMoveAction"), tag(92, parameter.to_string()), tag(93, parameter.to_string()), tag(301, x), tag(302, y)]);
            t.extend([tag(140, "1"), tag(141, "0"), tag(280, "0")]);
            ("BLOCKMOVEACTION", element, t)
        }
        NewAction::Flip { objects, .. } => {
            if objects.is_empty() {
                return Err("Select the objects to flip.".into());
            }
            let mut t = action_head(objects.into_iter(), at);
            t.push(tag(100, "AcDbBlockFlipAction"));
            t.extend((92..=95).map(|c| tag(c, parameter.to_string())));
            t.extend([tag(301, "Flip"), tag(302, "UpdatedFlip"), tag(303, "UpdatedBase"), tag(304, "UpdatedEnd")]);
            ("BLOCKFLIPACTION", element, t)
        }
    };
    let ids = add_members(d, block, vec![(kind, h, element, Box::new(move |_: &[i32]| body))]);
    if let Some((node, _, _)) = visibility(d, block) {
        activate(d, block, node, &[h]);
    }
    Ok(ids[0])
}

/// An action's selection and where the block editor shows it.
fn action_head(selection: impl Iterator<Item = Handle>, at: Vec2) -> Vec<RawTag> {
    let selection: Vec<Handle> = selection.collect();
    let mut t = vec![tag(100, "AcDbBlockAction"), tag(70, "0"), tag(71, selection.len().to_string())];
    t.extend(selection.iter().map(|h| tag(330, h.hex())));
    point(&mut t, 1010, at);
    t
}

/// What a stretch with frame `frame` does to `e`: `None` leaves it, `Some(None)` moves it whole,
/// `Some(Some(vertices))` moves those vertices of a line or polyline. An object whose every point
/// is inside moves whole; a line or polyline with some vertices inside is stretched; another
/// object moves when its extents are inside.
pub fn stretch_part(e: &Entity, bounds: Bounds2, frame: [Vec2; 2]) -> Option<Option<Vec<i32>>> {
    let (lo, hi) =
        (Vec2::new(frame[0].x.min(frame[1].x), frame[0].y.min(frame[1].y)), Vec2::new(frame[0].x.max(frame[1].x), frame[0].y.max(frame[1].y)));
    let inside = |p: Vec2| p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y;
    let vertices: Option<Vec<Vec2>> = match &e.kind {
        EntityKind::Line(l) => Some(vec![l.a.xy(), l.b.xy()]),
        EntityKind::LwPolyline(pl) => Some(pl.vertices.iter().map(|v| v.p).collect()),
        // A dimension's points as AutoCAD numbers them: the extension line origins, the
        // dimension line's start and end, the text.
        EntityKind::Dimension(dm) if matches!(dm.kind, crate::DimKind::Linear { .. } | crate::DimKind::Aligned) => {
            let dir = match dm.kind {
                crate::DimKind::Linear { rotation } => Vec2::new(rotation.cos(), rotation.sin()),
                _ => (dm.p14.xy() - dm.p13.xy()).normalized(),
            };
            let on = dm.defpt.xy();
            let at_line = |p: Vec2| on + dir * (p - on).dot(dir);
            Some(vec![dm.p13.xy(), dm.p14.xy(), at_line(dm.p13.xy()), at_line(dm.p14.xy()), dm.text_mid.xy()])
        }
        _ => None,
    };
    match vertices {
        Some(vs) => {
            let idx: Vec<i32> = vs.iter().enumerate().filter(|(_, p)| inside(**p)).map(|(i, _)| i as i32).collect();
            if idx.is_empty() {
                None
            } else if idx.len() == vs.len() {
                Some(None)
            } else {
                Some(Some(idx))
            }
        }
        None => (bounds.min.x.is_finite() && inside(bounds.min) && inside(bounds.max)).then_some(None),
    }
}

/// Delete parameter or action `node` of block `block`, with a parameter's grips and the actions
/// that follow it; returns the graph ids removed. A block left without parameters is a plain
/// block again.
pub fn remove(d: &mut Drawing, block: &str, node: i32) -> Result<Vec<i32>, String> {
    let m = dynamic_block(d, block).ok_or("The block has no parameters or actions.")?;
    let (_, g) = graph(d, block).ok_or("The block has no parameters or actions.")?;
    let mut gone: Vec<i32> = vec![node];
    if let Some(p) = m.parameters.iter().find(|p| p.node == node) {
        gone.extend(p.grips.iter().copied().filter(|i| *i != 0));
        for a in &m.actions {
            if a.connections.iter().any(|(n, _)| *n == node) {
                gone.push(a.node);
            }
        }
    } else if !m.actions.iter().any(|a| a.node == node) {
        return Err("No such parameter or action.".into());
    }
    let list = nodes(d, g);
    let handles: HashSet<Handle> = list.iter().filter(|(i, _)| gone.contains(i)).map(|(_, h)| *h).collect();
    let left: Vec<(i32, Handle)> = list.into_iter().filter(|(i, _)| !gone.contains(i)).collect();
    std::sync::Arc::make_mut(&mut d.foreign).objects.retain(|o| !handles.contains(&o.handle));
    // No longer active in the visibility states.
    if let Some(v) = m.parameters.iter().find(|p| p.node != node && matches!(p.kind, ParameterKind::Visibility { .. }))
        && let ParameterKind::Visibility { label, description, controlled, states, .. } = &v.kind
    {
        let states: Vec<VisibilityState> = states
            .iter()
            .map(|s| {
                let mut s = s.clone();
                s.active.retain(|h| !handles.contains(h));
                s
            })
            .collect();
        write_visibility(d, v.handle, label, description, controlled, &states);
    }
    let parameters_left = m.parameters.iter().any(|p| !gone.contains(&p.node));
    if parameters_left {
        write_nodes(d, g, &left);
    } else {
        // Nothing left that makes it dynamic: drop the graph (and the dictionary if it held only that).
        let others: Vec<Handle> = left.iter().map(|(_, h)| *h).collect();
        let xdict = d.foreign.records.get(&record_key(block)).and_then(|x| x.xdict);
        let f = std::sync::Arc::make_mut(&mut d.foreign);
        f.objects.retain(|o| o.handle != g && !others.contains(&o.handle));
        if let Some(x) = xdict
            && let Some(o) = f.objects.iter_mut().find(|o| o.handle == x)
        {
            let mut keep = Vec::with_capacity(o.tags.len());
            let mut tags = o.tags.iter().peekable();
            while let Some(t) = tags.next() {
                if t.code == 3 && t.value.eq_ignore_ascii_case(ENHANCED) {
                    tags.next();
                    continue;
                }
                keep.push(t.clone());
            }
            o.tags = keep;
            if !o.tags.iter().any(|t| t.code == 3) {
                f.objects.retain(|o| o.handle != x);
                if let Some(r) = f.records.get_mut(&record_key(block)) {
                    r.xdict = None;
                }
            }
        }
    }
    Ok(gone)
}

/// Once block `block` is saved from the Block Editor: its visibility states forget objects it no
/// longer has, and its objects are shown or hidden as its first state (the one a reference shows
/// until given another) has them.
pub fn finish(d: &mut Drawing, block: &str) {
    let Some((_, controlled, states)) = visibility(d, block) else { return };
    let Some(b) = d.block(block).cloned() else { return };
    let have: HashSet<Handle> = b.entities.iter().map(|e| e.handle).collect();
    let controlled: Vec<Handle> = controlled.into_iter().filter(|h| have.contains(h)).collect();
    let states: Vec<VisibilityState> = states
        .into_iter()
        .map(|mut s| {
            s.visible.retain(|h| have.contains(h));
            s
        })
        .collect();
    let first: HashSet<Handle> = states.first().map(|s| s.visible.iter().copied().collect()).unwrap_or_default();
    let ctl: HashSet<Handle> = controlled.iter().copied().collect();
    let _ = set_visibility(d, block, controlled, states);
    if b.entities.iter().any(|e| ctl.contains(&e.handle) && e.common.visible != first.contains(&e.handle)) {
        let mut nb = (*b).clone();
        let mut store = crate::EntityStore::new();
        for e in b.entities.iter() {
            let mut e = (**e).clone();
            if ctl.contains(&e.handle) {
                e.common.visible = first.contains(&e.handle);
            }
            store.push(e);
        }
        nb.entities = store;
        let key = d.blocks.keys().find(|k| k.eq_ignore_ascii_case(block)).cloned().unwrap_or_else(|| block.to_string());
        d.blocks.insert(key, std::sync::Arc::new(nb));
    }
}

/// Most objects one block's dynamic data is copied with.
const MAX_COPIED: usize = 20_000;

fn is_pointer(code: i32) -> bool {
    matches!(code, 320..=369 | 390..=399 | 480..=481 | 1005)
}

/// Copy block `from`'s dynamic data (its parameters, actions, grips and visibility states) from
/// drawing `src` to block `to` of `d`, whose objects are copies of `from`'s (`entities`: their
/// handles in `src` → in `d`), so a dynamic block copied between drawings stays dynamic. The
/// objects get handles of `d`; references to anything not copied become null. Nothing is copied
/// when `to` already has dynamic data.
pub fn copy(src: &Drawing, from: &str, d: &mut Drawing, to: &str, entities: &std::collections::HashMap<Handle, Handle>) {
    let Some((xdict, _)) = graph(src, from) else { return };
    if graph(d, to).is_some() || d.foreign.records.get(&record_key(to)).and_then(|x| x.xdict).is_some() {
        return;
    }
    let key = record_key(to);
    let record = d.foreign.targets.iter().find(|(_, k)| **k == key).map(|(h, _)| *h);
    let record = record.unwrap_or_else(|| {
        let h = d.new_handle();
        std::sync::Arc::make_mut(&mut d.foreign).targets.insert(h, key.clone());
        h
    });
    let src_record = src.foreign.targets.iter().find(|(_, k)| **k == record_key(from)).map(|(h, _)| *h);
    let mut map = entities.clone();
    if let Some(r) = src_record {
        map.insert(r, record);
    }
    let copied = copy_owned(&src.foreign, xdict, d, map, false);
    std::sync::Arc::make_mut(&mut d.foreign).records.entry(key).or_default().xdict = Some(copied);
}

/// Copy an owned dictionary tree with fresh handles and remapped external references. A
/// reference `map` does not name becomes null, or, with `keep_unmapped` (a copy within the same
/// drawing), stays as it is.
fn copy_owned(
    src: &crate::foreign::Foreign,
    xdict: Handle,
    d: &mut Drawing,
    mut map: std::collections::HashMap<Handle, Handle>,
    keep_unmapped: bool,
) -> Handle {
    // The extension dictionary and every object it owns, down the graph.
    let objects: std::collections::HashMap<Handle, &ForeignObject> = src.objects.iter().map(|o| (o.handle, o)).collect();
    let mut todo = vec![xdict];
    let mut order: Vec<Handle> = Vec::new();
    let mut seen = HashSet::new();
    while let Some(h) = todo.pop() {
        if order.len() >= MAX_COPIED || !seen.insert(h) {
            continue;
        }
        let Some(o) = objects.get(&h) else { continue };
        order.push(h);
        todo.extend(o.tags.iter().filter(|t| t.code == 350 || t.code == 360).filter_map(|t| Handle::parse_hex(&t.value)));
    }
    for h in &order {
        map.insert(*h, d.new_handle());
    }
    let mut kinds = Vec::new();
    let f = std::sync::Arc::make_mut(&mut d.foreign);
    for h in &order {
        let Some(o) = objects.get(h) else { continue };
        let tags = o
            .tags
            .iter()
            .map(|t| {
                if t.code == 5 || is_pointer(t.code) {
                    let v = match Handle::parse_hex(t.value.trim()) {
                        Some(x) => match map.get(&x) {
                            Some(x) => x.hex(),
                            None if keep_unmapped => t.value.clone(),
                            None => "0".to_string(),
                        },
                        None => "0".to_string(),
                    };
                    tag(t.code, v)
                } else {
                    t.clone()
                }
            })
            .collect();
        kinds.push(o.kind.to_ascii_uppercase());
        f.objects.push(ForeignObject { handle: map[h], kind: o.kind.clone(), tags });
    }
    // The CLASS records of the copied object types.
    for k in kinds {
        if f.classes.iter().any(|c| c.iter().any(|t| t.code == 1 && t.value.eq_ignore_ascii_case(&k))) {
            continue;
        }
        if let Some(c) = src.classes.iter().find(|c| c.iter().any(|t| t.code == 1 && t.value.eq_ignore_ascii_case(&k))) {
            f.classes.push(c.clone());
        }
    }
    map.get(&xdict).copied().unwrap_or_default()
}

/// Map source block records and graph members to the destination definitions.
fn definition_map(src: &Drawing, d: &mut Drawing, renames: &std::collections::BTreeMap<String, String>) -> std::collections::HashMap<Handle, Handle> {
    let mut map = std::collections::HashMap::new();
    for (h, (kind, name)) in &src.foreign.targets {
        if kind != "BLOCK_RECORD" {
            continue;
        }
        let to = renames.iter().find(|(from, _)| from.eq_ignore_ascii_case(name)).map_or(name.as_str(), |(_, to)| to.as_str());
        if d.block(to).is_none() {
            continue;
        }
        let key = record_key(to);
        let target = d.foreign.targets.iter().find(|(_, k)| **k == key).map(|(h, _)| *h).unwrap_or_else(|| {
            let h = d.new_handle();
            std::sync::Arc::make_mut(&mut d.foreign).targets.insert(h, key);
            h
        });
        map.insert(*h, target);
        if let (Some((sx, sg)), Some((dx, dg))) = (graph(src, name), graph(d, to)) {
            map.insert(sx, dx);
            map.insert(sg, dg);
            let dest: std::collections::HashMap<i32, Handle> = nodes(d, dg).into_iter().collect();
            for (id, sh) in nodes(src, sg) {
                if let Some(dh) = dest.get(&id) {
                    map.insert(sh, *dh);
                }
            }
        }
    }
    map
}

/// Keep an anonymous representation block linked to its dynamic definition after copying.
pub fn copy_representation_tag(src: &Drawing, from: &str, d: &mut Drawing, to: &str, renames: &std::collections::BTreeMap<String, String>) {
    let Some(extra) = src.foreign.records.get(&record_key(from)) else { return };
    let Some(at) = extra.xdata.iter().position(|t| t.code == 1001 && t.value.eq_ignore_ascii_case("AcDbBlockRepBTag")) else { return };
    let map = definition_map(src, d, renames);
    let data = extra.xdata.iter().skip(at).take(1).chain(extra.xdata.iter().skip(at + 1).take_while(|t| t.code != 1001));
    let tags = data
        .map(|t| {
            if t.code == 1005 {
                tag(t.code, Handle::parse_hex(&t.value).and_then(|h| map.get(&h)).map_or_else(|| "0".to_string(), |h| h.hex()))
            } else {
                t.clone()
            }
        })
        .collect();
    std::sync::Arc::make_mut(&mut d.foreign).records.entry(record_key(to)).or_default().xdata = tags;
}

/// Preserve a changed dynamic reference's own values and history on a copied INSERT.
pub fn copy_reference(src: &Drawing, from: Handle, d: &mut Drawing, to: Handle, renames: &std::collections::BTreeMap<String, String>) {
    let Some(extra) = src.foreign.entities.get(&from) else { return };
    let Some(xdict) = extra.xdict else { return };
    if entry(src, xdict, "AcDbBlockRepresentation").is_none() {
        return;
    }
    let mut map = definition_map(src, d, renames);
    map.insert(from, to);
    let copied = copy_owned(&src.foreign, xdict, d, map, false);
    std::sync::Arc::make_mut(&mut d.foreign).entities.entry(to).or_default().xdict = Some(copied);
}

/// Keep what a file gave an entity copied within its own drawing (COPY, ARRAY, MIRROR, ROTATE or
/// SCALE with Copy…), as AutoCAD copies it: its colour book colour and other unmodelled
/// properties, and a dynamic block reference's own representation data (its values and history,
/// in its extension dictionary). Without the representation the copy is a plain reference to the
/// anonymous block, with no custom properties or grips (LPC's rebar tags lost their stretch and
/// lookup properties so). XDATA is part of the entity and follows it already.
pub fn copy_within(d: &mut Drawing, from: Handle, to: Handle) {
    let Some(extra) = d.foreign.entities.get(&from) else { return };
    let (xdict, color_book, props) = (extra.xdict, extra.color_book.clone(), extra.props.clone());
    if color_book.is_some() || !props.is_empty() {
        let e = std::sync::Arc::make_mut(&mut d.foreign).entities.entry(to).or_default();
        e.color_book = color_book;
        e.props = props;
    }
    let Some(xdict) = xdict.filter(|x| entry(d, *x, "AcDbBlockRepresentation").is_some()) else { return };
    let src = std::sync::Arc::clone(&d.foreign);
    let map = std::collections::HashMap::from([(from, to)]);
    let copied = copy_owned(&src, xdict, d, map, true);
    std::sync::Arc::make_mut(&mut d.foreign).entities.entry(to).or_default().xdict = Some(copied);
}
