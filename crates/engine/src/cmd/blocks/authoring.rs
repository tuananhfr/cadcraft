//! Making a block dynamic in the Block Editor (UbotCAD V5.8.1 #21): BPARAMETER adds a linear, point
//! or visibility parameter, BACTION a stretch or move action that follows a parameter, BVSTATE
//! makes, sets, renames and deletes visibility states and BVHIDE/BVSHOW hide and show objects in
//! the current state. They are written as AutoCAD keeps them
//! ([`cadcraft_doc::dynblock::author`]), so after BSAVE references to the block get their grips
//! and custom properties. Points are given in the editor (the block's base point at the origin).

use cadcraft_doc::dynblock::author::{self, NewAction, NewParameter};
use cadcraft_doc::dynblock::{ParameterKind, ValueSet, VisibilityState, dynamic_block};
use cadcraft_doc::{Handle, entity_bounds};
use cadcraft_geom::Vec2;
use serde_json::{Value, json};

use crate::cmd::curves::KW;
use crate::cmd::machines::{SelOutcome, SelectPhase};
use crate::cmd::{CommandSpec, bad, point_param, points_param, str_param, targets};
use crate::prompt::PromptArg;
use crate::{Accept, EngineError, Input, Interactive, Prompt, Result, Session, Step};

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("bparameter", "Parameter", run_bparameter)
            .menu(&["Tools", "Block Authoring", "Parameter"])
            .alias(&["param", "-bparameter"])
            .params(
                "{type: \"linear\"|\"point\"|\"visibility\"|\"flip\"|\"delete\", base?, end? (linear, flip: [x, y] in the Block Editor; flip: the reflection line), at? (point, visibility), label? (the property name references show), list?: [distances] | increment?, minimum?, maximum? (linear: the values allowed), name? (delete: a parameter's or action's name)} → {node, label}",
            )
            .enabled(authoring)
            .interactive(|_| Ok(Box::new(ParamM::default()))),
        CommandSpec::new("baction", "Action", run_baction)
            .menu(&["Tools", "Block Authoring", "Action"])
            .alias(&["ac", "-baction"])
            .params(
                "{type: \"stretch\"|\"move\"|\"flip\", parameter (its name), point?: \"base\"|\"end\" (a linear parameter's point it follows; default end), frame? (stretch: two corners), handles? (the objects, and parameters that go along; default the selection)} → {node, name, objects}",
            )
            .enabled(authoring)
            .interactive(|_| Ok(Box::new(ActionM::default()))),
        CommandSpec::new("bvstate", "Visibility States", run_bvstate)
            .menu(&["Tools", "Block Authoring", "Visibility States"])
            .alias(&["bvs", "-bvstate"])
            .params(
                "{op: \"new\"|\"set\"|\"rename\"|\"delete\"|\"list\", name?, newName? (rename), visibility?: \"current\"|\"show\"|\"hide\" (new: the objects shown in it; default as the current state)} → {states, current}",
            )
            .enabled(visibility_states)
            .interactive(|_| Ok(Box::new(StateM::default()))),
        CommandSpec::new("bvhide", "Make Invisible", run_bvhide)
            .menu(&["Tools", "Block Authoring", "Make Invisible"])
            .params("{handles? (default the selection)} → {hidden, state}")
            .enabled(visibility_states)
            .interactive(|_| Ok(Box::new(ShowM { show: false, sel: None }))),
        CommandSpec::new("bvshow", "Make Visible", run_bvshow)
            .menu(&["Tools", "Block Authoring", "Make Visible"])
            .params("{handles? (default the selection)} → {shown, state}")
            .enabled(visibility_states)
            .interactive(|_| Ok(Box::new(ShowM { show: true, sel: None }))),
    ]
}

/// The block the Block Editor is making dynamic, and its base point.
fn editing(s: &Session) -> std::result::Result<(String, Vec2), String> {
    let st = s.state().map_err(|e| e.to_string())?;
    match &st.block_edit {
        Some(be) if be.current => Err("Parameters and actions are added to a block: open one in the Block Editor (BEDIT).".into()),
        Some(be) => Ok((be.name.clone(), be.base())),
        None => Err("Open a block in the Block Editor (BEDIT) to add parameters and actions.".into()),
    }
}

fn authoring(s: &Session) -> std::result::Result<(), String> {
    editing(s).map(|_| ())
}

fn visibility_states(s: &Session) -> std::result::Result<(), String> {
    let (block, _) = editing(s)?;
    let d = s.doc().map_err(|e| e.to_string())?;
    author::visibility(d, &block).map(|_| ()).ok_or_else(|| "The block has no visibility parameter; add one with BPARAMETER Visibility.".into())
}

fn block(s: &Session, cmd: &str) -> Result<(String, Vec2)> {
    editing(s).map_err(|e| bad(cmd, e))
}

/// The graph id of the parameter (or, with `actions`, the action) named `name`, any case.
fn node_named(s: &Session, block: &str, name: &str, actions: bool) -> Option<i32> {
    let m = dynamic_block(s.doc().ok()?, block)?;
    let name = name.trim();
    m.parameters
        .iter()
        .find(|p| p.kind.label().is_some_and(|l| l.eq_ignore_ascii_case(name)))
        .map(|p| p.node)
        .or_else(|| actions.then(|| m.actions.iter().find(|a| a.name.eq_ignore_ascii_case(name)).map(|a| a.node)).flatten())
}

/// The names of the block's parameters that actions can follow.
fn followed(s: &Session, block: &str) -> Vec<String> {
    let Some(m) = s.doc().ok().and_then(|d| dynamic_block(d, block)) else { return Vec::new() };
    m.parameters
        .iter()
        .filter(|p| matches!(p.kind, ParameterKind::Linear { .. } | ParameterKind::Point { .. }))
        .filter_map(|p| p.kind.label().map(str::to_string))
        .collect()
}

fn number(p: &Value, key: &str) -> Option<f64> {
    p.get(key).and_then(Value::as_f64).filter(|v| v.is_finite())
}

/// A linear parameter's value set from `list`, or `increment`, `minimum`, `maximum`.
fn value_set(cmd: &str, p: &Value) -> Result<ValueSet> {
    let mut v = ValueSet::default();
    if let Some(list) = p.get("list").and_then(Value::as_array) {
        let mut list: Vec<f64> = list
            .iter()
            .map(|x| x.as_f64().filter(|x| x.is_finite() && *x > 0.0))
            .collect::<Option<_>>()
            .ok_or_else(|| bad(cmd, "`list` must be positive distances"))?;
        list.sort_by(f64::total_cmp);
        list.dedup();
        v.flags = 8;
        v.list = list;
        return Ok(v);
    }
    if let Some(i) = number(p, "increment") {
        if i <= 0.0 {
            return Err(bad(cmd, "`increment` must be positive"));
        }
        v.flags |= 4;
        v.increment = i;
    }
    if let Some(m) = number(p, "minimum") {
        v.flags |= 1;
        v.minimum = m;
    }
    if let Some(m) = number(p, "maximum") {
        v.flags |= 2;
        v.maximum = m;
    }
    if v.has_minimum() && v.has_maximum() && v.minimum > v.maximum {
        return Err(bad(cmd, "`minimum` is more than `maximum`"));
    }
    Ok(v)
}

fn run_bparameter(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "bparameter";
    let (block, base) = block(s, cmd)?;
    let kind = str_param(p, "type").unwrap_or("linear").trim().to_ascii_lowercase();
    if kind == "delete" {
        let name = str_param(p, "name")
            .or_else(|| str_param(p, "label"))
            .ok_or_else(|| bad(cmd, "`name` of the parameter or action to delete is required"))?;
        let node = node_named(s, &block, name, true).ok_or_else(|| bad(cmd, format!("the block has no parameter or action \"{name}\"")))?;
        let gone = author::remove(s.doc_mut()?, &block, node).map_err(EngineError::Other)?;
        show_state(s)?;
        return Ok(json!({ "removed": gone }));
    }
    let stem = match kind.as_str() {
        "linear" => "Distance",
        "point" => "Position",
        "visibility" => "Visibility",
        "flip" => "Flip state",
        _ => return Err(bad(cmd, "`type` must be linear, point, visibility, flip or delete")),
    };
    let label = match str_param(p, "label").map(str::trim).filter(|l| !l.is_empty()) {
        Some(l) => l.to_string(),
        None => author::free_label(s.doc()?, &block, stem),
    };
    let at = |key: &str| point_param(p, key).map(|q| q + base).ok_or_else(|| bad(cmd, format!("`{key}` ([x, y]) is required")));
    let new = match kind.as_str() {
        "linear" => NewParameter::Linear { base: at("base")?, end: at("end")?, label: label.clone(), values: value_set(cmd, p)? },
        "point" => NewParameter::Point { at: at("at")?, label: label.clone() },
        "flip" => NewParameter::Flip { base: at("base")?, end: at("end")?, label: label.clone() },
        _ => NewParameter::Visibility { at: at("at")?, label: label.clone() },
    };
    let node = author::add_parameter(s.doc_mut()?, &block, new).map_err(EngineError::Other)?;
    s.echo(format!("Parameter \"{label}\" added to block \"{block}\"."));
    Ok(json!({ "node": node, "label": label }))
}

fn run_baction(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "baction";
    let (block, base) = block(s, cmd)?;
    let name = str_param(p, "parameter").ok_or_else(|| bad(cmd, "`parameter` (its name) is required"))?;
    let parameter = node_named(s, &block, name, false).ok_or_else(|| bad(cmd, format!("the block has no parameter \"{name}\"")))?;
    let base_point = str_param(p, "point").is_some_and(|v| v.trim().eq_ignore_ascii_case("base"));
    let handles = targets(s, p)?;
    let d = s.doc()?;
    let m = dynamic_block(d, &block).ok_or_else(|| bad(cmd, "the block has no parameters"))?;
    // Other parameters may go along with the objects, as in AutoCAD (a label's flip with the label).
    let is_param = |h: &Handle| m.parameters.iter().any(|q| q.handle == *h && q.node != parameter);
    let carried: Vec<Handle> = handles.iter().copied().filter(|h| is_param(h)).collect();
    let handles: Vec<Handle> = handles.into_iter().filter(|h| d.model.contains(*h)).collect();
    if handles.is_empty() {
        return Err(bad(cmd, "select the objects the action changes"));
    }
    // Shown beside the point of the parameter it follows.
    let anchor = m
        .parameters
        .iter()
        .find(|q| q.node == parameter)
        .and_then(|q| match &q.kind {
            ParameterKind::Linear { base, end, .. } => Some(if base_point { base.xy() } else { end.xy() }),
            ParameterKind::Point { at, .. } => Some(at.xy()),
            ParameterKind::Flip { base, end, .. } => Some(((*base + *end) * 0.5).xy()),
            _ => None,
        })
        .unwrap_or(base);
    let kind = str_param(p, "type").unwrap_or("stretch").trim().to_ascii_lowercase();
    let (action, objects) = match kind.as_str() {
        "stretch" => {
            let frame = points_param(p, "frame").filter(|f| f.len() == 2).ok_or_else(|| bad(cmd, "`frame` (two corners) is required"))?;
            let corners = [frame[0], frame[1]];
            let objects: Vec<(Handle, Option<Vec<i32>>)> = handles
                .iter()
                .filter_map(|h| {
                    let e = d.model.get(*h)?;
                    author::stretch_part(e, entity_bounds(d, e, 0), corners).map(|v| (*h, v))
                })
                .chain(carried.iter().map(|h| (*h, None)))
                .collect();
            let n = objects.len();
            // Shown a little below the parameter's point.
            let at = anchor + Vec2::new(0.0, -(frame[0].dist(frame[1]) * 0.1).max(1e-6));
            let frame = frame.into_iter().map(|q| q + base).collect();
            (NewAction::Stretch { parameter, base_point, frame, objects, at }, n)
        }
        "move" => {
            let n = handles.len();
            (NewAction::Move { parameter, base_point, objects: handles.into_iter().chain(carried).collect(), at: anchor }, n)
        }
        "flip" => {
            let n = handles.len();
            (NewAction::Flip { parameter, objects: handles.into_iter().chain(carried).collect(), at: anchor }, n)
        }
        _ => return Err(bad(cmd, "`type` must be stretch, move or flip")),
    };
    let node = author::add_action(s.doc_mut()?, &block, action).map_err(EngineError::Other)?;
    let name = dynamic_block(s.doc()?, &block).and_then(|m| m.actions.into_iter().find(|a| a.node == node).map(|a| a.name)).unwrap_or_default();
    s.echo(format!("Action \"{name}\" added: {objects} object(s) follow \"{}\".", str_param(p, "parameter").unwrap_or_default()));
    Ok(json!({ "node": node, "name": name, "objects": objects }))
}

/// The state the editor shows, and the block's states.
fn states(s: &Session) -> Result<(String, Vec<Handle>, Vec<VisibilityState>, usize)> {
    let (block, _) = editing(s).map_err(EngineError::Other)?;
    let (_, controlled, states) =
        author::visibility(s.doc()?, &block).ok_or_else(|| EngineError::Other("The block has no visibility parameter.".into()))?;
    let want = s.state()?.block_edit.as_ref().and_then(|b| b.vis_state.clone());
    let current = want.and_then(|w| states.iter().position(|st| st.name.eq_ignore_ascii_case(&w))).unwrap_or(0);
    Ok((block, controlled, states, current))
}

/// Show the editor's objects as its current visibility state has them (all of them when the
/// block has no visibility parameter).
fn show_state(s: &mut Session) -> Result<()> {
    let shown: Option<(std::collections::HashSet<Handle>, std::collections::HashSet<Handle>)> = match states(s) {
        Ok((_, controlled, states, current)) => {
            Some((controlled.into_iter().collect(), states.get(current).map(|st| st.visible.iter().copied().collect()).unwrap_or_default()))
        }
        Err(_) => None,
    };
    let d = s.doc()?;
    let change: Vec<(Handle, bool)> = d
        .model
        .iter()
        .filter_map(|e| {
            let v = match &shown {
                Some((ctl, vis)) if ctl.contains(&e.handle) => vis.contains(&e.handle),
                _ => true,
            };
            (e.common.visible != v).then_some((e.handle, v))
        })
        .collect();
    if change.is_empty() {
        return Ok(());
    }
    let d = s.doc_mut()?;
    for (h, v) in change {
        d.model.modify(h, |e| e.common.visible = v);
    }
    Ok(())
}

fn set_current(s: &mut Session, name: Option<String>) -> Result<()> {
    if let Some(be) = s.state_mut()?.block_edit.as_mut() {
        be.vis_state = name;
    }
    show_state(s)
}

fn state_list(s: &Session) -> Result<Value> {
    let (_, _, states, current) = states(s)?;
    let names: Vec<&str> = states.iter().map(|st| st.name.as_str()).collect();
    Ok(json!({ "states": names, "current": names.get(current) }))
}

fn run_bvstate(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "bvstate";
    let (block, controlled, mut list, current) = states(s)?;
    let op = str_param(p, "op").unwrap_or("list").trim().to_ascii_lowercase();
    let name = str_param(p, "name").map(str::trim).filter(|n| !n.is_empty());
    let find = |n: &str| list.iter().position(|st| st.name.eq_ignore_ascii_case(n));
    let mut controlled = controlled;
    match op.as_str() {
        "list" => return state_list(s),
        "set" => {
            let n = name.ok_or_else(|| bad(cmd, "`name` of the state is required"))?;
            let i = find(n).ok_or_else(|| bad(cmd, format!("no visibility state \"{n}\"")))?;
            let name = list[i].name.clone();
            set_current(s, Some(name))?;
            return state_list(s);
        }
        "new" => {
            let n = name.ok_or_else(|| bad(cmd, "`name` of the new state is required"))?.to_string();
            if find(&n).is_some() {
                return Err(bad(cmd, format!("a visibility state \"{n}\" exists already")));
            }
            let all: Vec<Handle> = s.doc()?.model.handles();
            let cur = list.get(current).cloned().unwrap_or_default();
            let visible = match str_param(p, "visibility").unwrap_or("current").trim().to_ascii_lowercase().as_str() {
                "show" => all.clone(),
                "hide" => Vec::new(),
                _ => {
                    // As the current state shows them: the objects it doesn't control are shown.
                    let ctl: std::collections::HashSet<Handle> = controlled.iter().copied().collect();
                    all.iter().copied().filter(|h| !ctl.contains(h) || cur.visible.contains(h)).collect()
                }
            };
            // Every object is controlled now that states differ; the others keep showing it.
            for h in &all {
                if !controlled.contains(h) {
                    controlled.push(*h);
                    for st in &mut list {
                        st.visible.push(*h);
                    }
                }
            }
            list.push(VisibilityState { name: n.clone(), visible, active: cur.active.clone() });
            author::set_visibility(s.doc_mut()?, &block, controlled, list).map_err(EngineError::Other)?;
            set_current(s, Some(n))?;
        }
        "rename" => {
            let n = name.map(str::to_string).or_else(|| list.get(current).map(|st| st.name.clone())).unwrap_or_default();
            let to = str_param(p, "newName").map(str::trim).filter(|t| !t.is_empty()).ok_or_else(|| bad(cmd, "`newName` is required"))?.to_string();
            let i = find(&n).ok_or_else(|| bad(cmd, format!("no visibility state \"{n}\"")))?;
            if find(&to).is_some_and(|j| j != i) {
                return Err(bad(cmd, format!("a visibility state \"{to}\" exists already")));
            }
            list[i].name = to.clone();
            author::set_visibility(s.doc_mut()?, &block, controlled, list).map_err(EngineError::Other)?;
            if i == current {
                set_current(s, Some(to))?;
            }
        }
        "delete" => {
            let n = name.map(str::to_string).or_else(|| list.get(current).map(|st| st.name.clone())).unwrap_or_default();
            let i = find(&n).ok_or_else(|| bad(cmd, format!("no visibility state \"{n}\"")))?;
            if list.len() == 1 {
                return Err(bad(cmd, "a visibility parameter keeps at least one state"));
            }
            let list_before_current = list.get(current).map(|st| st.name.clone()).unwrap_or_default();
            list.remove(i);
            let next = if i == current {
                list.first().map(|st| st.name.clone())
            } else {
                list.iter().find(|st| st.name == list_before_current).map(|st| st.name.clone())
            };
            author::set_visibility(s.doc_mut()?, &block, controlled, list).map_err(EngineError::Other)?;
            set_current(s, next)?;
        }
        _ => return Err(bad(cmd, "`op` must be new, set, rename, delete or list")),
    }
    state_list(s)
}

/// Show or hide `hs` in the current visibility state.
fn show_in_state(s: &mut Session, cmd: &str, hs: Vec<Handle>, show: bool) -> Result<Value> {
    let (block, mut controlled, mut list, current) = states(s)?;
    let d = s.doc()?;
    let hs: Vec<Handle> = hs.into_iter().filter(|h| d.model.contains(*h)).collect();
    if hs.is_empty() {
        return Err(bad(cmd, "select objects in the Block Editor"));
    }
    for h in &hs {
        // An object no state controlled was shown in all of them.
        if !controlled.contains(h) {
            controlled.push(*h);
            for st in &mut list {
                st.visible.push(*h);
            }
        }
        let Some(st) = list.get_mut(current) else { continue };
        st.visible.retain(|v| v != h);
        if show {
            st.visible.push(*h);
        }
    }
    let state = list.get(current).map(|st| st.name.clone()).unwrap_or_default();
    author::set_visibility(s.doc_mut()?, &block, controlled, list).map_err(EngineError::Other)?;
    show_state(s)?;
    if !show {
        s.set_selection(Vec::new());
    }
    let mut out = json!({ "state": state });
    out[if show { "shown" } else { "hidden" }] = json!(hs.len());
    Ok(out)
}

fn run_bvhide(s: &mut Session, p: &Value) -> Result<Value> {
    let hs = targets(s, p)?;
    show_in_state(s, "bvhide", hs, false)
}

fn run_bvshow(s: &mut Session, p: &Value) -> Result<Value> {
    // Hidden objects can't be picked: by default every object the current state hides.
    let hs = if p.get("handles").is_some() || p.get("handle").is_some() {
        targets(s, p)?
    } else {
        s.doc()?.model.iter().filter(|e| !e.common.visible).map(|e| e.handle).collect()
    };
    show_in_state(s, "bvshow", hs, true)
}

// ---------------- interactive ----------------

/// BPARAMETER: the type, its points, its name and (linear) its value set.
#[derive(Default)]
struct ParamM {
    kind: Option<&'static str>,
    points: Vec<Vec2>,
    label: Option<String>,
    /// Linear: the value set asked for ("list", "increment"), and the numbers given so far.
    values: Option<&'static str>,
    numbers: Vec<f64>,
}

impl ParamM {
    fn points_needed(&self) -> usize {
        if self.kind == Some("linear") { 2 } else { 1 }
    }
    fn finish(&self, s: &mut Session) -> Result<Step> {
        let pt = |q: Vec2| json!([q.x, q.y]);
        let mut p = json!({ "type": self.kind, "label": self.label });
        match self.kind {
            Some("linear") => {
                p["base"] = pt(self.points[0]);
                p["end"] = pt(self.points[1]);
                match self.values {
                    Some("list") => p["list"] = json!(self.numbers),
                    Some("increment") => {
                        for (k, v) in ["increment", "minimum", "maximum"].iter().zip(&self.numbers) {
                            p[*k] = json!(v);
                        }
                    }
                    _ => {}
                }
            }
            _ => p["at"] = pt(self.points[0]),
        }
        run_bparameter(s, &p).map(|_| Step::Done)
    }
}

impl Interactive for ParamM {
    fn name(&self) -> &'static str {
        "BPARAMETER"
    }
    fn prompt(&self, s: &Session) -> Prompt {
        let Some(kind) = self.kind else {
            return Prompt::new("Enter parameter type", KW).kw(&["Linear", "Point", "Visibility"]).default("Linear");
        };
        match (self.points.len(), kind) {
            (0, "linear") => return Prompt::new("Specify start point", Accept::POINT),
            (1, "linear") => return Prompt::new("Specify endpoint", Accept::POINT).base(self.points[0]),
            (0, _) => return Prompt::new("Specify parameter location", Accept::POINT),
            _ => {}
        }
        if self.label.is_none() {
            let stem = match kind {
                "linear" => "Distance",
                "point" => "Position",
                _ => "Visibility",
            };
            let default = editing(s).ok().and_then(|(b, _)| s.doc().ok().map(|d| author::free_label(d, &b, stem))).unwrap_or_default();
            return Prompt::new("Enter parameter name", Accept::TEXT).default(default);
        }
        match (self.values, self.numbers.len()) {
            (None, _) => Prompt::new("Enter value set type", KW).kw(&["None", "List", "Increment"]).default("None"),
            (Some("list"), _) => Prompt::new("Enter distance values separated by commas", Accept::TEXT),
            (Some(_), 0) => Prompt::new("Enter distance increment", Accept::NUMBER),
            (Some(_), 1) => Prompt::new("Enter minimum distance", Accept::NUMBER),
            (Some(_), _) => Prompt::new("Enter maximum distance", Accept::NUMBER),
        }
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        if matches!(i, Input::Cancel) {
            return Ok(Step::Cancel);
        }
        let Some(kind) = self.kind else {
            let k = match &i {
                Input::Enter => "l".to_string(),
                Input::Keyword(k) | Input::Text(k) => k.trim().to_ascii_lowercase(),
                _ => return Ok(Step::Continue),
            };
            self.kind = match k.chars().next() {
                Some('l') => Some("linear"),
                Some('p') => Some("point"),
                Some('v') => Some("visibility"),
                _ => {
                    s.echo("Enter Linear, Point or Visibility.");
                    return Ok(Step::Continue);
                }
            };
            return Ok(Step::Continue);
        };
        if self.points.len() < self.points_needed() {
            match i {
                Input::Point(p) => self.points.push(p),
                Input::Enter => return Ok(Step::Cancel),
                _ => {}
            }
            return Ok(Step::Continue);
        }
        if self.label.is_none() {
            self.label = Some(match i {
                Input::Text(t) | Input::Keyword(t) if !t.trim().is_empty() => t.trim().to_string(),
                Input::Enter => {
                    let stem = match kind {
                        "linear" => "Distance",
                        "point" => "Position",
                        _ => "Visibility",
                    };
                    let (b, _) = editing(s).map_err(EngineError::Other)?;
                    author::free_label(s.doc()?, &b, stem)
                }
                _ => return Ok(Step::Continue),
            });
            return if kind == "linear" { Ok(Step::Continue) } else { self.finish(s) };
        }
        match self.values {
            None => {
                let k = match &i {
                    Input::Enter => "n".to_string(),
                    Input::Keyword(k) | Input::Text(k) => k.trim().to_ascii_lowercase(),
                    _ => return Ok(Step::Continue),
                };
                match k.chars().next() {
                    Some('l') => self.values = Some("list"),
                    Some('i') => self.values = Some("increment"),
                    _ => return self.finish(s),
                }
                Ok(Step::Continue)
            }
            Some("list") => {
                let Input::Text(t) = i else { return Ok(Step::Continue) };
                let list: Option<Vec<f64>> = t.split([',', ';', ' ']).filter(|x| !x.trim().is_empty()).map(crate::units::parse_distance).collect();
                match list.filter(|l| !l.is_empty() && l.iter().all(|v| *v > 0.0)) {
                    Some(l) => {
                        self.numbers = l;
                        self.finish(s)
                    }
                    None => {
                        s.echo("Enter positive distances separated by commas.");
                        Ok(Step::Continue)
                    }
                }
            }
            Some(_) => {
                let v = match i {
                    Input::Text(t) | Input::Keyword(t) => crate::units::parse_distance(&t),
                    Input::Enter if !self.numbers.is_empty() => return self.finish(s),
                    _ => return Ok(Step::Continue),
                };
                match v.filter(|v| v.is_finite()) {
                    Some(v) => self.numbers.push(v),
                    None => s.echo("Requires a number."),
                }
                if self.numbers.len() == 3 { self.finish(s) } else { Ok(Step::Continue) }
            }
        }
    }
}

/// BACTION: the type, the parameter it follows (and which of a linear parameter's points), the
/// stretch frame, then the objects.
#[derive(Default)]
struct ActionM {
    kind: Option<&'static str>,
    parameter: Option<String>,
    /// A linear parameter's point: `Some(true)` the base point.
    base_point: Option<bool>,
    frame: Vec<Vec2>,
    sel: Option<SelectPhase>,
}

impl ActionM {
    fn is_linear(&self, s: &Session) -> bool {
        let Ok((block, _)) = editing(s) else { return false };
        let Some(name) = &self.parameter else { return false };
        s.doc().ok().and_then(|d| dynamic_block(d, &block)).is_some_and(|m| {
            m.parameters
                .iter()
                .any(|p| matches!(p.kind, ParameterKind::Linear { .. }) && p.kind.label().is_some_and(|l| l.eq_ignore_ascii_case(name)))
        })
    }
}

impl Interactive for ActionM {
    fn name(&self) -> &'static str {
        "BACTION"
    }
    fn begin(&mut self, s: &mut Session) -> Result<Step> {
        let (block, _) = editing(s).map_err(EngineError::Other)?;
        if followed(s, &block).is_empty() {
            return Err(EngineError::Other("The block has no linear or point parameter; add one with BPARAMETER first.".into()));
        }
        Ok(Step::Continue)
    }
    fn prompt(&self, s: &Session) -> Prompt {
        if self.kind.is_none() {
            return Prompt::new("Enter action type", KW).kw(&["Stretch", "Move"]).default("Stretch");
        }
        if self.parameter.is_none() {
            let names = editing(s).map(|(b, _)| followed(s, &b)).unwrap_or_default();
            let args = vec![("names", PromptArg::Text(names.join(", ")))];
            return Prompt::tf("Enter the parameter it follows ({names})", args, Accept::TEXT).default(names.first().cloned().unwrap_or_default());
        }
        if self.base_point.is_none() && self.is_linear(s) {
            return Prompt::new("Specify parameter point to associate with action", KW).kw(&["Base", "End"]).default("End");
        }
        if self.kind == Some("stretch") {
            match self.frame.len() {
                0 => return Prompt::new("Specify first corner of stretch frame", Accept::POINT),
                1 => return Prompt::new("Specify opposite corner", Accept::POINT).corner(self.frame[0]),
                _ => {}
            }
        }
        self.sel.as_ref().map_or_else(|| SelectPhase::default().prompt(), SelectPhase::prompt)
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        if matches!(i, Input::Cancel) {
            return Ok(Step::Cancel);
        }
        if self.kind.is_none() {
            let k = match &i {
                Input::Enter => "s".to_string(),
                Input::Keyword(k) | Input::Text(k) => k.trim().to_ascii_lowercase(),
                _ => return Ok(Step::Continue),
            };
            self.kind = match k.chars().next() {
                Some('s') => Some("stretch"),
                Some('m') => Some("move"),
                _ => {
                    s.echo("Enter Stretch or Move.");
                    return Ok(Step::Continue);
                }
            };
            return Ok(Step::Continue);
        }
        if self.parameter.is_none() {
            let (block, _) = editing(s).map_err(EngineError::Other)?;
            let names = followed(s, &block);
            let typed = match &i {
                Input::Enter => names.first().cloned().unwrap_or_default(),
                Input::Keyword(t) | Input::Text(t) => t.trim().to_string(),
                _ => return Ok(Step::Continue),
            };
            match names.iter().find(|n| n.eq_ignore_ascii_case(&typed)) {
                Some(n) => self.parameter = Some(n.clone()),
                None => s.echo(format!("No parameter \"{typed}\" for actions. Enter one of: {}", names.join(", "))),
            }
            return Ok(Step::Continue);
        }
        if self.base_point.is_none() && self.is_linear(s) {
            self.base_point = Some(match &i {
                Input::Keyword(k) | Input::Text(k) => k.trim().to_ascii_lowercase().starts_with('b'),
                _ => false,
            });
            return Ok(Step::Continue);
        }
        if self.kind == Some("stretch") && self.frame.len() < 2 {
            match i {
                Input::Point(p) => self.frame.push(p),
                Input::Enter => return Ok(Step::Cancel),
                _ => {}
            }
            return Ok(Step::Continue);
        }
        let sel = self.sel.get_or_insert_with(SelectPhase::default);
        let hs = match sel.feed(s, &i)? {
            SelOutcome::More => return Ok(Step::Continue),
            SelOutcome::Empty => return Ok(Step::Cancel),
            SelOutcome::Done(hs) => hs,
        };
        let mut p = json!({
            "type": self.kind,
            "parameter": self.parameter,
            "point": if self.base_point == Some(true) { "base" } else { "end" },
            "handles": hs.iter().map(|h| h.hex()).collect::<Vec<_>>(),
        });
        if self.frame.len() == 2 {
            p["frame"] = json!(self.frame.iter().map(|q| [q.x, q.y]).collect::<Vec<_>>());
        }
        s.set_selection(Vec::new());
        run_baction(s, &p).map(|_| Step::Done)
    }
}

/// BVSTATE: New, Set, Rename or Delete, then the names.
#[derive(Default)]
struct StateM {
    op: Option<&'static str>,
    name: Option<String>,
}

impl Interactive for StateM {
    fn name(&self) -> &'static str {
        "BVSTATE"
    }
    fn begin(&mut self, s: &mut Session) -> Result<Step> {
        if let Ok(v) = state_list(s) {
            let names: Vec<&str> = v["states"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            s.echo(format!("Visibility states: {} (current: {})", names.join(", "), v["current"].as_str().unwrap_or_default()));
        }
        Ok(Step::Continue)
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        match (self.op, &self.name) {
            (None, _) => Prompt::new("Enter an option", KW).kw(&["New", "Set", "Rename", "Delete"]).default("Set"),
            (Some("new"), None) => Prompt::new("Enter new state name", Accept::TEXT),
            (Some("new"), Some(_)) => Prompt::new("Objects in the new state", KW).kw(&["Current", "Show all", "Hide all"]).default("Current"),
            (Some("rename"), Some(_)) => Prompt::new("Enter new name", Accept::TEXT),
            (Some(_), _) => Prompt::new("Enter state name", Accept::TEXT),
        }
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        let text = match i {
            Input::Cancel => return Ok(Step::Cancel),
            Input::Enter => String::new(),
            Input::Keyword(t) | Input::Text(t) => t.trim().to_string(),
            _ => return Ok(Step::Continue),
        };
        let Some(op) = self.op else {
            self.op = match text.to_ascii_lowercase().chars().next() {
                Some('n') => Some("new"),
                Some('r') => Some("rename"),
                Some('d') => Some("delete"),
                Some('s') | None => Some("set"),
                _ => {
                    s.echo("Enter New, Set, Rename or Delete.");
                    return Ok(Step::Continue);
                }
            };
            return Ok(Step::Continue);
        };
        let Some(name) = self.name.clone() else {
            if text.is_empty() {
                return Ok(Step::Cancel);
            }
            if op == "set" || op == "delete" {
                return run_bvstate(s, &json!({ "op": op, "name": text })).map(|_| Step::Done);
            }
            self.name = Some(text);
            return Ok(Step::Continue);
        };
        let p = match op {
            "new" => {
                let visibility = match text.to_ascii_lowercase().as_str() {
                    t if t.starts_with('s') => "show",
                    t if t.starts_with('h') => "hide",
                    _ => "current",
                };
                json!({ "op": "new", "name": name, "visibility": visibility })
            }
            _ if text.is_empty() => return Ok(Step::Cancel),
            _ => json!({ "op": "rename", "name": name, "newName": text }),
        };
        run_bvstate(s, &p).map(|_| Step::Done)
    }
}

/// BVHIDE / BVSHOW: the objects to hide or show in the current state.
struct ShowM {
    show: bool,
    sel: Option<SelectPhase>,
}

impl Interactive for ShowM {
    fn name(&self) -> &'static str {
        if self.show { "BVSHOW" } else { "BVHIDE" }
    }
    fn begin(&mut self, s: &mut Session) -> Result<Step> {
        if self.show {
            // The hidden objects can't be picked: show them all, as BVSHOW does for a selection
            // that has none of them.
            return run_bvshow(s, &json!({})).map(|_| Step::Done);
        }
        let sel = SelectPhase::begin(s);
        if sel.done {
            let hs = s.selection();
            return run_bvhide(s, &json!({ "handles": hs.iter().map(|h| h.hex()).collect::<Vec<_>>() })).map(|_| Step::Done);
        }
        self.sel = Some(sel);
        Ok(Step::Continue)
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        self.sel.as_ref().map_or_else(|| SelectPhase::default().prompt(), SelectPhase::prompt)
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        if matches!(i, Input::Cancel) {
            return Ok(Step::Cancel);
        }
        let sel = self.sel.get_or_insert_with(SelectPhase::default);
        match sel.feed(s, &i)? {
            SelOutcome::More => Ok(Step::Continue),
            SelOutcome::Empty => Ok(Step::Done),
            SelOutcome::Done(hs) => run_bvhide(s, &json!({ "handles": hs.iter().map(|h| h.hex()).collect::<Vec<_>>() })).map(|_| Step::Done),
        }
    }
}
