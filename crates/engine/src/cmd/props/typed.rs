//! Command-line forms that AutoLISP routines drive with `(command …)`: CHANGE and CHPROP,
//! -STYLE, -DIMSTYLE and COLOR, with the prompts, defaults and answers of AutoCAD 2025
//! (`docs/master-v2/oracle/cmd`).

use cadcraft_color::{Color, Rgb};
use cadcraft_doc::{EntityKind, Handle};
use cadcraft_geom::{Vec2, Vec3};
use serde_json::{Value, json};

use super::super::machines::{SelOutcome, SelectPhase};
use super::*;
use crate::{Accept, EngineError, Input, Interactive, Prompt, Result, Session, Step};

/// The text of an input that is not a point or a pick (Enter is empty).
fn text_of(i: &Input) -> Option<String> {
    match i {
        Input::Text(t) | Input::Keyword(t) => Some(t.trim().to_string()),
        Input::Enter => Some(String::new()),
        _ => None,
    }
}

/// A colour as AutoCAD's prompts show it: `BYLAYER`, `2 (yellow)`, `34`, `10,20,30`.
pub(crate) fn color_label(c: Color) -> String {
    match c {
        Color::ByLayer => "BYLAYER".into(),
        Color::ByBlock => "BYBLOCK".into(),
        Color::Index(i @ 1..=7) => format!("{i} ({})", Color::Index(i).name().to_ascii_lowercase()),
        Color::Index(i) => i.to_string(),
        Color::True(Rgb(r, g, b)) => format!("{r},{g},{b}"),
    }
}

/// A typed colour: a name, ACI number (0 = BYBLOCK, 256 = BYLAYER) or `r,g,b`.
fn typed_color(t: &str) -> Option<Color> {
    let t = t.trim();
    Color::parse(t.strip_prefix("RGB:").or_else(|| t.strip_prefix("rgb:")).unwrap_or(t))
}

fn four(v: f64) -> String {
    format!("{v:.4}")
}

fn angle_label(s: &Session, a: f64) -> String {
    let (aunits, auprec) = s.doc().map(|d| (d.header.i64("AUNITS", 0), d.header.i64("AUPREC", 0))).unwrap_or((0, 0));
    crate::units::format_angle(a, aunits, auprec)
}

// ---------------------------------------------------------------------------------------------
// CHANGE / CHPROP

#[derive(Clone, Copy, Debug, PartialEq)]
enum Prop {
    Color,
    Elev,
    Layer,
    Ltype,
    Ltscale,
    Lweight,
    Thickness,
    Transparency,
    Material,
    Annotative,
}

const PROP_KEYWORDS: [&str; 10] = ["Color", "Elev", "LAyer", "LType", "ltScale", "LWeight", "Thickness", "TRansparency", "Material", "Annotative"];

/// What a CHANGE change point asks about the object being edited.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Edit {
    TextPoint,
    TextStyle,
    TextHeight,
    TextRotation,
    TextValue,
    CircleRadius,
    BlockPoint,
    BlockRotation,
}

enum ChStage {
    Select(SelectPhase),
    Point,
    Prop,
    Value(Prop),
    TrueColor,
    Edit(Edit),
}

/// CHANGE (`chprop` false: change point or Properties) and CHPROP (properties only).
pub(super) struct ChangeM {
    chprop: bool,
    stage: ChStage,
    hs: Vec<Handle>,
    /// The change point (CHANGE): line ends move to it; circles pass through it.
    point: Option<Vec2>,
    /// Objects still to edit after the change point (text, circles, block references).
    queue: Vec<Handle>,
}

impl ChangeM {
    pub(super) fn new(chprop: bool) -> Self {
        ChangeM { chprop, stage: ChStage::Select(SelectPhase::default()), hs: Vec::new(), point: None, queue: Vec::new() }
    }

    fn after_select(&mut self, s: &mut Session, hs: Vec<Handle>) -> Step {
        // The objects picked at the prompt don't stay selected afterwards.
        s.set_selection(Vec::new());
        if hs.is_empty() {
            return Step::Done;
        }
        self.hs = hs;
        self.stage = if self.chprop { ChStage::Prop } else { ChStage::Point };
        Step::Continue
    }

    fn first(&self, s: &Session) -> Option<cadcraft_doc::Entity> {
        let d = s.doc().ok()?;
        self.hs.iter().find_map(|h| d.entity(*h).map(|e| e.as_ref().clone()))
    }

    fn each(&self, s: &mut Session, f: impl Fn(&mut cadcraft_doc::Entity)) -> Result<()> {
        let d = s.doc_mut()?;
        for h in &self.hs {
            let _ = d.modify_entity(*h, &f);
        }
        Ok(())
    }

    fn set_prop(&mut self, s: &mut Session, p: Prop, t: &str) -> Result<bool> {
        match p {
            Prop::Color => {
                let Some(c) = typed_color(t) else {
                    s.echo("A color number or standard color name is required.");
                    return Ok(false);
                };
                self.each(s, |e| e.common.color = c)?;
            }
            Prop::Layer => {
                let d = s.doc_mut()?;
                let Some(name) = d.layer(t).map(|l| l.name.clone()) else {
                    s.echo(format!("Cannot find layer \"{t}\"."));
                    return Ok(false);
                };
                self.each(s, |e| e.common.layer = name.clone())?;
            }
            Prop::Ltype => {
                let d = s.doc()?;
                let name = if t.eq_ignore_ascii_case("bylayer") {
                    "ByLayer".to_string()
                } else if t.eq_ignore_ascii_case("byblock") {
                    "ByBlock".to_string()
                } else if let Some(lt) = d.linetype(t) {
                    lt.name.clone()
                } else {
                    s.echo(format!("Linetype \"{t}\" not found.  Use LINETYPE command to load it."));
                    return Ok(false);
                };
                self.each(s, |e| e.common.linetype = name.clone())?;
            }
            Prop::Lweight => {
                let Some(lw) = super::super::layer::parse_lw(&json!(t)) else {
                    s.echo("Invalid lineweight.");
                    return Ok(false);
                };
                self.each(s, |e| e.common.lineweight = lw)?;
            }
            Prop::Transparency => {
                let Some(tr) = parse_transparency(&json!(t)) else {
                    s.echo("Value must be ByLayer, ByBlock or between 0 and 90.");
                    return Ok(false);
                };
                self.each(s, |e| e.common.transparency = tr)?;
            }
            Prop::Ltscale | Prop::Thickness | Prop::Elev => {
                let Some(v) = crate::units::parse_distance(t).filter(|v| v.is_finite()) else {
                    s.echo("Requires numeric value.");
                    return Ok(false);
                };
                match p {
                    Prop::Ltscale if v <= 0.0 => {
                        s.echo("Value must be positive and nonzero.");
                        return Ok(false);
                    }
                    Prop::Ltscale => self.each(s, |e| e.common.ltscale = v)?,
                    Prop::Thickness => self.each(s, |e| e.common.thickness = v)?,
                    _ => self.each(s, |e| set_elevation(&mut e.kind, v))?,
                }
            }
            Prop::Material | Prop::Annotative => {}
        }
        Ok(true)
    }

    /// The change point (or none) given: move line ends, then edit the rest one by one.
    fn change_point(&mut self, s: &mut Session, p: Option<Vec2>) -> Result<Step> {
        self.point = p;
        let d = s.doc()?;
        let single = self.hs.len() == 1;
        let mut lines = Vec::new();
        self.queue.clear();
        for h in &self.hs {
            match d.entity(*h).map(|e| &e.kind) {
                Some(EntityKind::Line(_)) => lines.push(*h),
                Some(EntityKind::Circle(_)) if single && p.is_some() => lines.push(*h),
                Some(EntityKind::Text(_) | EntityKind::Circle(_) | EntityKind::Insert(_)) => self.queue.push(*h),
                _ => {}
            }
        }
        if let Some(p) = p {
            let d = s.doc_mut()?;
            for h in lines {
                let _ = d.modify_entity(h, |e| match &mut e.kind {
                    EntityKind::Line(l) => {
                        let end = if l.a.xy().dist(p) <= l.b.xy().dist(p) { &mut l.a } else { &mut l.b };
                        end.x = p.x;
                        end.y = p.y;
                    }
                    EntityKind::Circle(c) => c.radius = c.center.xy().dist(p).max(1e-9),
                    _ => {}
                });
            }
        }
        self.queue.reverse();
        self.next_object(s)
    }

    fn next_object(&mut self, s: &mut Session) -> Result<Step> {
        let Some(h) = self.queue.last().copied() else { return Ok(Step::Done) };
        let edit = match s.doc()?.entity(h).map(|e| &e.kind) {
            Some(EntityKind::Text(_)) => Edit::TextPoint,
            Some(EntityKind::Circle(_)) => Edit::CircleRadius,
            _ => Edit::BlockPoint,
        };
        if self.point.is_some() && edit != Edit::BlockPoint {
            s.echo("Change point ignored");
        }
        self.stage = ChStage::Edit(edit);
        Ok(Step::Continue)
    }

    fn current(&self, s: &Session) -> Option<cadcraft_doc::Entity> {
        self.queue.last().and_then(|h| s.doc().ok()?.entity(*h).map(|e| e.as_ref().clone()))
    }

    fn edit_prompt(&self, s: &Session, e: Edit) -> Prompt {
        let cur = self.current(s).map(|e| e.kind);
        let text = match &cur {
            Some(EntityKind::Text(t)) => Some(t.clone()),
            _ => None,
        };
        match e {
            Edit::TextPoint => Prompt::new("Specify new text insertion point", Accept::POINT).default("no change"),
            Edit::TextStyle => Prompt::new("Enter new text style", Accept::TEXT).default(text.map(|t| t.style).unwrap_or_default()),
            Edit::TextHeight => Prompt::new("Specify new height", Accept::POINT_OR_NUMBER)
                .default(four(text.as_ref().map(|t| t.height).unwrap_or(0.0)))
                .base_opt(text.as_ref().map(|t| t.insert.xy())),
            Edit::TextRotation => Prompt::new("Specify new rotation angle", Accept::POINT_OR_NUMBER)
                .default(angle_label(s, text.as_ref().map(|t| t.rotation).unwrap_or(0.0)))
                .base_opt(text.as_ref().map(|t| t.insert.xy())),
            Edit::TextValue => Prompt::new("Enter new text", Accept::TEXT).default(text.map(|t| t.value).unwrap_or_default()),
            Edit::CircleRadius => {
                let c = match &cur {
                    Some(EntityKind::Circle(c)) => Some(c.center.xy()),
                    _ => None,
                };
                Prompt::new("Specify new circle radius", Accept::POINT_OR_NUMBER).default("no change").base_opt(c).distance()
            }
            Edit::BlockPoint => Prompt::new("Specify new block insertion point", Accept::POINT).default("no change"),
            Edit::BlockRotation => {
                let r = match &cur {
                    Some(EntityKind::Insert(i)) => i.rotation,
                    _ => 0.0,
                };
                Prompt::new("Specify new block rotation angle", Accept::POINT_OR_NUMBER).default(angle_label(s, r))
            }
        }
    }

    fn edit_input(&mut self, s: &mut Session, e: Edit, i: Input) -> Result<Step> {
        let Some(h) = self.queue.last().copied() else { return Ok(Step::Done) };
        let base = self.current(s).and_then(|e| match e.kind {
            EntityKind::Text(t) => Some(t.insert.xy()),
            EntityKind::Insert(b) => Some(b.insert.xy()),
            EntityKind::Circle(c) => Some(c.center.xy()),
            _ => None,
        });
        let enter = matches!(i, Input::Enter);
        let angles = s.angle_settings();
        let d = s.doc_mut()?;
        let next = match e {
            Edit::TextPoint | Edit::BlockPoint => {
                if let Input::Point(p) = i {
                    let _ = d.modify_entity(h, |en| match &mut en.kind {
                        EntityKind::Text(t) => {
                            let delta = Vec3::new(p.x - t.insert.x, p.y - t.insert.y, 0.0);
                            t.insert = t.insert + delta;
                            if let Some(a) = &mut t.align_pt {
                                *a = *a + delta;
                            }
                        }
                        EntityKind::Insert(b) => {
                            let delta = Vec3::new(p.x - b.insert.x, p.y - b.insert.y, 0.0);
                            b.insert = b.insert + delta;
                            for a in &mut b.attribs {
                                a.text.insert = a.text.insert + delta;
                                if let Some(al) = &mut a.text.align_pt {
                                    *al = *al + delta;
                                }
                            }
                        }
                        _ => {}
                    });
                } else if !enter {
                    return Err(EngineError::Other("Requires a point.".into()));
                }
                Some(if e == Edit::TextPoint { Edit::TextStyle } else { Edit::BlockRotation })
            }
            Edit::TextStyle => {
                if let Some(t) = text_of(&i).filter(|t| !t.is_empty()) {
                    let Some(name) = d.text_style(&t).map(|st| st.name.clone()) else {
                        return Err(EngineError::Other(format!("Cannot find text style \"{t}\".")));
                    };
                    let _ = d.modify_entity(h, |en| {
                        if let EntityKind::Text(tx) = &mut en.kind {
                            tx.style = name.clone();
                        }
                    });
                }
                Some(Edit::TextHeight)
            }
            Edit::TextHeight | Edit::CircleRadius => {
                let v = match (&i, base) {
                    (Input::Point(p), Some(b)) => Some(b.dist(*p)),
                    (Input::Text(t), _) => Some(crate::units::parse_distance(t).ok_or_else(|| EngineError::Other("Requires numeric distance or second point.".into()))?),
                    _ => None,
                };
                if let Some(v) = v {
                    if v <= 0.0 || !v.is_finite() {
                        return Err(EngineError::Other("Value must be positive and nonzero.".into()));
                    }
                    let _ = d.modify_entity(h, |en| match &mut en.kind {
                        EntityKind::Text(t) => t.height = v,
                        EntityKind::Circle(c) => c.radius = v,
                        _ => {}
                    });
                }
                (e == Edit::TextHeight).then_some(Edit::TextRotation)
            }
            Edit::TextRotation | Edit::BlockRotation => {
                let a = match (&i, base) {
                    (Input::Point(p), Some(b)) => Some(b.angle_to(*p)),
                    (Input::Text(t), _) => Some(angles.direction(t).ok_or_else(|| EngineError::Other("Requires an angle.".into()))?),
                    _ => None,
                };
                if let Some(a) = a {
                    let _ = d.modify_entity(h, |en| match &mut en.kind {
                        EntityKind::Text(t) => t.rotation = a,
                        EntityKind::Insert(b) => b.rotation = a,
                        _ => {}
                    });
                }
                (e == Edit::TextRotation).then_some(Edit::TextValue)
            }
            Edit::TextValue => {
                if let Input::Text(t) | Input::Keyword(t) = i {
                    let _ = d.modify_entity(h, |en| {
                        if let EntityKind::Text(tx) = &mut en.kind {
                            tx.value = t.clone();
                        }
                    });
                }
                None
            }
        };
        match next {
            Some(n) => {
                self.stage = ChStage::Edit(n);
                Ok(Step::Continue)
            }
            None => {
                self.queue.pop();
                self.next_object(s)
            }
        }
    }
}

/// Move an object to elevation `z` (the Z of its points), as CHANGE Elev does for planar objects.
fn set_elevation(k: &mut EntityKind, z: f64) {
    match k {
        EntityKind::Line(l) => {
            l.a.z = z;
            l.b.z = z;
        }
        EntityKind::Circle(c) => c.center.z = z,
        EntityKind::Arc(a) => a.center.z = z,
        EntityKind::Text(t) => {
            t.insert.z = z;
            if let Some(a) = &mut t.align_pt {
                a.z = z;
            }
        }
        EntityKind::MText(m) => m.insert.z = z,
        EntityKind::Insert(i) => i.insert.z = z,
        EntityKind::Point(p) => p.p.z = z,
        _ => {}
    }
}

impl Interactive for ChangeM {
    fn name(&self) -> &'static str {
        if self.chprop { "CHPROP" } else { "CHANGE" }
    }
    fn begin(&mut self, s: &mut Session) -> Result<Step> {
        let sel = SelectPhase::begin(s);
        if sel.done {
            return Ok(self.after_select(s, sel.picked));
        }
        self.stage = ChStage::Select(sel);
        Ok(Step::Continue)
    }
    fn prompt(&self, s: &Session) -> Prompt {
        let first = self.first(s);
        let common = first.as_ref().map(|e| e.common.clone()).unwrap_or_default();
        match &self.stage {
            ChStage::Select(sel) => sel.prompt(),
            ChStage::Point => Prompt::new("Specify change point", Accept::POINT).kw(&["Properties"]),
            ChStage::Prop => Prompt::new("Enter property to change", Accept::TEXT).kw(&PROP_KEYWORDS),
            ChStage::Value(p) => match p {
                Prop::Color => Prompt::new("New color", Accept::TEXT).kw(&["Truecolor", "COlorbook"]).default(color_label(common.color)),
                Prop::Elev => Prompt::new("Specify new elevation", Accept::NUMBER).default(four(first.as_ref().map(|e| elevation(&e.kind)).unwrap_or(0.0))),
                Prop::Layer => Prompt::new("Enter new layer name", Accept::TEXT).default(common.layer),
                Prop::Ltype => Prompt::new("Enter new linetype name", Accept::TEXT).default(common.linetype),
                Prop::Ltscale => Prompt::new("Specify new linetype scale", Accept::NUMBER).default(four(common.ltscale)),
                Prop::Lweight => Prompt::new("Enter new lineweight", Accept::TEXT).default(common.lineweight.name()),
                Prop::Thickness => Prompt::new("Specify new thickness", Accept::NUMBER).default(four(common.thickness)),
                Prop::Transparency => Prompt::new("Specify transparency value", Accept::TEXT).default(common.transparency.name()),
                Prop::Material => Prompt::new("Enter new material name", Accept::TEXT).default("ByLayer"),
                Prop::Annotative => Prompt::new("Make annotative?", Accept::TEXT).kw(&["Yes", "No"]).default("No"),
            },
            ChStage::TrueColor => Prompt::new("Red,Green,Blue", Accept::TEXT),
            ChStage::Edit(e) => self.edit_prompt(s, *e),
        }
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        if matches!(i, Input::Cancel) {
            return Ok(Step::Cancel);
        }
        match std::mem::replace(&mut self.stage, ChStage::Prop) {
            ChStage::Select(mut sel) => match sel.feed(s, &i)? {
                SelOutcome::More => {
                    self.stage = ChStage::Select(sel);
                    Ok(Step::Continue)
                }
                SelOutcome::Done(hs) => Ok(self.after_select(s, hs)),
                SelOutcome::Empty => Ok(Step::Done),
            },
            ChStage::Point => match i {
                Input::Point(p) => self.change_point(s, Some(p)),
                Input::Enter => self.change_point(s, None),
                Input::Keyword(k) if k == "Properties" => Ok(Step::Continue),
                _ => {
                    self.stage = ChStage::Point;
                    Err(EngineError::Other("Point or option keyword required.".into()))
                }
            },
            ChStage::Prop => {
                let t = text_of(&i).unwrap_or_default();
                if t.is_empty() {
                    return Ok(Step::Done);
                }
                let p = match t.as_str() {
                    "Color" => Prop::Color,
                    "Elev" => Prop::Elev,
                    "LAyer" => Prop::Layer,
                    "LType" => Prop::Ltype,
                    "ltScale" => Prop::Ltscale,
                    "LWeight" => Prop::Lweight,
                    "Thickness" => Prop::Thickness,
                    "TRansparency" => Prop::Transparency,
                    "Material" => Prop::Material,
                    "Annotative" => Prop::Annotative,
                    _ => return Err(EngineError::Other("Invalid option keyword.".into())),
                };
                self.stage = ChStage::Value(p);
                Ok(Step::Continue)
            }
            ChStage::Value(p) => {
                let t = text_of(&i).unwrap_or_default();
                if p == Prop::Color && t == "Truecolor" {
                    self.stage = ChStage::TrueColor;
                    return Ok(Step::Continue);
                }
                if p == Prop::Color && t == "COlorbook" {
                    self.stage = ChStage::Value(p);
                    return Err(EngineError::Other("Color books are not available.".into()));
                }
                if !t.is_empty() && !self.set_prop(s, p, &t)? {
                    // A layer or linetype the drawing lacks ends the command (AutoCAD); other
                    // values are asked again.
                    if matches!(p, Prop::Ltype | Prop::Layer) {
                        return Ok(Step::Cancel);
                    }
                    self.stage = ChStage::Value(p);
                }
                Ok(Step::Continue)
            }
            ChStage::TrueColor => {
                let t = text_of(&i).unwrap_or_default();
                match Color::parse(&t) {
                    Some(c @ Color::True(_)) => {
                        self.each(s, |e| e.common.color = c)?;
                        Ok(Step::Continue)
                    }
                    _ => {
                        self.stage = ChStage::TrueColor;
                        Err(EngineError::Other("Requires three integers from 0 to 255 separated by commas.".into()))
                    }
                }
            }
            ChStage::Edit(e) => {
                self.stage = ChStage::Edit(e);
                self.edit_input(s, e, i)
            }
        }
    }
}

/// The Z of an object's first point (CHANGE Elev's default).
fn elevation(k: &EntityKind) -> f64 {
    match k {
        EntityKind::Line(l) => l.a.z,
        EntityKind::Circle(c) => c.center.z,
        EntityKind::Arc(a) => a.center.z,
        EntityKind::Text(t) => t.insert.z,
        EntityKind::MText(m) => m.insert.z,
        EntityKind::Insert(i) => i.insert.z,
        EntityKind::Point(p) => p.p.z,
        _ => 0.0,
    }
}

/// CHANGE/CHPROP from JSON: `properties.set` with the change point of CHANGE left to the
/// command line.
pub(super) fn run_change(s: &mut Session, p: &Value) -> Result<Value> {
    run_set(s, p)
}

// ---------------------------------------------------------------------------------------------
// COLOR (command line)

#[derive(Default)]
pub(super) struct ColorM {
    rgb: bool,
}

impl Interactive for ColorM {
    fn name(&self) -> &'static str {
        "COLOR"
    }
    fn prompt(&self, s: &Session) -> Prompt {
        if self.rgb {
            return Prompt::new("Red,Green,Blue", Accept::TEXT);
        }
        let cur = s.doc().map(current_color).unwrap_or_default();
        Prompt::new("Enter default object color", Accept::TEXT).kw(&["Truecolor", "COlorbook"]).default(color_label(cur))
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        let Some(t) = text_of(&i) else { return Ok(Step::Cancel) };
        if t.is_empty() {
            return Ok(Step::Done);
        }
        if !self.rgb && t == "Truecolor" {
            self.rgb = true;
            return Ok(Step::Continue);
        }
        if t == "COlorbook" {
            return Err(EngineError::Other("Color books are not available.".into()));
        }
        let c = typed_color(&t).filter(|c| !self.rgb || matches!(c, Color::True(_)));
        let Some(c) = c else {
            return Err(EngineError::Other(
                if self.rgb { "Requires three integers from 0 to 255 separated by commas." } else { "Invalid color number." }.into(),
            ));
        };
        let v = match c {
            Color::True(Rgb(r, g, b)) => json!(format!("{r},{g},{b}")),
            other => json!(other.to_aci()),
        };
        run_color(s, &json!({ "color": v }))?;
        Ok(Step::Done)
    }
}

/// CECOLOR (with CECOLOR_RGB) as a colour.
fn current_color(d: &cadcraft_doc::Drawing) -> Color {
    if let Some(rgb) = d.header.get("CECOLOR_RGB").and_then(|v| v.as_i64()) {
        return Color::True(Rgb::from_u32(rgb as u32));
    }
    Color::from_aci(d.header.i64("CECOLOR", 256) as i16)
}

// ---------------------------------------------------------------------------------------------
// -STYLE

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum StStage {
    #[default]
    Name,
    List,
    Font,
    Height,
    MatchOrientation,
    PaperHeight,
    Width,
    Oblique,
    Backwards,
    UpsideDown,
    Vertical,
}

#[derive(Default)]
pub(super) struct DashStyleM {
    stage: StStage,
    name: String,
    /// The style as it will be: from the drawing, or a new style's defaults.
    style: cadcraft_doc::TextStyle,
    existing: bool,
}

/// A font file the SHX way: an `.shx` file, or a name without an extension.
fn is_shx(font: &str) -> bool {
    let f = font.to_ascii_lowercase();
    match f.rsplit_once('.') {
        Some((_, ext)) => ext == "shx",
        None => true,
    }
}

fn yes_no(t: &str, default: bool) -> Option<bool> {
    match t.to_ascii_lowercase().as_str() {
        "" => Some(default),
        "yes" | "y" => Some(true),
        "no" | "n" => Some(false),
        _ => None,
    }
}

impl DashStyleM {
    fn finish(&mut self, s: &mut Session) -> Result<Step> {
        let st = &self.style;
        run_style(
            s,
            &json!({
                "name": self.name,
                "font": st.font,
                "height": st.height,
                "widthFactor": st.width_factor,
                "oblique": st.oblique.to_degrees(),
                "backwards": st.backwards,
                "upsideDown": st.upside_down,
                "vertical": st.vertical,
                "annotative": st.annotative,
                "current": true,
            }),
        )?;
        s.echo(format!("\"{name}\" is now the current text style.", name = self.name));
        Ok(Step::Done)
    }

    fn list(s: &mut Session, pattern: &str) -> Result<()> {
        let pattern = if pattern.is_empty() { "*" } else { pattern };
        let d = s.doc()?;
        let mut styles: Vec<cadcraft_doc::TextStyle> =
            d.text_styles.iter().filter(|t| super::super::qselect::wildcard(pattern, &t.name)).cloned().collect();
        styles.sort_by_key(|t| t.name.to_ascii_lowercase());
        let current = d.header.str("TEXTSTYLE", "Standard");
        let (aunits, auprec) = (d.header.i64("AUNITS", 0), d.header.i64("AUPREC", 0));
        s.echo("Text styles:");
        for t in styles {
            let font = if is_shx(&t.font) { format!("Font files: {}", t.font) } else { format!("Font typeface: {}", if t.family.is_empty() { &t.font } else { &t.family }) };
            s.echo(format!("Style name: \"{name}\"  {font}", name = t.name));
            s.echo(format!(
                "   Height: {height}  Width factor: {width}  Obliquing angle: {angle}",
                height = four(t.height),
                width = four(t.width_factor),
                angle = crate::units::format_angle(t.oblique, aunits, auprec)
            ));
            let mut generation = Vec::new();
            if t.backwards {
                generation.push("Backwards");
            }
            if t.upside_down {
                generation.push("Upside down");
            }
            if t.vertical {
                generation.push("Vertical");
            }
            s.echo(format!("   Generation: {list}", list = if generation.is_empty() { "Normal".to_string() } else { generation.join(", ") }));
        }
        s.echo(format!("Current text style: \"{current}\""));
        Ok(())
    }
}

impl Interactive for DashStyleM {
    fn name(&self) -> &'static str {
        "-STYLE"
    }
    fn prompt(&self, s: &Session) -> Prompt {
        let st = &self.style;
        match self.stage {
            StStage::Name => Prompt::new("Enter name of text style", Accept::TEXT)
                .kw(&["?"])
                .default(s.doc().map(|d| d.header.str("TEXTSTYLE", "Standard")).unwrap_or_default()),
            StStage::List => Prompt::new("Enter text style(s) to list", Accept::TEXT).default("*"),
            StStage::Font => Prompt::new("Specify font name or font filename (for SHX)", Accept::TEXT).default(if self.existing { st.font.clone() } else { "txt".into() }),
            StStage::Height => Prompt::new("Specify height of text", Accept::NUMBER).kw(&["Annotative"]).default(four(st.height)),
            StStage::MatchOrientation => Prompt::new("Match text orientation to layout?", Accept::TEXT).kw(&["Yes", "No"]).default("No"),
            StStage::PaperHeight => Prompt::new("Specify paper text height", Accept::NUMBER).default(four(st.height)),
            StStage::Width => Prompt::new("Specify width factor", Accept::NUMBER).default(four(st.width_factor)),
            StStage::Oblique => Prompt::new("Specify obliquing angle", Accept::NUMBER).default(angle_label(s, st.oblique)),
            StStage::Backwards => Prompt::new("Display text backwards?", Accept::TEXT).kw(&["Yes", "No"]).default(if st.backwards { "Yes" } else { "No" }),
            StStage::UpsideDown => Prompt::new("Display text upside-down?", Accept::TEXT).kw(&["Yes", "No"]).default(if st.upside_down { "Yes" } else { "No" }),
            StStage::Vertical => Prompt::new("Vertical?", Accept::TEXT).kw(&["Yes", "No"]).default(if st.vertical { "Yes" } else { "No" }),
        }
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        let Some(t) = text_of(&i) else { return Ok(Step::Cancel) };
        let bad_yes_no = || EngineError::Other("Invalid option keyword.".into());
        match self.stage {
            StStage::Name => {
                if t == "?" {
                    self.stage = StStage::List;
                    return Ok(Step::Continue);
                }
                let d = s.doc()?;
                let name = if t.is_empty() { d.header.str("TEXTSTYLE", "Standard") } else { t };
                if name.len() > 255 || name.chars().any(|c| "<>/\\\":;?*|,=`".contains(c)) {
                    return Err(EngineError::Other("Invalid text style name.".into()));
                }
                match d.text_style(&name) {
                    Some(st) => {
                        self.existing = true;
                        self.name = st.name.clone();
                        self.style = st.clone();
                        s.echo("Existing style.");
                    }
                    None => {
                        self.name = name;
                        self.style = cadcraft_doc::TextStyle { font: "txt.shx".into(), ..Default::default() };
                        s.echo("New style.");
                    }
                }
                self.stage = StStage::Font;
            }
            StStage::List => {
                Self::list(s, &t)?;
                return Ok(Step::Done);
            }
            StStage::Font => {
                if !t.is_empty() {
                    let f = if !t.contains('.') && is_shx(&t) { format!("{t}.shx") } else { t };
                    if !self.style.font.eq_ignore_ascii_case(&f) {
                        self.style.family.clear();
                    }
                    self.style.font = f;
                }
                self.stage = StStage::Height;
            }
            StStage::Height | StStage::PaperHeight => {
                if t == "Annotative" && self.stage == StStage::Height {
                    self.style.annotative = true;
                    self.stage = StStage::MatchOrientation;
                    return Ok(Step::Continue);
                }
                if !t.is_empty() {
                    self.style.height = crate::units::parse_distance(&t)
                        .filter(|h| *h >= 0.0 && h.is_finite())
                        .ok_or_else(|| EngineError::Other("Requires a distance of 0 or more.".into()))?;
                }
                self.stage = StStage::Width;
            }
            StStage::MatchOrientation => {
                yes_no(&t, false).ok_or_else(bad_yes_no)?;
                self.stage = StStage::PaperHeight;
            }
            StStage::Width => {
                if !t.is_empty() {
                    self.style.width_factor = crate::units::parse_distance(&t)
                        .filter(|w| *w > 0.0 && *w <= 100.0)
                        .ok_or_else(|| EngineError::Other("Value must be between 0.01 and 100.".into()))?;
                }
                self.stage = StStage::Oblique;
            }
            StStage::Oblique => {
                if !t.is_empty() {
                    let a = crate::units::parse_angle(&t)
                        .filter(|a| a.to_degrees().abs() <= 85.0)
                        .ok_or_else(|| EngineError::Other("Value must be between -85 and 85.".into()))?;
                    self.style.oblique = a;
                }
                self.stage = StStage::Backwards;
            }
            StStage::Backwards => {
                self.style.backwards = yes_no(&t, self.style.backwards).ok_or_else(bad_yes_no)?;
                self.stage = StStage::UpsideDown;
            }
            StStage::UpsideDown => {
                self.style.upside_down = yes_no(&t, self.style.upside_down).ok_or_else(bad_yes_no)?;
                if !is_shx(&self.style.font) {
                    self.style.vertical = false;
                    return self.finish(s);
                }
                self.stage = StStage::Vertical;
            }
            StStage::Vertical => {
                self.style.vertical = yes_no(&t, self.style.vertical).ok_or_else(bad_yes_no)?;
                return self.finish(s);
            }
        }
        Ok(Step::Continue)
    }
}

// ---------------------------------------------------------------------------------------------
// -DIMSTYLE

#[derive(Default)]
enum DsStage {
    #[default]
    Option,
    Restore,
    /// Select a dimension: its style is restored (false) or listed (true, Variables).
    RestorePick(bool),
    Save,
    Redefine(String),
    Variables,
    Apply(SelectPhase),
    List,
}

#[derive(Default)]
pub(super) struct DashDimstyleM {
    stage: DsStage,
}

fn current_dimstyle(s: &Session) -> String {
    s.doc().map(|d| d.header.str("DIMSTYLE", "Standard")).unwrap_or_else(|_| "Standard".into())
}

fn echo_current(s: &mut Session) {
    let name = current_dimstyle(s);
    let anno = s.doc().ok().and_then(|d| d.dim_style(&name).map(|st| st.annotative)).unwrap_or(false);
    s.echo(format!("Current dimension style: {name}   Annotative: {anno}", anno = if anno { "Yes" } else { "No" }));
}

/// The DIM* variables of a style (the current one with its overrides), one per line as STATUS
/// lists them.
fn echo_variables(s: &mut Session, name: Option<&str>) -> Result<()> {
    let d = s.doc()?;
    let lines: Vec<String> = match name {
        Some(n) => {
            let st = d.dim_style(n).ok_or_else(|| EngineError::Other("Unknown dimension style.".into()))?;
            let v = serde_json::to_value(st).unwrap_or_default();
            cadcraft_doc::DIMVARS
                .iter()
                .filter_map(|(var, field)| v.get(*field).map(|x| format!("{var:<12}{}", var_text(x))))
                .collect()
        }
        None => cadcraft_doc::DIMVARS
            .iter()
            .filter_map(|(var, _)| d.header.get(var).and_then(|h| serde_json::to_value(h).ok()).map(|x| format!("{var:<12}{}", var_text(&x))))
            .collect(),
    };
    for l in lines {
        s.echo(l);
    }
    Ok(())
}

fn var_text(v: &Value) -> String {
    match v {
        Value::Bool(b) => if *b { "On" } else { "Off" }.into(),
        Value::Number(n) if n.is_f64() => four(n.as_f64().unwrap_or(0.0)),
        Value::Number(n) => n.to_string(),
        Value::String(t) => t.clone(),
        other => other.to_string(),
    }
}

fn list_dimstyles(s: &mut Session, pattern: &str) -> Result<()> {
    let pattern = if pattern.is_empty() { "*" } else { pattern };
    let d = s.doc()?;
    let mut names: Vec<String> = d.dim_styles.iter().filter(|t| super::super::qselect::wildcard(pattern, &t.name)).map(|t| t.name.clone()).collect();
    names.sort_by_key(|n| n.to_ascii_lowercase());
    s.echo("Named dimension styles:");
    for n in names {
        s.echo(n);
    }
    Ok(())
}

impl DashDimstyleM {
    /// Save the current settings (style and overrides) as `name`.
    fn save(s: &mut Session, name: &str) -> Result<()> {
        let d = s.doc_mut()?;
        let cur = d.header.str("DIMSTYLE", "Standard");
        let mut st = d.dim_style(&cur).cloned().unwrap_or_default();
        let _ = st.apply_fields(&d.dim_overrides());
        st.name = name.to_string();
        match d.dim_styles.iter().position(|t| t.name.eq_ignore_ascii_case(name)) {
            Some(i) => {
                st.name = d.dim_styles[i].name.clone();
                d.dim_styles[i] = st;
            }
            None => d.dim_styles.push(st),
        }
        let saved = d.dim_style(name).map(|t| t.name.clone()).unwrap_or_else(|| name.to_string());
        d.header.set_str("DIMSTYLE", &saved);
        d.sync_dim_vars();
        Ok(())
    }
}

impl Interactive for DashDimstyleM {
    fn name(&self) -> &'static str {
        "-DIMSTYLE"
    }
    fn begin(&mut self, s: &mut Session) -> Result<Step> {
        echo_current(s);
        Ok(Step::Continue)
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        match &self.stage {
            DsStage::Option => Prompt::new("Enter a dimension style option", Accept::TEXT)
                .kw(&["ANnotative", "Save", "Restore", "STatus", "Variables", "Apply", "?"])
                .default("Restore"),
            DsStage::Restore | DsStage::Variables => Prompt::new("Enter a dimension style name", Accept::TEXT).kw(&["?"]).default("select dimension"),
            DsStage::RestorePick(_) => Prompt::new("Select dimension", Accept::SELECT),
            DsStage::Save => Prompt::new("Enter name for new dimension style", Accept::TEXT).kw(&["?"]),
            DsStage::Redefine(_) => Prompt::new("That name is already in use, redefine it?", Accept::TEXT).kw(&["Yes", "No"]).default("No"),
            DsStage::Apply(sel) => sel.prompt(),
            DsStage::List => Prompt::new("Enter dimension style(s) to list", Accept::TEXT).default("*"),
        }
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        if matches!(i, Input::Cancel) {
            return Ok(Step::Cancel);
        }
        let t = text_of(&i).unwrap_or_default();
        match std::mem::take(&mut self.stage) {
            DsStage::Option => {
                self.stage = match t.as_str() {
                    "" | "Restore" => DsStage::Restore,
                    "Save" => DsStage::Save,
                    "Variables" => DsStage::Variables,
                    "Apply" => DsStage::Apply(SelectPhase::default()),
                    "?" => DsStage::List,
                    "STatus" => {
                        echo_variables(s, None)?;
                        return Ok(Step::Done);
                    }
                    "ANnotative" => return Err(EngineError::Other("Annotative dimension styles are made in the Dimension Style Manager.".into())),
                    _ => {
                        self.stage = DsStage::Option;
                        return Err(EngineError::Other("Invalid option keyword.".into()));
                    }
                };
                Ok(Step::Continue)
            }
            DsStage::Restore => {
                if t == "?" {
                    self.stage = DsStage::List;
                    return Ok(Step::Continue);
                }
                if t.is_empty() {
                    self.stage = DsStage::RestorePick(false);
                    return Ok(Step::Continue);
                }
                if s.doc()?.dim_style(&t).is_none() {
                    s.echo("Unknown dimension style.");
                } else {
                    run_dimstyle_current(s, &json!({ "name": t }))?;
                }
                echo_current(s);
                Ok(Step::Done)
            }
            DsStage::Variables => {
                if t == "?" {
                    list_dimstyles(s, "*")?;
                    self.stage = DsStage::Variables;
                    return Ok(Step::Continue);
                }
                if t.is_empty() {
                    self.stage = DsStage::RestorePick(true);
                    return Ok(Step::Continue);
                }
                echo_variables(s, Some(&t))?;
                Ok(Step::Done)
            }
            DsStage::RestorePick(vars) => {
                let picked = match &i {
                    Input::Pick(hs) => hs.first().copied(),
                    _ => None,
                };
                let Some(h) = picked else { return Ok(Step::Done) };
                let style = match s.doc()?.entity(h).map(|e| &e.kind) {
                    Some(EntityKind::Dimension(dm)) => dm.style.clone(),
                    _ => return Err(EngineError::Other("Object is not a dimension.".into())),
                };
                if vars {
                    echo_variables(s, Some(&style))?;
                } else {
                    run_dimstyle_current(s, &json!({ "name": style }))?;
                    echo_current(s);
                }
                Ok(Step::Done)
            }
            DsStage::Save => {
                if t == "?" {
                    list_dimstyles(s, "*")?;
                    self.stage = DsStage::Save;
                    return Ok(Step::Continue);
                }
                if t.is_empty() {
                    return Ok(Step::Done);
                }
                if s.doc()?.dim_style(&t).is_some() {
                    self.stage = DsStage::Redefine(t);
                    return Ok(Step::Continue);
                }
                Self::save(s, &t)?;
                Ok(Step::Done)
            }
            DsStage::Redefine(name) => {
                if yes_no(&t, false).ok_or_else(|| EngineError::Other("Invalid option keyword.".into()))? {
                    Self::save(s, &name)?;
                }
                Ok(Step::Done)
            }
            DsStage::Apply(mut sel) => match sel.feed(s, &i)? {
                SelOutcome::More => {
                    self.stage = DsStage::Apply(sel);
                    Ok(Step::Continue)
                }
                SelOutcome::Done(hs) => {
                    s.set_selection(Vec::new());
                    let st = current_dimstyle(s);
                    let d = s.doc_mut()?;
                    for h in hs {
                        let _ = d.modify_entity(h, |e| {
                            if let EntityKind::Dimension(dm) = &mut e.kind {
                                dm.style = st.clone();
                                dm.block = None;
                            }
                        });
                    }
                    Ok(Step::Done)
                }
                SelOutcome::Empty => Ok(Step::Done),
            },
            DsStage::List => {
                list_dimstyles(s, &t)?;
                Ok(Step::Done)
            }
        }
    }
}
