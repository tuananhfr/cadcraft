//! LEADER at the command line, as AutoCAD 2025 asks it (`docs/master-v2/oracle/cmd`): points,
//! Format (Spline/STraight/Arrow/None), then the annotation — lines of text, or the options
//! Tolerance, Copy, Block, None and Mtext. Block hands over to INSERT's prompts.

use cadcraft_doc::{EntityKind, Leader, MText};
use cadcraft_geom::Vec2;

use super::helpers::v3;
use crate::{Accept, EngineError, Input, Interactive, Prompt, Result, Session, Step};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Stage {
    #[default]
    Points,
    Format,
    FirstLine,
    NextLine,
    Option,
    Mtext,
    Copy,
}

#[derive(Default)]
pub(super) struct LeaderM {
    stage: Stage,
    pts: Vec<Vec2>,
    spline: bool,
    arrow: bool,
    lines: Vec<String>,
    /// INSERT, after the Block option.
    insert: Option<Box<dyn Interactive>>,
}

impl LeaderM {
    pub(super) fn new() -> Self {
        LeaderM { arrow: true, ..Default::default() }
    }

    fn make_leader(&self, s: &mut Session) -> Result<()> {
        let style = super::style(s);
        s.add_entity(EntityKind::Leader(Leader { vertices: self.pts.iter().map(|p| v3(*p)).collect(), arrow: self.arrow, spline: self.spline, style }))?;
        Ok(())
    }

    /// Text height and gap of the current dimension settings (DIMTXT, DIMGAP × DIMSCALE), and
    /// which way the last segment points (+1 right, -1 left).
    fn text_place(&self, s: &Session) -> (Vec2, f64, i8) {
        let d = s.doc().ok();
        let st = d.and_then(|d| d.dim_style(&super::style(s)).cloned()).unwrap_or_default();
        let var = |n: &str, v: f64| d.map(|d| d.header.f64(n, v)).unwrap_or(v);
        let scale = var("DIMSCALE", st.scale);
        let scale = if scale > 0.0 { scale } else { 1.0 };
        let height = var("DIMTXT", st.text_height) * scale;
        let gap = var("DIMGAP", st.text_gap).abs() * scale;
        let n = self.pts.len();
        let (a, b) = (self.pts[n.saturating_sub(2)], self.pts[n - 1]);
        let dir: i8 = if b.x < a.x { -1 } else { 1 };
        (Vec2::new(b.x + f64::from(dir) * gap, b.y), height, dir)
    }

    fn make_mtext(&self, s: &mut Session, contents: &str) -> Result<()> {
        let (at, height, dir) = self.text_place(s);
        let style = s.doc().map(|d| d.header.str("TEXTSTYLE", "Standard")).unwrap_or_else(|_| "Standard".into());
        self.make_leader(s)?;
        s.add_entity(EntityKind::MText(MText {
            insert: v3(at),
            height,
            width: 0.0,
            attach: if dir < 0 { 6 } else { 4 },
            rotation: 0.0,
            style,
            contents: contents.into(),
            line_spacing: 1.0,
            line_spacing_exact: false,
            columns: None,
        }))?;
        Ok(())
    }

    /// Copy `h` to the end of the leader: multiline text, a block reference or a tolerance as
    /// it is; single-line text becomes multiline text, as in AutoCAD.
    fn copy(&self, s: &mut Session, h: cadcraft_doc::Handle) -> Result<bool> {
        let Some(e) = s.doc()?.entity(h).map(|e| e.as_ref().clone()) else { return Ok(false) };
        let (at, _, dir) = self.text_place(s);
        let attach = if dir < 0 { 6 } else { 4 };
        let kind = match e.kind {
            EntityKind::MText(m) => EntityKind::MText(MText { insert: v3(at), attach, ..m }),
            EntityKind::Text(t) => EntityKind::MText(MText {
                insert: v3(at),
                height: t.height,
                width: 0.0,
                attach,
                rotation: 0.0,
                style: t.style,
                contents: t.value,
                line_spacing: 1.0,
                line_spacing_exact: false,
                columns: None,
            }),
            EntityKind::Insert(i) => {
                let delta = Vec2::new(at.x - i.insert.x, at.y - i.insert.y);
                let mut k = EntityKind::Insert(i);
                k.transform(&cadcraft_geom::Mat3::translate(delta));
                k
            }
            EntityKind::Tolerance(t) => {
                let delta = Vec2::new(at.x - t.insert.x, at.y - t.insert.y);
                let mut k = EntityKind::Tolerance(t);
                k.transform(&cadcraft_geom::Mat3::translate(delta));
                k
            }
            _ => return Ok(false),
        };
        self.make_leader(s)?;
        let space = s.space();
        s.doc_mut()?.add(&space, e.common.clone(), kind)?;
        Ok(true)
    }
}

impl Interactive for LeaderM {
    fn name(&self) -> &'static str {
        "LEADER"
    }
    fn prompt(&self, s: &Session) -> Prompt {
        if let Some(m) = &self.insert {
            return m.prompt(s);
        }
        match self.stage {
            Stage::Points if self.pts.is_empty() => Prompt::new("Specify leader start point", Accept::POINT),
            Stage::Points if self.pts.len() == 1 => Prompt::new("Specify next point", Accept::POINT).base_opt(self.pts.last().copied()),
            Stage::Points => Prompt::new("Specify next point", Accept::POINT).kw(&["Annotation", "Format", "Undo"]).default("Annotation").base_opt(self.pts.last().copied()),
            Stage::Format => Prompt::new("Enter leader format option", Accept::TEXT).kw(&["Spline", "STraight", "Arrow", "None"]).default("Exit"),
            Stage::FirstLine => Prompt::new("Enter first line of annotation text", Accept::TEXT).default("options"),
            Stage::NextLine => Prompt::new("Enter next line of annotation text", Accept::TEXT),
            Stage::Option => Prompt::new("Enter an annotation option", Accept::TEXT).kw(&["Tolerance", "Copy", "Block", "None", "Mtext"]).default("Mtext"),
            Stage::Mtext => Prompt::new("Enter text", Accept::TEXT),
            Stage::Copy => Prompt::new("Select an object to copy", Accept::SELECT),
        }
    }
    fn preview(&self, _s: &Session, cursor: Vec2) -> Vec<EntityKind> {
        match (self.stage, self.pts.last()) {
            (Stage::Points, Some(p)) => vec![EntityKind::Line(cadcraft_doc::Line { a: v3(*p), b: v3(cursor) })],
            _ => Vec::new(),
        }
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        if let Some(m) = &mut self.insert {
            return m.input(s, i);
        }
        if matches!(i, Input::Cancel) {
            return Ok(Step::Cancel);
        }
        let text = match &i {
            Input::Text(t) | Input::Keyword(t) => Some(t.clone()),
            Input::Enter => Some(String::new()),
            _ => None,
        };
        match self.stage {
            Stage::Points => match i {
                Input::Point(p) => {
                    self.pts.push(p);
                    Ok(Step::Continue)
                }
                Input::Enter if self.pts.len() >= 2 => {
                    self.stage = Stage::FirstLine;
                    Ok(Step::Continue)
                }
                Input::Keyword(k) if self.pts.len() >= 2 => {
                    match k.as_str() {
                        "Annotation" => self.stage = Stage::FirstLine,
                        "Format" => self.stage = Stage::Format,
                        _ => {
                            self.pts.pop();
                        }
                    }
                    Ok(Step::Continue)
                }
                _ => Err(EngineError::Other(if self.pts.is_empty() { "Requires a point." } else { "Point or option keyword required." }.into())),
            },
            Stage::Format => {
                match text.as_deref().unwrap_or("") {
                    "Spline" => self.spline = true,
                    "STraight" => self.spline = false,
                    "Arrow" => self.arrow = true,
                    "None" => self.arrow = false,
                    "" | "Exit" => {}
                    _ => return Err(EngineError::Other("Invalid option keyword.".into())),
                }
                self.stage = Stage::Points;
                Ok(Step::Continue)
            }
            Stage::FirstLine => {
                let t = text.unwrap_or_default();
                if t.is_empty() {
                    self.stage = Stage::Option;
                } else {
                    self.lines.push(t);
                    self.stage = Stage::NextLine;
                }
                Ok(Step::Continue)
            }
            Stage::NextLine => {
                let t = text.unwrap_or_default();
                if !t.is_empty() {
                    self.lines.push(t);
                    return Ok(Step::Continue);
                }
                let contents = format!("\\A1;{}", self.lines.join("\\P"));
                self.make_mtext(s, &contents)?;
                Ok(Step::Done)
            }
            Stage::Option => match text.as_deref().unwrap_or("") {
                "None" => {
                    self.make_leader(s)?;
                    Ok(Step::Done)
                }
                "" | "Mtext" => {
                    self.stage = Stage::Mtext;
                    Ok(Step::Continue)
                }
                "Copy" => {
                    self.stage = Stage::Copy;
                    Ok(Step::Continue)
                }
                "Tolerance" => {
                    self.make_leader(s)?;
                    s.echo("Add the tolerance with TOLERANCE at the end of the leader.");
                    Ok(Step::Done)
                }
                "Block" => {
                    self.make_leader(s)?;
                    let mut m = super::super::blocks::insert_machine();
                    let step = m.begin(s)?;
                    self.insert = Some(m);
                    Ok(step)
                }
                _ => Err(EngineError::Other("Invalid option keyword.".into())),
            },
            Stage::Mtext => {
                let t = text.unwrap_or_default();
                if t.is_empty() {
                    self.make_leader(s)?;
                } else {
                    self.make_mtext(s, &format!("\\A1;{t}"))?;
                }
                Ok(Step::Done)
            }
            Stage::Copy => {
                let h = match &i {
                    Input::Pick(hs) => hs.first().copied(),
                    _ => None,
                };
                match h {
                    Some(h) if self.copy(s, h)? => Ok(Step::Done),
                    _ => Err(EngineError::Other("Please select an mtext, text, block reference, or tolerance object.".into())),
                }
            }
        }
    }
}
