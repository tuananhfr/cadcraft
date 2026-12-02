//! The Dimension Style Manager (DIMSTYLE): the styles with Set Current, New, Modify, Override,
//! Compare and Delete, and the tabbed editor AutoCAD has (Lines, Symbols and Arrows, Text, Fit,
//! Primary Units, Alternate Units, Tolerances). The editor works on a copy of the style and sends
//! what changed: `dimstyle` for New and Modify, `dimstyle.overrides` for Override.

use crate::popup::Centered as _;
use cadcraft_color::Color;
use cadcraft_doc::{DIMVARS, DimStyle};
use egui::{RichText, vec2};
use serde_json::{Map, Value, json};

use super::{Action, fmt_num, no_drawing, num_field, set_temp, temp};
use crate::CadApp;
use crate::theme::Tokens;

const STATE: &str = "dimstyle_manager";
/// Longest style name, as `dimstyle` takes it.
const MAX_NAME: usize = 255;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    New,
    Modify,
    Override,
}

/// The tabbed editor: a copy of the style's fields being edited.
#[derive(Clone, Debug)]
struct Editor {
    mode: Mode,
    /// The style edited; for New, the new style's name as typed.
    name: String,
    /// New: the style it starts from.
    from: String,
    /// The values the editor opened with, as `DimStyle` fields.
    original: Map<String, Value>,
    draft: Map<String, Value>,
    tab: usize,
}

#[derive(Clone, Debug, Default)]
struct State {
    sel: Option<String>,
    editor: Option<Editor>,
    /// Compare: the two styles side by side.
    compare: Option<(String, String)>,
}

/// One row of an editor tab: a `DimStyle` field and how it is edited.
enum Row {
    Heading(&'static str),
    Num(&'static str, &'static str),
    /// A whole number from 0 to the maximum.
    Int(&'static str, &'static str, i64),
    Bool(&'static str, &'static str),
    Choice(&'static str, &'static str, Vec<(i64, &'static str)>),
    Color(&'static str, &'static str),
    Linetype(&'static str, &'static str),
    Lineweight(&'static str, &'static str),
    /// An arrowhead; `true` when "" means the one set for both ends.
    Arrow(&'static str, &'static str, bool),
    TextStyle(&'static str, &'static str),
    /// Zero suppression bits (the other bits are kept).
    Bits(&'static str, &'static str, Vec<(i64, &'static str)>),
    /// DIMPOST / DIMAPOST "prefix<>suffix" as a prefix and a suffix.
    Post(&'static str),
    Separator(&'static str, &'static str),
}

impl Row {
    fn field(&self) -> Option<&'static str> {
        match self {
            Row::Heading(_) => None,
            Row::Num(f, _)
            | Row::Int(f, _, _)
            | Row::Bool(f, _)
            | Row::Choice(f, _, _)
            | Row::Color(f, _)
            | Row::Linetype(f, _)
            | Row::Lineweight(f, _)
            | Row::Arrow(f, _, _)
            | Row::TextStyle(f, _)
            | Row::Bits(f, _, _)
            | Row::Post(f)
            | Row::Separator(f, _) => Some(f),
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Row::Heading(l)
            | Row::Num(_, l)
            | Row::Int(_, l, _)
            | Row::Bool(_, l)
            | Row::Choice(_, l, _)
            | Row::Color(_, l)
            | Row::Linetype(_, l)
            | Row::Lineweight(_, l)
            | Row::Arrow(_, l, _)
            | Row::TextStyle(_, l)
            | Row::Bits(_, l, _)
            | Row::Separator(_, l) => l,
            Row::Post(_) => crate::tl!("Prefix / suffix"),
        }
    }
}

fn units() -> Vec<(i64, &'static str)> {
    vec![
        (1, crate::tl!("Scientific")),
        (2, crate::tl!("Decimal")),
        (3, crate::tl!("Engineering")),
        (4, crate::tl!("Architectural")),
        (5, crate::tl!("Fractional")),
        (6, crate::tl!("Windows Desktop")),
    ]
}

fn zeros() -> Vec<(i64, &'static str)> {
    vec![(4, crate::tl!("Leading")), (8, crate::tl!("Trailing"))]
}

/// The editor's tabs and their rows, as AutoCAD lays them out.
fn tabs() -> Vec<(&'static str, Vec<Row>)> {
    vec![
        (
            crate::tl!("Lines"),
            vec![
                Row::Heading(crate::tl!("Dimension lines")),
                Row::Color("dimLineColor", crate::tl!("Color (DIMCLRD)")),
                Row::Linetype("dimLinetype", crate::tl!("Linetype (DIMLTYPE)")),
                Row::Lineweight("dimLineweight", crate::tl!("Lineweight (DIMLWD)")),
                Row::Num("dimLineExtend", crate::tl!("Extend beyond ticks (DIMDLE)")),
                Row::Num("baselineSpacing", crate::tl!("Baseline spacing (DIMDLI)")),
                Row::Bool("suppressDim1", crate::tl!("Suppress dimension line 1 (DIMSD1)")),
                Row::Bool("suppressDim2", crate::tl!("Suppress dimension line 2 (DIMSD2)")),
                Row::Heading(crate::tl!("Extension lines")),
                Row::Color("extLineColor", crate::tl!("Color (DIMCLRE)")),
                Row::Linetype("extLinetype1", crate::tl!("Linetype ext line 1 (DIMLTEX1)")),
                Row::Linetype("extLinetype2", crate::tl!("Linetype ext line 2 (DIMLTEX2)")),
                Row::Lineweight("extLineweight", crate::tl!("Lineweight (DIMLWE)")),
                Row::Bool("suppressExt1", crate::tl!("Suppress extension line 1 (DIMSE1)")),
                Row::Bool("suppressExt2", crate::tl!("Suppress extension line 2 (DIMSE2)")),
                Row::Num("extExtend", crate::tl!("Extend beyond dimension lines (DIMEXE)")),
                Row::Num("extOffset", crate::tl!("Offset from origin (DIMEXO)")),
                Row::Bool("fixedExt", crate::tl!("Fixed length extension lines (DIMFXLON)")),
                Row::Num("fixedExtLength", crate::tl!("Length (DIMFXL)")),
            ],
        ),
        (
            crate::tl!("Symbols and Arrows"),
            vec![
                Row::Heading(crate::tl!("Arrowheads")),
                Row::Arrow("arrowBlock", crate::tl!("Both ends (DIMBLK)"), false),
                Row::Arrow("arrowBlock1", crate::tl!("First (DIMBLK1)"), true),
                Row::Arrow("arrowBlock2", crate::tl!("Second (DIMBLK2)"), true),
                Row::Arrow("leaderArrowBlock", crate::tl!("Leader (DIMLDRBLK)"), false),
                Row::Num("arrowSize", crate::tl!("Arrowhead size (DIMASZ)")),
                Row::Num("tickSize", crate::tl!("Tick size (DIMTSZ)")),
                Row::Heading(crate::tl!("Center marks")),
                Row::Num("centerMark", crate::tl!("Center mark size (DIMCEN)")),
                Row::Heading(crate::tl!("Arc length symbol")),
                Row::Choice(
                    "arcSymbol",
                    crate::tl!("Arc length symbol (DIMARCSYM)"),
                    vec![(0, crate::tl!("Preceding dimension text")), (1, crate::tl!("Above dimension text")), (2, crate::tl!("None"))],
                ),
                Row::Num("jogAngle", crate::tl!("Radius jog angle (DIMJOGANG)")),
            ],
        ),
        (
            crate::tl!("Text"),
            vec![
                Row::Heading(crate::tl!("Text appearance")),
                Row::TextStyle("textStyle", crate::tl!("Text style")),
                Row::Color("textColor", crate::tl!("Text color (DIMCLRT)")),
                Row::Num("textHeight", crate::tl!("Text height (DIMTXT)")),
                Row::Heading(crate::tl!("Text placement")),
                Row::Choice(
                    "textAbove",
                    crate::tl!("Vertical (DIMTAD)"),
                    vec![
                        (0, crate::tl!("Centered")),
                        (1, crate::tl!("Above")),
                        (2, crate::tl!("Outside")),
                        (3, crate::tl!("JIS")),
                        (4, crate::tl!("Below")),
                    ],
                ),
                Row::Choice(
                    "textJust",
                    crate::tl!("Horizontal (DIMJUST)"),
                    vec![
                        (0, crate::tl!("Centered")),
                        (1, crate::tl!("At Ext Line 1")),
                        (2, crate::tl!("At Ext Line 2")),
                        (3, crate::tl!("Over Ext Line 1")),
                        (4, crate::tl!("Over Ext Line 2")),
                    ],
                ),
                Row::Num("textGap", crate::tl!("Offset from dimension line (DIMGAP)")),
                Row::Num("textVerticalPos", crate::tl!("Vertical position (DIMTVP)")),
                Row::Heading(crate::tl!("Text alignment")),
                Row::Bool("textInsideHorizontal", crate::tl!("Horizontal inside the extension lines (DIMTIH)")),
                Row::Bool("textOutsideHorizontal", crate::tl!("Horizontal outside the extension lines (DIMTOH)")),
            ],
        ),
        (
            crate::tl!("Fit"),
            vec![
                Row::Heading(crate::tl!("Fit options")),
                Row::Choice(
                    "fit",
                    crate::tl!("Move outside when there is no room (DIMATFIT)"),
                    vec![
                        (3, crate::tl!("Either text or arrows (best fit)")),
                        (1, crate::tl!("Arrows")),
                        (2, crate::tl!("Text")),
                        (0, crate::tl!("Both text and arrows")),
                    ],
                ),
                Row::Bool("textInside", crate::tl!("Always keep text between ext lines (DIMTIX)")),
                Row::Bool("suppressOutsideArrows", crate::tl!("Suppress arrows if they don't fit inside (DIMSOXD)")),
                Row::Choice(
                    "textMove",
                    crate::tl!("Text placement (DIMTMOVE)"),
                    vec![
                        (0, crate::tl!("Beside the dimension line")),
                        (1, crate::tl!("Over dimension line, with leader")),
                        (2, crate::tl!("Over dimension line, without leader")),
                    ],
                ),
                Row::Heading(crate::tl!("Scale for dimension features")),
                Row::Bool("annotative", crate::tl!("Annotative")),
                Row::Num("scale", crate::tl!("Overall scale (DIMSCALE)")),
                Row::Heading(crate::tl!("Fine tuning")),
                Row::Bool("forceLineInside", crate::tl!("Draw dim line between ext lines (DIMTOFL)")),
            ],
        ),
        (
            crate::tl!("Primary Units"),
            vec![
                Row::Heading(crate::tl!("Linear dimensions")),
                Row::Choice("linearUnit", crate::tl!("Unit format (DIMLUNIT)"), units()),
                Row::Int("decimals", crate::tl!("Precision (DIMDEC)"), 8),
                Row::Choice(
                    "fractionFormat",
                    crate::tl!("Fraction format (DIMFRAC)"),
                    vec![(0, crate::tl!("Horizontal")), (1, crate::tl!("Diagonal")), (2, crate::tl!("Not stacked"))],
                ),
                Row::Separator("decimalSeparator", crate::tl!("Decimal separator (DIMDSEP)")),
                Row::Num("round", crate::tl!("Round off (DIMRND)")),
                Row::Post("post"),
                Row::Num("linearFactor", crate::tl!("Measurement scale factor (DIMLFAC)")),
                Row::Bits("zeroSuppression", crate::tl!("Zero suppression (DIMZIN)"), zeros()),
                Row::Heading(crate::tl!("Angular dimensions")),
                Row::Choice(
                    "angularUnit",
                    crate::tl!("Units format (DIMAUNIT)"),
                    vec![
                        (0, crate::tl!("Decimal Degrees")),
                        (1, crate::tl!("Degrees Minutes Seconds")),
                        (2, crate::tl!("Gradians")),
                        (3, crate::tl!("Radians")),
                    ],
                ),
                Row::Int("angularDecimals", crate::tl!("Precision (DIMADEC)"), 8),
                Row::Bits(
                    "angularZeroSuppression",
                    crate::tl!("Zero suppression (DIMAZIN)"),
                    vec![(1, crate::tl!("Leading")), (2, crate::tl!("Trailing"))],
                ),
            ],
        ),
        (
            crate::tl!("Alternate Units"),
            vec![
                Row::Bool("alt", crate::tl!("Display alternate units (DIMALT)")),
                Row::Choice(
                    "altUnit",
                    crate::tl!("Unit format (DIMALTU)"),
                    vec![
                        (1, crate::tl!("Scientific")),
                        (2, crate::tl!("Decimal")),
                        (3, crate::tl!("Engineering")),
                        (4, crate::tl!("Architectural Stacked")),
                        (5, crate::tl!("Fractional Stacked")),
                        (6, crate::tl!("Architectural")),
                        (7, crate::tl!("Fractional")),
                        (8, crate::tl!("Windows Desktop")),
                    ],
                ),
                Row::Int("altDecimals", crate::tl!("Precision (DIMALTD)"), 8),
                Row::Num("altFactor", crate::tl!("Multiplier for alt units (DIMALTF)")),
                Row::Num("altRound", crate::tl!("Round distances to (DIMALTRND)")),
                Row::Post("altPost"),
                Row::Bits("altZeroSuppression", crate::tl!("Zero suppression (DIMALTZ)"), zeros()),
            ],
        ),
        (
            crate::tl!("Tolerances"),
            vec![
                Row::Bool("tolerance", crate::tl!("Tolerances (DIMTOL)")),
                Row::Bool("limits", crate::tl!("Limits (DIMLIM)")),
                Row::Int("tolDecimals", crate::tl!("Precision (DIMTDEC)"), 8),
                Row::Num("tolPlus", crate::tl!("Upper tolerance (DIMTP)")),
                Row::Num("tolMinus", crate::tl!("Lower tolerance (DIMTM)")),
                Row::Num("tolScale", crate::tl!("Scaling for height (DIMTFAC)")),
                Row::Choice(
                    "tolJust",
                    crate::tl!("Vertical position (DIMTOLJ)"),
                    vec![(0, crate::tl!("Bottom")), (1, crate::tl!("Middle")), (2, crate::tl!("Top"))],
                ),
                Row::Bits("tolZeroSuppression", crate::tl!("Zero suppression (DIMTZIN)"), zeros()),
            ],
        ),
    ]
}

/// The arrowheads DIMBLK names, as AutoCAD lists them.
fn arrows() -> Vec<(&'static str, &'static str)> {
    vec![
        ("", crate::tl!("Closed filled")),
        ("_CLOSEDBLANK", crate::tl!("Closed blank")),
        ("_CLOSED", crate::tl!("Closed")),
        ("_DOT", crate::tl!("Dot")),
        ("_ARCHTICK", crate::tl!("Architectural tick")),
        ("_OBLIQUE", crate::tl!("Oblique")),
        ("_OPEN", crate::tl!("Open")),
        ("_ORIGIN", crate::tl!("Origin indicator")),
        ("_ORIGIN2", crate::tl!("Origin indicator 2")),
        ("_OPEN90", crate::tl!("Right angle")),
        ("_OPEN30", crate::tl!("Open 30")),
        ("_DOTSMALL", crate::tl!("Dot small")),
        ("_DOTBLANK", crate::tl!("Dot blank")),
        ("_SMALL", crate::tl!("Small")),
        ("_BOXBLANK", crate::tl!("Box")),
        ("_BOXFILLED", crate::tl!("Box filled")),
        ("_DATUMBLANK", crate::tl!("Datum triangle")),
        ("_DATUMFILLED", crate::tl!("Datum triangle filled")),
        ("_INTEGRAL", crate::tl!("Integral")),
        ("_NONE", crate::tl!("None")),
    ]
}

const LINEWEIGHTS: &[i64] = &[-2, -1, -3, 0, 5, 9, 13, 15, 18, 20, 25, 30, 35, 40, 50, 53, 60, 70, 80, 90, 100, 106, 120, 140, 158, 200, 211];

fn lineweight_label(v: i64) -> String {
    match v {
        -1 => crate::tl!("ByLayer").into(),
        -2 => crate::tl!("ByBlock").into(),
        -3 => crate::tl!("Default").into(),
        n => format!("{:.2} mm", n as f64 / 100.0),
    }
}

/// A style's fields that `dimstyle` takes, as JSON.
fn fields(st: &DimStyle) -> Map<String, Value> {
    let mut m = match serde_json::to_value(st) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    };
    m.retain(|k, _| k != "name" && DimStyle::field_name(k).is_some());
    m
}

/// The fields of `draft` that differ from `base`.
fn changed(draft: &Map<String, Value>, base: &Map<String, Value>) -> Map<String, Value> {
    draft.iter().filter(|(k, v)| base.get(*k) != Some(*v)).map(|(k, v)| (k.clone(), v.clone())).collect()
}

/// The DIM* variable a field is set by.
fn variable(field: &str) -> Option<&'static str> {
    DIMVARS.iter().find(|(_, f)| *f == field).map(|(v, _)| *v)
}

/// A field value as the manager shows it.
fn show(v: &Value) -> String {
    match v {
        Value::Bool(true) => crate::tl!("On").into(),
        Value::Bool(false) => crate::tl!("Off").into(),
        Value::Number(n) => n.as_f64().map(fmt_num).unwrap_or_default(),
        Value::String(t) if t.is_empty() => crate::tl!("(default)").into(),
        Value::String(t) => t.clone(),
        Value::Object(_) => serde_json::from_value::<Color>(v.clone()).map(|c| crate::i18n::t(&c.name()).to_string()).unwrap_or_default(),
        _ => String::new(),
    }
}

/// What the drawing offers the editor's lists.
struct Choices {
    linetypes: Vec<String>,
    text_styles: Vec<String>,
}

pub(super) fn dialog(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) -> Action {
    let Ok(d) = app.session.doc() else {
        no_drawing(ctx, "Dimension Style Manager", open);
        return None;
    };
    let current = d.header.str("DIMSTYLE", "Standard");
    let mut styles: Vec<(String, Map<String, Value>)> = d.dim_styles.iter().map(|s| (s.name.clone(), fields(s))).collect();
    if styles.is_empty() {
        let s = DimStyle::default();
        styles.push((s.name.clone(), fields(&s)));
    }
    let overrides = d.dim_overrides();
    let choices = Choices {
        linetypes: d.linetypes.iter().map(|l| l.name.clone()).filter(|n| !n.eq_ignore_ascii_case("ByBlock")).collect(),
        text_styles: d.text_styles.iter().map(|s| s.name.clone()).collect(),
    };
    let mut st = temp::<State>(ctx, STATE).unwrap_or_default();
    let sel = st.sel.clone().filter(|s| styles.iter().any(|(n, _)| n == s)).unwrap_or_else(|| current.clone());
    let style_of = |name: &str| styles.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, m)| m.clone()).unwrap_or_default();
    let is_current = sel.eq_ignore_ascii_case(&current);
    let t = Tokens::get();
    let mut run: Option<(&'static str, Value)> = None;
    let mut picked = sel.clone();
    egui::Window::new(crate::tl!("Dimension Style Manager"))
        .id(egui::Id::new("Dimension Style Manager"))
        .open(open)
        .default_size(vec2(560.0, 320.0))
        .resizable(true)
        .centered(ctx)
        .show(ctx, |ui| {
            ui.label(RichText::new(crate::tf!("Current dimension style: {current}", current = current)).color(t.text_dim));
            ui.separator();
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(170.0);
                    ui.label(RichText::new(crate::tl!("Styles")).strong());
                    egui::ScrollArea::vertical().id_salt("dimstyle_list").max_height(220.0).auto_shrink([false, true]).show(ui, |ui| {
                        for (name, _) in &styles {
                            let here = name.eq_ignore_ascii_case(&current);
                            let label = if here { RichText::new(name).strong() } else { RichText::new(name) };
                            if ui.selectable_label(*name == picked, label).clicked() {
                                picked = name.clone();
                            }
                            if here && !overrides.is_empty() {
                                ui.label(RichText::new(format!("    {}", crate::tl!("<style overrides>"))).italics().color(t.text_dim));
                            }
                        }
                    });
                });
                ui.separator();
                ui.vertical(|ui| {
                    ui.set_width(220.0);
                    ui.label(RichText::new(crate::tl!("Description")).strong());
                    if is_current && !overrides.is_empty() {
                        ui.label(crate::tf!("{style} + overrides:", style = sel));
                        egui::ScrollArea::vertical().id_salt("dimstyle_overrides").max_height(200.0).show(ui, |ui| {
                            for (k, v) in &overrides {
                                ui.label(RichText::new(format!("{} = {}", variable(k).unwrap_or(k), show(v))).monospace());
                            }
                        });
                    } else {
                        ui.label(sel.as_str());
                    }
                });
                ui.separator();
                ui.vertical(|ui| {
                    let w = vec2(120.0, 0.0);
                    if ui.add_enabled(!is_current, egui::Button::new(crate::tl!("Set Current")).min_size(w)).clicked() {
                        run = Some(("dimstyle.current", json!({ "name": sel })));
                    }
                    if ui.add(egui::Button::new(crate::tl!("New...")).min_size(w)).clicked() {
                        let base = style_of(&sel);
                        let copy = crate::tf!("Copy of {style}", style = sel);
                        let name = (1..1000)
                            .map(|i| if i == 1 { copy.clone() } else { format!("{copy} ({i})") })
                            .find(|n| !styles.iter().any(|(s, _)| s.eq_ignore_ascii_case(n)));
                        st.editor = Some(Editor {
                            mode: Mode::New,
                            name: name.unwrap_or_default(),
                            from: sel.clone(),
                            original: base.clone(),
                            draft: base,
                            tab: 0,
                        });
                    }
                    if ui.add(egui::Button::new(crate::tl!("Modify...")).min_size(w)).clicked() {
                        let base = style_of(&sel);
                        st.editor =
                            Some(Editor { mode: Mode::Modify, name: sel.clone(), from: sel.clone(), original: base.clone(), draft: base, tab: 0 });
                    }
                    let can_override = ui
                        .add_enabled(is_current, egui::Button::new(crate::tl!("Override...")).min_size(w))
                        .on_disabled_hover_text(crate::tl!("Only the current style can be overridden"));
                    if can_override.clicked() {
                        let mut base = style_of(&sel);
                        base.extend(overrides.clone());
                        st.editor =
                            Some(Editor { mode: Mode::Override, name: sel.clone(), from: sel.clone(), original: base.clone(), draft: base, tab: 0 });
                    }
                    if ui.add(egui::Button::new(crate::tl!("Compare...")).min_size(w)).clicked() {
                        st.compare = Some((sel.clone(), current.clone()));
                    }
                    let deletable = !is_current && !sel.eq_ignore_ascii_case("Standard");
                    if ui.add_enabled(deletable, egui::Button::new(crate::tl!("Delete")).min_size(w)).clicked() {
                        run = Some(("dimstyle.delete", json!({ "name": sel })));
                    }
                });
            });
        });
    st.sel = Some(picked);
    if *open {
        editor(ctx, &mut st, &styles, &choices, &mut run);
        compare(ctx, &mut st, &styles);
    } else {
        st.editor = None;
        st.compare = None;
    }
    set_temp(ctx, STATE, st);
    let (cmd, params) = run?;
    // `run` echoes errors; values the style couldn't take are named rather than dropped silently.
    if let Ok(r) = app.run(cmd, params) {
        let ignored: Vec<&str> = r.get("ignored").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        if !ignored.is_empty() {
            app.session.echo(crate::tf!("Not applied (unusable values): {names}", names = ignored.join(", ")));
        }
    }
    None
}

/// The tabbed editor window for New, Modify and Override.
fn editor(ctx: &egui::Context, st: &mut State, styles: &[(String, Map<String, Value>)], choices: &Choices, run: &mut Option<(&'static str, Value)>) {
    let Some(ed) = st.editor.as_mut() else { return };
    let title = match ed.mode {
        Mode::New => crate::tf!("New Dimension Style: {name}", name = ed.name),
        Mode::Modify => crate::tf!("Modify Dimension Style: {name}", name = ed.name),
        Mode::Override => crate::tf!("Override Current Style: {name}", name = ed.name),
    };
    let tabs = tabs();
    let (mut ok, mut cancel) = (false, false);
    let name = ed.name.trim().to_string();
    let name_ok = ed.mode != Mode::New || (!name.is_empty() && name.len() <= MAX_NAME && !styles.iter().any(|(n, _)| n.eq_ignore_ascii_case(&name)));
    let mut keep_open = true;
    egui::Window::new(title)
        .id(egui::Id::new("dimstyle_editor"))
        .open(&mut keep_open)
        .collapsible(false)
        .default_size(vec2(520.0, 460.0))
        .resizable(true)
        .centered(ctx)
        .show(ctx, |ui| {
            if ed.mode == Mode::New {
                egui::Grid::new("dimstyle_new").num_columns(2).spacing(vec2(10.0, 6.0)).show(ui, |ui| {
                    ui.label(crate::tl!("New style name"));
                    ui.add(egui::TextEdit::singleline(&mut ed.name).desired_width(220.0).char_limit(MAX_NAME));
                    ui.end_row();
                    ui.label(crate::tl!("Start with"));
                    ui.label(ed.from.as_str());
                    ui.end_row();
                });
                ui.separator();
            }
            ui.horizontal_wrapped(|ui| {
                for (i, (label, _)) in tabs.iter().enumerate() {
                    ui.selectable_value(&mut ed.tab, i, *label);
                }
            });
            ui.separator();
            let rows = tabs.get(ed.tab).map(|(_, rows)| rows.as_slice()).unwrap_or_default();
            egui::ScrollArea::vertical().id_salt(("dimstyle_tab", ed.tab)).max_height(360.0).auto_shrink([false, true]).show(ui, |ui| {
                egui::Grid::new(("dimstyle_rows", ed.tab)).num_columns(2).spacing(vec2(12.0, 6.0)).show(ui, |ui| {
                    for row in rows {
                        // Override sets DIM* variables: a field without one stays as the style has it.
                        if ed.mode == Mode::Override && row.field().is_some_and(|f| variable(f).is_none()) {
                            continue;
                        }
                        row_ui(ui, row, &mut ed.draft, choices);
                        ui.end_row();
                    }
                });
            });
            ui.separator();
            ui.horizontal(|ui| {
                let edits = changed(&ed.draft, &ed.original).len();
                ui.label(RichText::new(crate::tf!("{count} changed", count = edits)).color(Tokens::get().text_dim));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    cancel = ui.button(crate::tl!("Cancel")).clicked();
                    ok = ui.add_enabled(name_ok, egui::Button::new(crate::tl!("OK"))).clicked();
                });
            });
        });
    let mut new_sel = None;
    if ok {
        let style = styles.iter().find(|(n, _)| n.eq_ignore_ascii_case(&ed.from)).map(|(_, m)| m.clone()).unwrap_or_default();
        *run = match ed.mode {
            Mode::New => {
                let mut p = ed.draft.clone();
                p.insert("name".into(), json!(name));
                p.insert("current".into(), json!(false));
                new_sel = Some(name);
                Some(("dimstyle", Value::Object(p)))
            }
            Mode::Modify => {
                let mut p = changed(&ed.draft, &ed.original);
                if p.is_empty() {
                    None
                } else {
                    p.insert("name".into(), json!(ed.name));
                    p.insert("current".into(), json!(false));
                    Some(("dimstyle", Value::Object(p)))
                }
            }
            // The overrides are what differs from the style; one put back to the style's value goes.
            Mode::Override => {
                let mut p = changed(&ed.draft, &style);
                p.retain(|k, _| variable(k).is_some());
                p.insert("clear".into(), json!(true));
                Some(("dimstyle.overrides", Value::Object(p)))
            }
        };
    }
    if ok || cancel || !keep_open {
        st.editor = None;
    }
    if new_sel.is_some() {
        st.sel = new_sel;
    }
}

/// One editor row: its label and the control for its field in `draft`.
fn row_ui(ui: &mut egui::Ui, row: &Row, draft: &mut Map<String, Value>, choices: &Choices) {
    let t = Tokens::get();
    let Some(field) = row.field() else {
        ui.label(RichText::new(row.label()).strong().color(t.accent));
        ui.label("");
        return;
    };
    let get = |m: &Map<String, Value>| m.get(field).cloned().unwrap_or(Value::Null);
    let cur = get(draft);
    let id = ("dimstyle_field", field);
    let mut set: Option<Value> = None;
    match row {
        Row::Heading(_) => {}
        Row::Num(_, label) => {
            ui.label(*label);
            if let Some(v) = num_field(ui, id, cur.as_f64().unwrap_or(0.0)) {
                set = Some(json!(v));
            }
        }
        Row::Int(_, label, max) => {
            ui.label(*label);
            let mut v = cur.as_i64().unwrap_or(0);
            if ui.add(egui::DragValue::new(&mut v).range(0..=*max)).changed() {
                set = Some(json!(v));
            }
        }
        Row::Bool(_, label) => {
            ui.label("");
            let mut b = cur.as_bool().unwrap_or(false);
            if ui.checkbox(&mut b, *label).changed() {
                set = Some(json!(b));
            }
        }
        Row::Choice(_, label, options) => {
            ui.label(*label);
            let v = cur.as_i64().unwrap_or(0);
            let shown = options.iter().find(|(o, _)| *o == v).map_or_else(|| v.to_string(), |(_, l)| (*l).to_string());
            egui::ComboBox::from_id_salt(id).selected_text(shown).width(240.0).show_ui(ui, |ui| {
                for (o, l) in options {
                    if ui.selectable_label(*o == v, *l).clicked() && *o != v {
                        set = Some(json!(o));
                    }
                }
            });
        }
        Row::Color(_, label) => {
            ui.label(*label);
            let c = serde_json::from_value::<Color>(cur).unwrap_or(Color::ByBlock);
            if let Some(c) = crate::layers::color_button(ui, egui::Id::new(id), c, true, 160.0) {
                set = serde_json::to_value(c).ok();
            }
        }
        Row::Linetype(_, label) => {
            ui.label(*label);
            let v = cur.as_str().unwrap_or("").to_string();
            let shown = if v.is_empty() { crate::tl!("ByBlock").to_string() } else { v.clone() };
            egui::ComboBox::from_id_salt(id).selected_text(shown).width(200.0).show_ui(ui, |ui| {
                if ui.selectable_label(v.is_empty(), crate::tl!("ByBlock")).clicked() && !v.is_empty() {
                    set = Some(json!(""));
                }
                for n in &choices.linetypes {
                    if ui.selectable_label(n.eq_ignore_ascii_case(&v), n).clicked() && !n.eq_ignore_ascii_case(&v) {
                        set = Some(json!(n));
                    }
                }
            });
        }
        Row::Lineweight(_, label) => {
            ui.label(*label);
            let v = cur.as_i64().unwrap_or(-2);
            egui::ComboBox::from_id_salt(id).selected_text(lineweight_label(v)).width(200.0).show_ui(ui, |ui| {
                for lw in LINEWEIGHTS {
                    if ui.selectable_label(*lw == v, lineweight_label(*lw)).clicked() && *lw != v {
                        set = Some(json!(lw));
                    }
                }
            });
        }
        Row::Arrow(_, label, inherit) => {
            ui.label(*label);
            let v = cur.as_str().unwrap_or("").to_string();
            let mut list = arrows();
            if *inherit && let Some(first) = list.first_mut() {
                // "" here takes the arrowhead set for both ends.
                *first = ("", crate::tl!("Same as both ends"));
                list.push(("_CLOSEDFILLED", crate::tl!("Closed filled")));
            }
            let name_of = |n: &str| list.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)).map(|(_, l)| (*l).to_string());
            let shown = name_of(&v).unwrap_or_else(|| v.clone());
            egui::ComboBox::from_id_salt(id).selected_text(shown).width(200.0).show_ui(ui, |ui| {
                for (k, l) in &list {
                    if ui.selectable_label(k.eq_ignore_ascii_case(&v), *l).clicked() && !k.eq_ignore_ascii_case(&v) {
                        set = Some(json!(k));
                    }
                }
                // A user block the style names keeps its place in the list.
                if name_of(&v).is_none() {
                    let _ = ui.selectable_label(true, v.as_str());
                }
            });
        }
        Row::TextStyle(_, label) => {
            ui.label(*label);
            let v = cur.as_str().unwrap_or("").to_string();
            egui::ComboBox::from_id_salt(id).selected_text(v.as_str()).width(200.0).show_ui(ui, |ui| {
                for n in &choices.text_styles {
                    if ui.selectable_label(n.eq_ignore_ascii_case(&v), n).clicked() && !n.eq_ignore_ascii_case(&v) {
                        set = Some(json!(n));
                    }
                }
            });
        }
        Row::Bits(_, label, bits) => {
            ui.label(*label);
            let v = cur.as_i64().unwrap_or(0);
            ui.horizontal(|ui| {
                for (bit, l) in bits {
                    let mut on = v & bit != 0;
                    if ui.checkbox(&mut on, *l).changed() {
                        set = Some(json!(if on { v | bit } else { v & !bit }));
                    }
                }
            });
        }
        Row::Post(_) => {
            ui.label(row.label());
            let v = cur.as_str().unwrap_or("").to_string();
            let (prefix, suffix) = v.split_once("<>").map_or((String::new(), v.clone()), |(p, s)| (p.to_string(), s.to_string()));
            let (mut p, mut s) = (prefix.clone(), suffix.clone());
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut p).hint_text(crate::tl!("Prefix")).desired_width(90.0).char_limit(64));
                ui.label("<>");
                ui.add(egui::TextEdit::singleline(&mut s).hint_text(crate::tl!("Suffix")).desired_width(90.0).char_limit(64));
            });
            if p != prefix || s != suffix {
                set = Some(json!(if p.is_empty() && s.is_empty() { String::new() } else { format!("{p}<>{s}") }));
            }
        }
        Row::Separator(_, label) => {
            ui.label(*label);
            let v = cur.as_str().unwrap_or(".").to_string();
            let options = [(".", crate::tl!("'.' (Period)")), (",", crate::tl!("',' (Comma)")), (" ", crate::tl!("' ' (Space)"))];
            let shown = options.iter().find(|(k, _)| *k == v).map_or_else(|| v.clone(), |(_, l)| (*l).to_string());
            egui::ComboBox::from_id_salt(id).selected_text(shown).width(200.0).show_ui(ui, |ui| {
                for (k, l) in options {
                    if ui.selectable_label(k == v, l).clicked() && k != v {
                        set = Some(json!(k));
                    }
                }
            });
        }
    }
    if let Some(v) = set {
        draft.insert(field.to_string(), v);
    }
}

/// Compare: the variables two styles set differently (all of them for one style).
fn compare(ctx: &egui::Context, st: &mut State, styles: &[(String, Map<String, Value>)]) {
    let Some((a, b)) = st.compare.as_mut() else { return };
    let labels: Vec<(&'static str, &'static str)> =
        tabs().into_iter().flat_map(|(_, rows)| rows.into_iter().filter_map(|r| Some((r.field()?, r.label())))).collect();
    let mut keep_open = true;
    egui::Window::new(crate::tl!("Compare Dimension Styles"))
        .id(egui::Id::new("dimstyle_compare"))
        .open(&mut keep_open)
        .default_size(vec2(560.0, 380.0))
        .resizable(true)
        .centered(ctx)
        .show(ctx, |ui| {
            egui::Grid::new("dimstyle_compare_pick").num_columns(2).spacing(vec2(10.0, 6.0)).show(ui, |ui| {
                for (label, slot) in [(crate::tl!("Compare"), &mut *a), (crate::tl!("With"), &mut *b)] {
                    ui.label(label);
                    egui::ComboBox::from_id_salt(("dimstyle_compare", label)).selected_text(slot.as_str()).width(200.0).show_ui(ui, |ui| {
                        for (n, _) in styles {
                            if ui.selectable_label(n == slot, n).clicked() {
                                *slot = n.clone();
                            }
                        }
                    });
                    ui.end_row();
                }
            });
            ui.separator();
            let of = |n: &str| styles.iter().find(|(s, _)| s == n).map(|(_, m)| m.clone()).unwrap_or_default();
            let (ma, mb) = (of(a), of(b));
            let same = a == b;
            let rows: Vec<(&str, &str, String, String)> = DIMVARS
                .iter()
                .filter_map(|(var, field)| {
                    let (va, vb) = (ma.get(*field)?, mb.get(*field)?);
                    (same || va != vb).then(|| {
                        let label = labels.iter().find(|(f, _)| f == field).map_or(*field, |(_, l)| *l);
                        (label, *var, show(va), show(vb))
                    })
                })
                .collect();
            if rows.is_empty() {
                ui.label(crate::tl!("The two styles set every variable the same."));
                return;
            }
            ui.label(if same { crate::tf!("All properties of {style}", style = a) } else { crate::tf!("{count} differences", count = rows.len()) });
            egui::ScrollArea::vertical().max_height(280.0).auto_shrink([false, true]).show(ui, |ui| {
                egui::Grid::new("dimstyle_compare_rows").num_columns(4).striped(true).spacing(vec2(12.0, 4.0)).show(ui, |ui| {
                    for h in [crate::tl!("Description"), crate::tl!("Variable"), a.as_str(), b.as_str()] {
                        ui.label(RichText::new(h).strong());
                    }
                    ui.end_row();
                    for (label, var, va, vb) in &rows {
                        ui.label(*label);
                        ui.label(RichText::new(*var).monospace());
                        ui.label(va);
                        if same {
                            ui.label("");
                        } else {
                            ui.label(vb);
                        }
                        ui.end_row();
                    }
                });
            });
        });
    if !keep_open {
        st.compare = None;
    }
}
