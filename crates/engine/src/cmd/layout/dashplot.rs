//! -PLOT: plotting at the command line, as AutoCAD 2025 asks it (`docs/master-v2/oracle/cmd`,
//! script `p`), so that AutoLISP routines can plot with `(command "-plot" …)`.
//!
//! The detailed form asks the layout, device, paper, units, orientation, upside down, plot area
//! (and its window or view), scale, offset, plot styles and their table, lineweights, then the
//! shade setting (model space) or the paper space questions (layouts); the short form asks the
//! layout, a page setup and the device. Both then ask for the file (a device that writes files)
//! or whether to plot to a file (a printer), whether to save the answers to the page setup and
//! whether to plot. As in AutoCAD, an answer -PLOT cannot use ends it, except an unknown device
//! or page setup name, which it asks for again.
//!
//! UbotCAD's devices are its own (PLOTTERMANAGER) and the system printers; AutoCAD's PDF and
//! PNG devices (`DWG To PDF.pc3`, `AutoCAD PDF (…).pc3`, `PublishToWeb PNG.pc3`) plot with
//! UbotCAD's PDF and PNG ones. Plots are PDF (or the device's PNG/SVG): a plot file gets that
//! extension added when its name lacks it, as AutoCAD adds the device's, and a printer file's
//! `.ps`, `.eps`, `.plt` or `.prn` becomes it (the LPC batch plots name their files `….ps`).

use cadcraft_doc::{DevicePaper, PageSetup, PlotOutput, PlotterConfig};
use cadcraft_geom::Vec2;
use serde_json::{Value, json};

use super::super::plotters;
use crate::{Accept, EngineError, Input, Interactive, Prompt, Result, Session, Step};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum St {
    #[default]
    Detailed,
    Layout,
    PageSetup,
    Device,
    Paper,
    Units,
    Orientation,
    UpsideDown,
    Area,
    ViewName,
    Corner1,
    Corner2,
    Scale,
    Offset,
    Styles,
    StyleTable,
    Lineweights,
    Shade,
    ScaleLineweights,
    PaperFirst,
    HidePaper,
    ToFile,
    FileName,
    Save,
    Proceed,
}

#[derive(Default)]
pub(super) struct PlotM {
    st: St,
    detailed: bool,
    /// The tab plotted: `Model` or a layout's name.
    tab: String,
    page: PageSetup,
    dev: Option<PlotterConfig>,
    /// The system printer the device is (else the device writes files).
    printer: Option<String>,
    units_mm: bool,
    /// "display", "extents", "limits", "layout", "view" or "window".
    area: String,
    window: Option<(Vec2, Vec2)>,
    corner: Vec2,
    fit: bool,
    /// Plotted units (inches or millimetres, as answered) per drawing unit.
    ratio: f64,
    center: bool,
    /// Plot offset in the answered units.
    offset: Vec2,
    styles: bool,
    to_file: bool,
    path: String,
    save: bool,
}

/// The text of an input (Enter is empty); `None` for a point or a pick.
fn text_of(i: &Input) -> Option<String> {
    match i {
        Input::Text(t) | Input::Keyword(t) => Some(t.trim().to_string()),
        Input::Enter => Some(String::new()),
        _ => None,
    }
}

fn yes_no(t: &str, default: bool) -> Option<bool> {
    let l = t.to_ascii_lowercase();
    match l.as_str() {
        "" => Some(default),
        _ if "yes".starts_with(&l) => Some(true),
        _ if "no".starts_with(&l) => Some(false),
        _ => None,
    }
}

fn yn(b: bool) -> &'static str {
    if b { "Yes" } else { "No" }
}

/// `x,y` typed.
fn typed_point(t: &str) -> Option<Vec2> {
    let (x, y) = t.split_once(',')?;
    let (x, y) = (x.trim().parse::<f64>().ok()?, y.trim().parse::<f64>().ok()?);
    (x.is_finite() && y.is_finite()).then(|| Vec2::new(x, y))
}

fn trim_number(v: f64) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" { "0".into() } else { s.into() }
}

/// A scale as AutoCAD shows it: `1:1`, `1:100`, `2:1`.
fn ratio_label(k: f64) -> String {
    if k >= 1.0 { format!("{}:1", trim_number(k)) } else { format!("1:{}", trim_number(1.0 / k)) }
}

/// `1:100`, `1=100` or a number (plotted units per drawing unit).
fn parse_ratio(t: &str) -> Option<f64> {
    let k = match t.split_once([':', '=']) {
        Some((a, b)) => a.trim().parse::<f64>().ok()? / b.trim().parse::<f64>().ok()?,
        None => t.parse::<f64>().ok()?,
    };
    (k.is_finite() && k > 0.0).then_some(k)
}

/// UbotCAD's device for `name`, AutoCAD's PDF and PNG devices included.
fn resolve_device(name: &str) -> Option<PlotterConfig> {
    if let Some(d) = plotters::find_device(name) {
        return Some(d);
    }
    let n = name.trim();
    let stem = if n.to_ascii_lowercase().ends_with(".pc3") { &n[..n.len() - 4] } else { n };
    let l = stem.trim().to_ascii_lowercase();
    let own = if l == "dwg to pdf" || l.starts_with("autocad pdf") {
        "CADCraft PDF"
    } else if l.starts_with("publishtoweb png") {
        "CADCraft PNG"
    } else {
        return None;
    };
    plotters::find_device(own)
}

/// The paper of `dev` called `name`: by its name or a standard size's short name, or by the
/// size in AutoCAD's name (`ISO full bleed A3 (420.00 x 297.00 MM)`).
fn find_paper(dev: &PlotterConfig, name: &str) -> Option<DevicePaper> {
    if let Some(p) = plotters::device_paper(dev, name) {
        return Some(p.clone());
    }
    let inner = name.rsplit_once('(')?.1.strip_suffix(')')?;
    let mut words = inner.split_whitespace();
    let w: f64 = words.next()?.parse().ok()?;
    words.next().filter(|x| x.eq_ignore_ascii_case("x"))?;
    let h: f64 = words.next()?.parse().ok()?;
    let unit = match words.next()?.to_ascii_lowercase().as_str() {
        "mm" => 1.0,
        "inches" | "in" => 25.4,
        _ => return None,
    };
    let (a, b) = ((w * unit).min(h * unit), (w * unit).max(h * unit));
    dev.papers.iter().find(|p| (p.width.min(p.height) - a).abs() < 0.6 && (p.width.max(p.height) - b).abs() < 0.6).cloned()
}

impl PlotM {
    pub(super) fn new() -> Self {
        PlotM { ratio: 1.0, styles: true, ..Default::default() }
    }

    fn model(&self) -> bool {
        self.tab.eq_ignore_ascii_case("Model")
    }

    /// The page setup a plot of `tab` starts from.
    fn start(&mut self, s: &Session, tab: String) -> Result<()> {
        let d = s.doc()?;
        self.page = if tab.eq_ignore_ascii_case("Model") {
            d.model_page.clone().unwrap_or_else(|| {
                let mut p = PageSetup { plot_area: "display".into(), scale_to_fit: true, ..PageSetup::default() };
                if cadcraft_render::paper::paper_unit_mm(d) == 1.0
                    && let Some(a4) = cadcraft_render::paper_size("A4")
                {
                    p.paper = a4.name.into();
                    p.width_mm = a4.width_mm;
                    p.height_mm = a4.height_mm;
                }
                p
            })
        } else {
            d.layout(&tab).map(|l| l.page.clone()).unwrap_or_default()
        };
        let p = &self.page;
        self.units_mm = p.paper_mm || cadcraft_render::paper::paper_unit_mm(d) == 1.0;
        let model = tab.eq_ignore_ascii_case("Model");
        self.area = match p.plot_area.to_ascii_lowercase().as_str() {
            a @ ("display" | "extents" | "window" | "view") => a.to_string(),
            "limits" if model => "limits".into(),
            _ if model => "display".into(),
            _ => "layout".into(),
        };
        self.fit = p.scale_to_fit;
        self.window = p.window.map(|[x1, y1, x2, y2]| (Vec2::new(x1, y1), Vec2::new(x2, y2)));
        // The page's scale is in its paper units; the answers are in inches or millimetres.
        let unit = cadcraft_render::paper::page_unit_mm(d, p);
        let k = p.scale * unit / if self.units_mm { 1.0 } else { 25.4 };
        self.ratio = if k.is_finite() && k > 0.0 { k } else { 1.0 };
        self.center = model && p.center;
        let dev = resolve_device(&p.device);
        self.printer = dev.as_ref().and_then(|d| plotters::system_printer_name(&d.name));
        self.dev = dev;
        self.tab = tab;
        Ok(())
    }

    fn set_device(&mut self, dev: PlotterConfig) {
        let paper = find_paper(&dev, &self.page.paper).or_else(|| dev.default_paper().cloned());
        if let Some(p) = paper {
            self.set_paper(&p);
        }
        self.printer = plotters::system_printer_name(&dev.name);
        self.dev = Some(dev);
    }

    fn set_paper(&mut self, p: &DevicePaper) {
        self.page.paper = p.name.clone();
        self.page.width_mm = p.width;
        self.page.height_mm = p.height;
        self.page.margins_mm = p.margins;
    }

    fn output(&self) -> PlotOutput {
        if self.printer.is_some() { PlotOutput::Pdf } else { self.dev.as_ref().map_or(PlotOutput::Pdf, |d| d.output) }
    }

    /// `Drawing1-Model.pdf`: the drawing's name, the tab and the output's extension.
    fn default_file(&self, s: &Session) -> String {
        let title = s.state().map(|st| st.path.clone().unwrap_or_else(|| st.title.clone())).unwrap_or_default();
        let base = std::path::Path::new(&title.replace('\\', "/")).file_stem().and_then(|n| n.to_str()).unwrap_or("Drawing1").to_string();
        format!("{base}-{}.{}", self.tab, self.output().as_str())
    }

    /// The file a plot goes to: the typed name with the output's extension added when it has
    /// another, in the drawing's folder when it names none.
    fn plot_file(&self, s: &Session, typed: &str) -> String {
        let name = if typed.is_empty() { self.default_file(s) } else { typed.to_string() };
        let ext = format!(".{}", self.output().as_str());
        let lower = name.to_ascii_lowercase();
        let printer_file = [".ps", ".eps", ".plt", ".prn"].iter().find(|e| lower.ends_with(*e));
        let name = match printer_file {
            _ if lower.ends_with(&ext) => name,
            Some(e) => format!("{}{ext}", &name[..name.len() - e.len()]),
            None => format!("{name}{ext}"),
        };
        let relative = std::path::Path::new(&name).is_relative() && !name.starts_with(['/', '\\']);
        let folder = s.state().ok().and_then(|st| st.path.clone()).and_then(|p| {
            let p = std::path::Path::new(&p);
            p.parent().filter(|f| !f.as_os_str().is_empty()).map(|f| f.to_string_lossy().into_owned())
        });
        match folder {
            Some(f) if relative => std::path::Path::new(&f).join(&name).to_string_lossy().into_owned(),
            _ => name,
        }
    }

    /// The prompts' plotted unit word.
    fn unit_word(&self) -> &'static str {
        if self.units_mm { "Millimeters" } else { "Inches" }
    }

    /// Plotted units → millimetres.
    fn mm(&self) -> f64 {
        if self.units_mm { 1.0 } else { 25.4 }
    }

    /// The page setup the answers make.
    fn answered_page(&self, s: &Session) -> Result<PageSetup> {
        let d = s.doc()?;
        let mut p = self.page.clone();
        p.paper_mm = self.units_mm;
        p.plot_area = if self.area == "view" { "window".into() } else { self.area.clone() };
        p.scale_to_fit = self.fit;
        p.scale = self.ratio * self.mm() / cadcraft_render::paper::page_unit_mm(d, &p);
        p.center = self.center;
        p.window = match self.window {
            Some((a, b)) if p.plot_area == "window" => Some([a.x, a.y, b.x, b.y]),
            _ => None,
        };
        if !self.styles {
            p.plot_style_table.clear();
        }
        Ok(p)
    }

    fn save_page(&self, s: &mut Session) -> Result<()> {
        let page = self.answered_page(s)?;
        let tab = self.tab.clone();
        let d = s.doc_mut()?;
        if tab.eq_ignore_ascii_case("Model") {
            d.model_page = Some(page);
        } else if let Some(l) = d.layouts.iter_mut().find(|l| l.name.eq_ignore_ascii_case(&tab)) {
            l.page = page;
        }
        Ok(())
    }

    /// The window a layout's display covers: its current view.
    fn layout_display(&self, s: &Session) -> Option<(Vec2, Vec2)> {
        let st = s.state().ok()?;
        let v = st.views.iter().find(|(sp, _)| sp.layout().is_some_and(|n| n.eq_ignore_ascii_case(&self.tab))).map(|(_, v)| *v)?;
        let (px, py) = s.viewport_px;
        let aspect = if px.is_finite() && py.is_finite() && px > 0.0 && py > 0.0 { px / py } else { 1.0 };
        let half = Vec2::new(v.height * aspect / 2.0, v.height / 2.0);
        Some((v.center - half, v.center + half))
    }

    fn plot(&self, s: &mut Session) -> Result<()> {
        let page = self.answered_page(s)?;
        let dev = self.dev.as_ref().ok_or_else(|| EngineError::Other("Can not use None device for plotting.".into()))?;
        let mut o = json!({
            "layout": self.tab,
            "device": dev.name,
            "paper": page.paper,
            "landscape": page.landscape,
            "lineweights": page.lineweights,
            "plotStyleTable": page.plot_style_table,
            "fit": self.fit,
        });
        let window = match self.area.as_str() {
            "window" | "view" => self.window,
            "display" if !self.model() => self.layout_display(s),
            _ => None,
        };
        let area = match (self.area.as_str(), window) {
            (_, Some(_)) => "window",
            ("display", None) if !self.model() => "layout",
            (a, None) => a,
        };
        o["plotArea"] = json!(area);
        if let Some((a, b)) = window {
            o["window"] = json!([[a.x, a.y], [b.x, b.y]]);
        }
        if !self.fit {
            o["scale"] = json!(page.scale);
        }
        if self.model() {
            o["center"] = json!(self.center);
            if !self.center {
                o["offset"] = json!([self.offset.x * self.mm(), self.offset.y * self.mm()]);
            }
        }
        match &self.printer {
            Some(printer) if !self.to_file => {
                let temp = temp_pdf();
                o["path"] = json!(temp);
                super::run_plot(s, &o, "plot")?;
                let outcome = crate::sheetplan::device::printer_host()
                    .map(|h| (h.print_pdf)(printer, &temp))
                    .unwrap_or_else(|| crate::sheetplan::device::PrintOutcome::NotSupported("Printing is only in the desktop app.".into()));
                match outcome {
                    crate::sheetplan::device::PrintOutcome::Spooled { printer } => s.echo(format!("Sent to printer \"{printer}\".")),
                    crate::sheetplan::device::PrintOutcome::NotSupported(reason) => s.echo(reason),
                }
            }
            _ => {
                o["path"] = json!(self.path);
                super::run_plot(s, &o, "plot")?;
                s.echo(format!("Plot written to \"{path}\".", path = self.path));
            }
        }
        Ok(())
    }

    /// After the questions about what to plot: where it goes.
    fn to_output(&self) -> St {
        if self.printer.is_some() { St::ToFile } else { St::FileName }
    }

    fn cancel(s: &mut Session, msg: &str) -> Result<Step> {
        s.echo(msg.to_string());
        Ok(Step::Cancel)
    }
}

/// A name in a `?` list, as AutoCAD lists it: `  "name"`.
fn quoted(name: &str) -> String {
    ["  \"", name, "\""].concat()
}

fn temp_pdf() -> String {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        std::env::temp_dir().join(format!("ubotcad-plot-{n}.pdf")).to_string_lossy().into_owned()
    }
    #[cfg(target_arch = "wasm32")]
    {
        "plot.pdf".into()
    }
}

impl Interactive for PlotM {
    fn name(&self) -> &'static str {
        "-PLOT"
    }

    fn prompt(&self, s: &Session) -> Prompt {
        let p = &self.page;
        let model = self.model();
        let (lo, hi) = self.window.unwrap_or((Vec2::ZERO, Vec2::ZERO));
        let label = |v: Vec2| format!("{:.6},{:.6}", v.x, v.y);
        match self.st {
            St::Detailed => Prompt::new("Detailed plot configuration?", Accept::TEXT).kw(&["Yes", "No"]).default("No"),
            St::Layout => Prompt::new("Enter a layout name", Accept::TEXT).kw(&["?"]).default(s.space().tab_name().to_string()),
            St::PageSetup => Prompt::new("Enter a page setup name", Accept::TEXT).default(""),
            St::Device => Prompt::new("Enter an output device name", Accept::TEXT).kw(&["?"]).default(p.device.clone()),
            St::Paper => Prompt::new("Enter paper size", Accept::TEXT).kw(&["?"]).default(p.paper.clone()),
            St::Units => Prompt::new("Enter paper units", Accept::TEXT).kw(&["Inches", "Millimeters"]).default(self.unit_word()),
            St::Orientation => Prompt::new("Enter drawing orientation", Accept::TEXT).kw(&["Portrait", "Landscape"]).default(if p.landscape {
                "Landscape"
            } else {
                "Portrait"
            }),
            St::UpsideDown => Prompt::new("Plot upside down?", Accept::TEXT).kw(&["Yes", "No"]).default("No"),
            St::Area => {
                let kws: &[&str] =
                    if model { &["Display", "Extents", "Limits", "View", "Window"] } else { &["Display", "Extents", "Layout", "View", "Window"] };
                let mut d = self.area.clone();
                if let Some(c) = d.get_mut(..1) {
                    c.make_ascii_uppercase();
                }
                Prompt::new("Enter plot area", Accept::TEXT).kw(kws).default(d)
            }
            St::ViewName => Prompt::new("Enter view name", Accept::TEXT),
            St::Corner1 => Prompt::new("Enter lower left corner of window", Accept::POINT).default(label(lo)),
            St::Corner2 => Prompt::new("Enter upper right corner of window", Accept::POINT).default(label(hi)).corner(self.corner),
            St::Scale => {
                let msg = if self.units_mm {
                    "Enter plot scale (Plotted Millimeters=Drawing Units)"
                } else {
                    "Enter plot scale (Plotted Inches=Drawing Units)"
                };
                Prompt::new(msg, Accept::TEXT).kw(&["Fit"]).default(if self.fit { "Fit".to_string() } else { ratio_label(self.ratio) })
            }
            St::Offset => {
                let d = if self.center { "Center".to_string() } else { format!("{:.2},{:.2}", self.offset.x, self.offset.y) };
                let pr = Prompt::new("Enter plot offset (x,y)", Accept::TEXT);
                if model { pr.kw(&["Center"]).default(d) } else { pr.default(d) }
            }
            St::Styles => Prompt::new("Plot with plot styles?", Accept::TEXT).kw(&["Yes", "No"]).default(yn(self.styles)),
            St::StyleTable => {
                Prompt::new("Enter plot style table name (enter . for none)", Accept::TEXT).kw(&["?"]).default(p.plot_style_table.clone())
            }
            St::Lineweights => Prompt::new("Plot with lineweights?", Accept::TEXT).kw(&["Yes", "No"]).default(yn(p.lineweights)),
            St::Shade => Prompt::new("Enter shade plot setting", Accept::TEXT)
                .kw(&["As displayed", "legacy Wireframe", "legacy Hidden", "Visual styles", "Rendered"])
                .default("As displayed"),
            St::ScaleLineweights => Prompt::new("Scale lineweights with plot scale?", Accept::TEXT).kw(&["Yes", "No"]).default("No"),
            St::PaperFirst => Prompt::new("Plot paper space first?", Accept::TEXT).kw(&["Yes", "No"]).default("No"),
            St::HidePaper => Prompt::new("Hide paperspace objects?", Accept::TEXT).kw(&["Yes", "No"]).default("No"),
            St::ToFile => Prompt::new("Write the plot to a file", Accept::TEXT).kw(&["Yes", "No"]).default("N"),
            St::FileName => Prompt::new("Enter file name", Accept::TEXT).default(self.default_file(s)),
            St::Save => Prompt::new("Save changes to page setup?", Accept::TEXT).kw(&["Yes", "No"]).default("N"),
            St::Proceed => Prompt::new("Proceed with plot?", Accept::TEXT).kw(&["Yes", "No"]).default("Y"),
        }
    }

    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        if matches!(i, Input::Cancel) {
            return Ok(Step::Cancel);
        }
        // Window corners take points; everything else is typed.
        if let (St::Corner1 | St::Corner2, Input::Point(p)) = (self.st, &i) {
            return self.corner_input(s, *p);
        }
        if let (St::Offset, Input::Point(p)) = (self.st, &i) {
            self.offset = *p;
            self.center = false;
            self.st = St::Styles;
            return Ok(Step::Continue);
        }
        let Some(t) = text_of(&i) else { return Self::cancel(s, "Invalid option keyword.") };
        let kw = self.prompt(s).match_keyword(&t);
        let bad = |s: &mut Session| Self::cancel(s, "Invalid option keyword.");
        match self.st {
            St::Detailed => {
                let Some(y) = yes_no(&t, false) else { return bad(s) };
                self.detailed = y;
                self.st = St::Layout;
            }
            St::Layout => {
                if t == "?" {
                    let d = s.doc()?;
                    let names: Vec<String> = std::iter::once("Model".to_string()).chain(d.layouts.iter().map(|l| l.name.clone())).collect();
                    for n in names {
                        s.echo(quoted(&n));
                    }
                    return Ok(Step::Continue);
                }
                let tab = if t.is_empty() { s.space().tab_name().to_string() } else { t.clone() };
                let tab = if tab.eq_ignore_ascii_case("Model") {
                    "Model".to_string()
                } else {
                    match s.doc()?.layout(&tab) {
                        Some(l) => l.name.clone(),
                        None => {
                            s.echo(format!("<{tab}> not found."));
                            return Ok(Step::Continue);
                        }
                    }
                };
                self.start(s, tab)?;
                self.st = if self.detailed { St::Device } else { St::PageSetup };
            }
            St::PageSetup => {
                if !t.is_empty() {
                    s.echo(format!("<{t}> not found."));
                    return Ok(Step::Continue);
                }
                self.st = St::Device;
            }
            St::Device => {
                if t == "?" {
                    s.echo("Available plot devices.");
                    let printers = crate::sheetplan::device::list_printers(false).unwrap_or_default().into_iter().map(|p| p.name);
                    for n in printers.chain(plotters::device_names()) {
                        s.echo(quoted(&n));
                    }
                    return Ok(Step::Continue);
                }
                let name = if t.is_empty() { self.page.device.clone() } else { t.clone() };
                let none = name.trim().is_empty() || name.trim().eq_ignore_ascii_case("None");
                if none {
                    return Self::cancel(s, "Can not use None device for plotting.");
                }
                let Some(dev) = resolve_device(&name) else {
                    s.echo(format!("<{name}> not found."));
                    return Ok(Step::Continue);
                };
                self.page.device = name;
                self.set_device(dev);
                self.st = if self.detailed { St::Paper } else { self.to_output() };
            }
            St::Paper => {
                let Some(dev) = &self.dev else { return Self::cancel(s, "Can not use None device for plotting.") };
                if t == "?" {
                    s.echo("Available media sizes.");
                    let names: Vec<String> = dev.papers.iter().map(|p| p.name.clone()).collect();
                    for n in names {
                        s.echo(quoted(&n));
                    }
                    return Ok(Step::Continue);
                }
                if !t.is_empty() {
                    let Some(p) = find_paper(dev, &t) else { return Self::cancel(s, "Unknown paper size.") };
                    self.set_paper(&p);
                }
                self.st = St::Units;
            }
            St::Units => {
                match kw.as_deref() {
                    _ if t.is_empty() => {}
                    Some("Inches") => self.units_mm = false,
                    Some("Millimeters") => self.units_mm = true,
                    _ => return bad(s),
                }
                self.st = St::Orientation;
            }
            St::Orientation => {
                match kw.as_deref() {
                    _ if t.is_empty() => {}
                    Some("Portrait") => self.page.landscape = false,
                    Some("Landscape") => self.page.landscape = true,
                    _ => return bad(s),
                }
                self.st = St::UpsideDown;
            }
            St::UpsideDown => {
                let Some(up) = yes_no(&t, false) else { return bad(s) };
                if up {
                    s.echo("Upside-down plots are not available; the plot is upright.");
                }
                self.st = St::Area;
            }
            St::Area => {
                if !t.is_empty() {
                    let Some(k) = kw else { return bad(s) };
                    self.area = k.to_ascii_lowercase();
                }
                self.st = match self.area.as_str() {
                    "window" => St::Corner1,
                    "view" => St::ViewName,
                    _ => St::Scale,
                };
            }
            St::ViewName => {
                let model = self.model();
                let tab = self.tab.clone();
                let view = s
                    .doc()?
                    .views
                    .iter()
                    .find(|v| {
                        v.name.eq_ignore_ascii_case(&t)
                            && if model {
                                v.layout.is_none()
                            } else {
                                v.layout.as_deref().is_none_or(|l| l.is_empty() || l.eq_ignore_ascii_case(&tab))
                            }
                    })
                    .cloned();
                let Some(v) = view else { return Self::cancel(s, "Unknown view name.") };
                let half = Vec2::new(v.width / 2.0, v.height / 2.0);
                self.window = Some((v.center - half, v.center + half));
                self.st = St::Scale;
            }
            St::Corner1 | St::Corner2 => {
                let (lo, hi) = self.window.unwrap_or((Vec2::ZERO, Vec2::ZERO));
                let p = if t.is_empty() { Some(if self.st == St::Corner1 { lo } else { hi }) } else { typed_point(&t) };
                let Some(p) = p else { return Self::cancel(s, "Invalid point.") };
                return self.corner_input(s, p);
            }
            St::Scale => {
                if t.is_empty() {
                } else if kw.as_deref() == Some("Fit") {
                    self.fit = true;
                } else {
                    let Some(k) = parse_ratio(&t) else { return Self::cancel(s, "Invalid scale.") };
                    self.fit = false;
                    self.ratio = k;
                }
                self.st = St::Offset;
            }
            St::Offset => {
                if t.is_empty() {
                } else if self.model() && kw.as_deref() == Some("Center") {
                    self.center = true;
                } else {
                    let Some(p) = typed_point(&t) else { return Self::cancel(s, "Invalid point.") };
                    let max = cadcraft_render::paper::MAX_PLOT_OFFSET_MM / self.mm();
                    if p.x.abs() > max || p.y.abs() > max {
                        return Self::cancel(s, "Invalid point.");
                    }
                    self.offset = p;
                    self.center = false;
                }
                self.st = St::Styles;
            }
            St::Styles => {
                let Some(y) = yes_no(&t, self.styles) else { return bad(s) };
                self.styles = y;
                self.st = St::StyleTable;
            }
            St::StyleTable => {
                if t == "?" {
                    s.echo("Available plot style tables.");
                    for n in cadcraft_doc::plot_style_table_names(s.doc()?) {
                        s.echo(quoted(&n));
                    }
                    return Ok(Step::Continue);
                }
                if t == "." {
                    self.page.plot_style_table.clear();
                } else if !t.is_empty() {
                    let Some(table) = cadcraft_doc::plot_style_table(s.doc()?, &t) else {
                        return Self::cancel(s, "Unknown plot style table.");
                    };
                    self.page.plot_style_table = table.name;
                }
                self.st = St::Lineweights;
            }
            St::Lineweights => {
                let Some(y) = yes_no(&t, self.page.lineweights) else { return bad(s) };
                self.page.lineweights = y;
                self.st = if self.model() { St::Shade } else { St::ScaleLineweights };
            }
            St::Shade => {
                if !t.is_empty() && kw.is_none() {
                    return bad(s);
                }
                self.st = self.to_output();
            }
            St::ScaleLineweights | St::PaperFirst | St::HidePaper => {
                if yes_no(&t, false).is_none() {
                    return bad(s);
                }
                self.st = match self.st {
                    St::ScaleLineweights => St::PaperFirst,
                    St::PaperFirst => St::HidePaper,
                    _ => self.to_output(),
                };
            }
            St::ToFile => {
                let Some(y) = yes_no(&t, false) else { return bad(s) };
                self.to_file = y;
                self.st = if y { St::FileName } else { St::Save };
            }
            St::FileName => {
                self.path = self.plot_file(s, &t);
                self.st = St::Save;
            }
            St::Save => {
                let Some(y) = yes_no(&t, false) else { return bad(s) };
                self.save = y;
                self.st = St::Proceed;
            }
            St::Proceed => {
                let Some(go) = yes_no(&t, true) else {
                    s.echo("Yes or No, please.");
                    return Ok(Step::Continue);
                };
                if self.save {
                    self.save_page(s)?;
                }
                if go {
                    self.plot(s)?;
                }
                return Ok(Step::Done);
            }
        }
        Ok(Step::Continue)
    }
}

impl PlotM {
    fn corner_input(&mut self, _s: &mut Session, p: Vec2) -> Result<Step> {
        if self.st == St::Corner1 {
            self.corner = p;
            self.st = St::Corner2;
        } else {
            let a = Vec2::new(self.corner.x.min(p.x), self.corner.y.min(p.y));
            let b = Vec2::new(self.corner.x.max(p.x), self.corner.y.max(p.y));
            self.window = Some((a, b));
            self.st = St::Scale;
        }
        Ok(Step::Continue)
    }
}

/// The JSON form of -PLOT: PLOT's.
pub(super) fn run(s: &mut Session, p: &Value) -> Result<Value> {
    super::run_plot(s, p, "plot")
}
