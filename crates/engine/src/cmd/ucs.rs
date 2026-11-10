//! UCS (UbotCAD V5.8.1 #26): set the user coordinate system of the space being drawn in: World,
//! a new origin and X axis, turned about Z, lined up with an object, the previous one, and named
//! ones saved, restored and deleted. CADCraft draws in the plan, so the 3D options (X, Y, ZAxis,
//! Face, View) are left out. See [`crate::ucs`] for what the UCS changes.

use std::sync::Arc;

use cadcraft_doc::{Drawing, EntityKind, Space, Ucs};
use cadcraft_geom::Vec2;
use serde_json::{Value, json};

use super::*;
use crate::ucs::{self, Frame, MAX_PREVIOUS};
use crate::{Accept, Input, Interactive, Prompt, Result, Session, Step};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("ucs", "UCS", run_ucs)
            .menu(&["Tools", "New UCS"])
            .params(
                "{option?: world|origin|z|object|previous|save|restore|delete|list (default world; origin when `origin` is given), \
                 origin?: [x,y] (world), xPoint?: [x,y] (a world point on the new X axis), angle? (degrees about the current \
                 origin, for z), handle? (object: lined up with a line, polyline, arc, circle, text or block), name? (save, \
                 restore, delete)} → {name, origin, angle}",
            )
            .interactive(|_| Ok(Box::new(UcsM::default()))),
        CommandSpec::new("ucsicon", "UCS Icon", run_ucsicon)
            .params("{option?: on|off|origin|noorigin (no option: report)} → {value} (UCSICON: 1 shown, 2 at the UCS origin)")
            .transparent()
            .interactive(|_| Ok(Box::new(UcsiconM))),
    ]
}

/// UCSICON (bit 1: the icon is shown, bit 2: it sits at the UCS origin when that is on screen,
/// otherwise in the lower-left corner), kept with the drawing as AutoCAD does.
fn run_ucsicon(s: &mut Session, p: &Value) -> Result<Value> {
    let current = s.doc()?.header.i64("UCSICON", 1);
    let value = match p.get("option").and_then(Value::as_str).map(|o| o.trim().to_ascii_lowercase()) {
        None => current,
        Some(o) => match o.as_str() {
            "on" => current | 1,
            "off" => current & !1,
            "origin" | "or" => current | 2,
            "noorigin" | "n" => current & !2,
            _ => return Err(bad("ucsicon", "`option` must be on, off, origin or noorigin")),
        },
    };
    if value != current {
        s.doc_mut()?.header.set_i64("UCSICON", value);
    }
    Ok(json!({ "value": value }))
}

/// Typed UCSICON: "Enter an option [ON/OFF/Noorigin/ORigin] <ON>:".
struct UcsiconM;

impl Interactive for UcsiconM {
    fn name(&self) -> &'static str {
        "UCSICON"
    }
    fn prompt(&self, s: &Session) -> Prompt {
        let on = s.doc().map(|d| d.header.i64("UCSICON", 1) & 1 != 0).unwrap_or(true);
        Prompt::new("Enter an option", Accept::TEXT).kw(&["ON", "OFF", "Noorigin", "ORigin"]).default(if on { "ON" } else { "OFF" })
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        let option = match i {
            Input::Enter | Input::Cancel => return Ok(Step::Done),
            Input::Keyword(k) | Input::Text(k) => k.trim().to_ascii_lowercase(),
            _ => return Ok(Step::Continue),
        };
        match run_ucsicon(s, &json!({ "option": option })) {
            Ok(_) => Ok(Step::Done),
            Err(_) => {
                s.echo("Invalid option keyword.");
                Ok(Step::Continue)
            }
        }
    }
}

/// The current UCS as the command reports it.
fn report(s: &Session) -> Result<Value> {
    let d = s.doc()?;
    let space = s.space();
    let f = ucs::current(d, &space);
    Ok(json!({ "name": shown_name(d, &space), "origin": [f.origin.x, f.origin.y], "angle": f.angle.to_degrees() }))
}

/// The name AutoCAD shows for the current UCS: `*WORLD*`, its name, or `*NO NAME*`.
fn shown_name(d: &Drawing, space: &Space) -> String {
    let name = ucs::current_name(d, space);
    if !name.is_empty() {
        name
    } else if ucs::current(d, space).is_world() {
        "*WORLD*".into()
    } else {
        "*NO NAME*".into()
    }
}

/// Make `f` the current UCS (named `name`), remembering the one it replaces for Previous.
fn change(s: &mut Session, f: Frame, name: &str) -> Result<()> {
    if !(f.origin.is_finite() && f.angle.is_finite()) {
        return Err(EngineError::Other("The coordinate system can't be set there.".into()));
    }
    let space = s.space();
    let st = s.state_mut()?;
    let (old, old_name) = (ucs::current(&st.doc, &space), ucs::current_name(&st.doc, &space));
    if old == f && old_name == name {
        return Ok(());
    }
    st.ucs_previous.push((space.clone(), old, old_name));
    let n = st.ucs_previous.iter().filter(|(sp, ..)| *sp == space).count();
    if n > MAX_PREVIOUS
        && let Some(i) = st.ucs_previous.iter().position(|(sp, ..)| *sp == space)
    {
        st.ucs_previous.remove(i);
    }
    ucs::set_current(Arc::make_mut(&mut st.doc), &space, f, name);
    Ok(())
}

/// Go back to the UCS before the last change in this space.
fn previous(s: &mut Session) -> Result<()> {
    let space = s.space();
    let st = s.state_mut()?;
    let Some(i) = st.ucs_previous.iter().rposition(|(sp, ..)| *sp == space) else {
        return Err(EngineError::Other("No previous UCS.".into()));
    };
    let (_, f, name) = st.ucs_previous.remove(i);
    ucs::set_current(Arc::make_mut(&mut st.doc), &space, f, &name);
    Ok(())
}

/// The UCS lined up with an object, as UCS OBject: a line or polyline from its start along its
/// first segment, an arc or circle from its centre (an arc's X axis through its start), text and
/// blocks at their insertion point along their rotation.
fn object_frame(k: &EntityKind) -> Option<Frame> {
    Some(match k {
        EntityKind::Line(l) => Frame::along(l.a.xy(), l.b.xy() - l.a.xy()),
        EntityKind::LwPolyline(p) => {
            let first = p.vertices.first()?.p;
            let next = p.vertices.iter().map(|v| v.p).find(|v| !v.near(first, 1e-12)).unwrap_or(first + Vec2::X);
            Frame::along(first, next - first)
        }
        EntityKind::Arc(a) => Frame::along(a.center.xy(), Vec2::from_angle(a.start)),
        EntityKind::Circle(c) => Frame::along(c.center.xy(), Vec2::X),
        EntityKind::Point(p) => Frame::along(p.p.xy(), Vec2::X),
        EntityKind::Text(t) => Frame { origin: t.insert.xy(), angle: t.rotation },
        EntityKind::MText(m) => Frame { origin: m.insert.xy(), angle: m.rotation },
        EntityKind::Insert(i) => Frame { origin: i.insert.xy(), angle: i.rotation },
        _ => return None,
    })
    .filter(|f| f.origin.is_finite() && f.angle.is_finite())
}

fn save(s: &mut Session, name: &str) -> Result<()> {
    let name = name.trim();
    if !ucs::valid_name(name) {
        return Err(EngineError::Other(format!("Invalid UCS name \"{name}\".")));
    }
    let space = s.space();
    let d = s.doc_mut()?;
    let f = ucs::current(d, &space);
    let u = f.named(name);
    match d.ucss.iter_mut().find(|x| x.name.eq_ignore_ascii_case(name)) {
        Some(x) => *x = Ucs { name: x.name.clone(), ..u },
        None => d.ucss.push(u),
    }
    let saved = ucs::find(d, name).map(|u| u.name.clone()).unwrap_or_default();
    ucs::set_current(d, &space, f, &saved);
    Ok(())
}

fn restore(s: &mut Session, name: &str) -> Result<()> {
    let d = s.doc()?;
    let Some(u) = ucs::find(d, name) else {
        return Err(EngineError::Other(format!("Cannot find UCS \"{}\".", name.trim())));
    };
    let (f, name) = (Frame::of_named(u), u.name.clone());
    change(s, f, &name)
}

/// Delete the named coordinate systems in `names` (comma-separated); returns how many went.
fn delete(s: &mut Session, names: &str) -> Result<usize> {
    let space = s.space();
    let d = s.doc_mut()?;
    let mut n = 0;
    for name in names.split(',').map(str::trim).filter(|n| !n.is_empty()) {
        let before = d.ucss.len();
        d.ucss.retain(|u| !u.name.eq_ignore_ascii_case(name));
        n += before - d.ucss.len();
        if ucs::current_name(d, &space).eq_ignore_ascii_case(name) {
            let f = ucs::current(d, &space);
            ucs::set_current(d, &space, f, "");
        }
    }
    Ok(n)
}

/// The UCS ? listing: the current one, then each named one.
fn listing(s: &Session) -> Result<String> {
    let d = s.doc()?;
    let space = s.space();
    let mut t = format!("Current UCS name:  {}", shown_name(d, &space));
    if d.ucss.is_empty() {
        t.push_str("\nNo named UCSs.");
    }
    for u in &d.ucss {
        let f = Frame::of_named(u);
        t.push_str(&format!(
            "\n{}  Origin = <{}, {}>, X Axis angle = {}",
            u.name,
            fmt(d, f.origin.x),
            fmt(d, f.origin.y),
            crate::units::format_angle(f.angle, d.header.i64("AUNITS", 0), d.header.i64("AUPREC", 0))
        ));
    }
    Ok(t)
}

fn fmt(d: &Drawing, v: f64) -> String {
    crate::units::format_distance(v, d.header.i64("LUNITS", 2), d.header.i64("LUPREC", 4))
}

fn run_ucs(s: &mut Session, p: &Value) -> Result<Value> {
    let origin = point_param(p, "origin");
    let default = if origin.is_some() { "origin" } else { "world" };
    let option = str_param(p, "option").unwrap_or(default).trim().to_ascii_lowercase();
    let name = || str_param(p, "name").map(str::to_string).ok_or_else(|| bad("ucs", "`name` is required"));
    let mut message = None;
    match option.as_str() {
        "world" | "w" => change(s, Frame::WORLD, "")?,
        "origin" | "o" | "3point" | "3" => {
            let cur = s.ucs();
            let o = origin.unwrap_or(cur.origin);
            let f = match point_param(p, "xPoint") {
                Some(x) if !x.near(o, 1e-12) => Frame::along(o, x - o),
                Some(_) => return Err(bad("ucs", "`xPoint` must differ from the origin")),
                None => Frame { origin: o, angle: cur.angle },
            };
            change(s, f, "")?;
        }
        "z" => {
            let a = p.get("angle").and_then(Value::as_f64).unwrap_or(90.0).to_radians();
            let cur = s.ucs();
            change(s, Frame { origin: cur.origin, angle: cadcraft_geom::norm_angle(cur.angle + a) }, "")?;
        }
        "object" | "ob" => {
            let h = p.get("handle").and_then(super::curves::handle_value).ok_or_else(|| bad("ucs", "`handle` is required"))?;
            let f = s.doc()?.entity(h).and_then(|e| object_frame(&e.kind));
            let f = f.ok_or_else(|| EngineError::Other("Can't line the UCS up with that object.".into()))?;
            change(s, f, "")?;
        }
        "previous" | "p" => previous(s)?,
        "save" | "s" => save(s, &name()?)?,
        "restore" | "r" => restore(s, &name()?)?,
        "delete" | "d" => {
            let n = delete(s, &name()?)?;
            message = Some(format!("Deleted {n} UCS(s)."));
        }
        "list" | "?" => message = Some(listing(s)?),
        other => return Err(bad("ucs", format!("unknown option `{other}`"))),
    }
    let mut r = report(s)?;
    let message = message.unwrap_or_else(|| format!("Current ucs name:  {}", r["name"].as_str().unwrap_or_default()));
    r["message"] = json!(message);
    Ok(r)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NamedOp {
    Restore,
    Save,
    Delete,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Stage {
    #[default]
    Start,
    XAxis(Vec2),
    Named,
    Name(NamedOp),
    Object,
    Z,
}

#[derive(Default)]
struct UcsM {
    stage: Stage,
    told: bool,
}

impl UcsM {
    /// Run the parametric command and echo what it says.
    fn run(s: &mut Session, p: Value) -> Result<Step> {
        let r = run_ucs(s, &p)?;
        if let Some(m) = r["message"].as_str() {
            s.echo(m.to_string());
        }
        Ok(Step::Done)
    }
}

impl Interactive for UcsM {
    fn name(&self) -> &'static str {
        "UCS"
    }
    fn prompt(&self, s: &Session) -> Prompt {
        match self.stage {
            Stage::Start => Prompt::new("Specify origin of UCS", Accept::POINT).kw(&["Named", "Object", "Previous", "World", "Z"]).default("World"),
            Stage::XAxis(o) => Prompt::new("Specify point on X-axis or <Accept>", Accept::POINT).base(o),
            Stage::Named => Prompt::new("Enter an option", Accept::TEXT).kw(&["Restore", "Save", "Delete", "?"]),
            Stage::Name(NamedOp::Restore) => Prompt::new("Enter name of UCS to restore", Accept::TEXT).kw(&["?"]),
            Stage::Name(NamedOp::Save) => Prompt::new("Enter name to save current UCS", Accept::TEXT).kw(&["?"]),
            Stage::Name(NamedOp::Delete) => Prompt::new("Enter UCS name(s) to delete <none>", Accept::TEXT),
            Stage::Object => Prompt::new("Select object to align UCS", Accept::SELECT),
            Stage::Z => Prompt::new("Specify rotation angle about Z axis", Accept::POINT_OR_NUMBER).default("90").base(s.ucs().origin),
        }
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        if !self.told {
            self.told = true;
            let name = s.doc().map(|d| shown_name(d, &s.space())).unwrap_or_default();
            s.echo(format!("Current ucs name:  {name}"));
        }
        if matches!(i, Input::Cancel) {
            return Ok(Step::Done);
        }
        let kw = match &i {
            Input::Keyword(k) | Input::Text(k) => k.trim().to_ascii_lowercase(),
            _ => String::new(),
        };
        match self.stage {
            Stage::Start => match i {
                Input::Point(o) => self.stage = Stage::XAxis(o),
                Input::Enter => return Self::run(s, json!({ "option": "world" })),
                _ => match kw.as_str() {
                    "world" | "w" => return Self::run(s, json!({ "option": "world" })),
                    "previous" | "p" => return Self::run(s, json!({ "option": "previous" })),
                    "named" | "na" | "n" => self.stage = Stage::Named,
                    "object" | "ob" => self.stage = Stage::Object,
                    "z" => self.stage = Stage::Z,
                    _ => s.echo("Invalid option keyword."),
                },
            },
            Stage::XAxis(o) => {
                let mut p = json!({ "option": "origin", "origin": [o.x, o.y] });
                match i {
                    Input::Point(x) if !x.near(o, 1e-12) => p["xPoint"] = json!([x.x, x.y]),
                    Input::Point(_) => {
                        s.echo("The X axis point must differ from the origin.");
                        return Ok(Step::Continue);
                    }
                    Input::Enter => {}
                    _ => return Ok(Step::Continue),
                }
                return Self::run(s, p);
            }
            Stage::Named => match kw.as_str() {
                "restore" | "r" => self.stage = Stage::Name(NamedOp::Restore),
                "save" | "s" => self.stage = Stage::Name(NamedOp::Save),
                "delete" | "d" => self.stage = Stage::Name(NamedOp::Delete),
                "?" => {
                    let t = listing(s)?;
                    s.echo(t);
                }
                _ if matches!(i, Input::Enter) => return Ok(Step::Done),
                _ => s.echo("Invalid option keyword."),
            },
            Stage::Name(op) => {
                let (Input::Keyword(t) | Input::Text(t)) = i else { return Ok(Step::Done) };
                if t.trim() == "?" {
                    let t = listing(s)?;
                    s.echo(t);
                    return Ok(Step::Continue);
                }
                let option = match op {
                    NamedOp::Restore => "restore",
                    NamedOp::Save => "save",
                    NamedOp::Delete => "delete",
                };
                match run_ucs(s, &json!({ "option": option, "name": t.trim() })) {
                    Ok(r) => {
                        if let Some(m) = r["message"].as_str() {
                            s.echo(m.to_string());
                        }
                        return Ok(Step::Done);
                    }
                    // A name that isn't there or can't be used: ask again, as AutoCAD.
                    Err(e) => s.echo(e.to_string()),
                }
            }
            Stage::Object => match i {
                Input::Pick(hs) => {
                    let Some(h) = hs.first().copied() else { return Ok(Step::Continue) };
                    match run_ucs(s, &json!({ "option": "object", "handle": h.hex() })) {
                        Ok(r) => {
                            if let Some(m) = r["message"].as_str() {
                                s.echo(m.to_string());
                            }
                            return Ok(Step::Done);
                        }
                        Err(e) => s.echo(e.to_string()),
                    }
                }
                Input::Enter => return Ok(Step::Done),
                _ => s.echo("*Invalid selection*"),
            },
            Stage::Z => {
                let a = match i {
                    Input::Enter => Some(std::f64::consts::FRAC_PI_2),
                    // A picked point gives the angle from the UCS's X axis.
                    Input::Point(p) => {
                        let f = s.ucs();
                        Some(f.to_local(p).angle())
                    }
                    Input::Text(t) | Input::Keyword(t) => s.angle_settings().rotation(&t).filter(|a| a.is_finite()),
                    _ => return Ok(Step::Continue),
                };
                let Some(a) = a else {
                    s.echo("Requires an angle or point.");
                    return Ok(Step::Continue);
                };
                return Self::run(s, json!({ "option": "z", "angle": a.to_degrees() }));
            }
        }
        Ok(Step::Continue)
    }
}
