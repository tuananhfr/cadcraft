//! NETLOAD and LPC's structural apps for AutoCAD (NETforLPC: PRS, SHT, TD, TK, VC, VD).
//!
//! UbotCAD does not run .NET assemblies written for AutoCAD. These apps are rewritten here from
//! what their commands do. NETLOAD of one of their DLLs makes its commands exist, as in AutoCAD:
//! before it they are unknown (a LISP routine of the same name runs instead); after it they come
//! before such a routine, as a .NET command comes before a `c:` function. The Setup and DemandLoad
//! DLLs LPC's guide installs them with work too ([`setup`]). Any other DLL is refused with a clear
//! message. See docs/lpc-tools.md.

use serde_json::{Value, json};

use crate::cmd::{CommandSpec, bad, str_param};
use crate::{Accept, EngineError, Input, Interactive, Prompt, Result, Session, Step};

pub mod prs;
pub mod rts;
pub mod setup;
mod sht;
mod td;
pub mod tk;
mod tkbeam;
mod tkcol;
pub mod vc;
pub mod vd;
pub mod vdmcn;
pub mod vdvmc;

/// What the LPC apps keep in a session: the DLLs loaded, and SHT.dll's running mark count.
#[derive(Clone, Debug, Default)]
pub struct State {
    pub loaded: std::collections::BTreeSet<&'static str>,
    /// StructuralApps loads with UbotCAD (SAYHELLO, RegisterMyApp): the host keeps it.
    pub registered: bool,
    /// SHT.dll's `MainMod.i`: SHTT numbers on from it.
    pub sht_count: i64,
    /// SHT.dll's RTS form (Form2), kept while the session lasts as Form2 is kept once opened.
    pub rts: rts::Form,
    /// VC.dll's form (Form1).
    pub vc: vc::Form,
    /// PRS.dll's windows' tables.
    pub prs: prs::State,
    /// TK.dll's settings (lap, bar length) and the rows SS has yet to edit.
    pub tk: tk::State,
    /// VD.dll's form (MainFrm).
    pub vd: vd::Form,
    /// VD.dll's section form (Form3).
    pub vmc: vdvmc::Form,
}

/// One of the LPC DLLs: its key, its file names (without `.dll`) and the commands it defines.
pub struct App {
    pub dll: &'static str,
    pub files: &'static [&'static str],
    pub commands: &'static [&'static str],
}

pub const APPS: &[App] = &[
    App { dll: "PRS", files: &["PRS"], commands: &["prs"] },
    App { dll: "SHT", files: &["SHT"], commands: &["sht", "shtt", "rts"] },
    App { dll: "TD", files: &["TD"], commands: &["td", "tdt"] },
    App { dll: "TK", files: &["TK"], commands: &["ss", "tks", "tkd", "tkmc", "tktc", "htc", "tkt"] },
    App { dll: "VC", files: &["VC"], commands: &["vc"] },
    App { dll: "VD", files: &["VD"], commands: &["vd", "mcn", "vmc"] },
    // What the guide installs them with (for AutoCAD 2013 and later, 2012 and earlier).
    App { dll: setup::SETUP, files: &["Setup_CAD13later", "Setup_CAD12previous"], commands: &["sayhello", "saybye"] },
    App {
        dll: setup::DEMAND,
        files: &["DemandLoad13", "DemandLoad12"],
        commands: &["registermyapp", "unregistermyapp", "vdload", "tkload", "shtload", "prsload", "tdload", "vcload", "netloadall", "aboutst"],
    },
];

fn specs() -> &'static [CommandSpec] {
    static SPECS: std::sync::OnceLock<Vec<CommandSpec>> = std::sync::OnceLock::new();
    SPECS.get_or_init(|| {
        let mut v = Vec::new();
        v.extend(prs::specs());
        v.extend(setup::specs());
        v.extend(sht::specs());
        v.extend(rts::specs());
        v.extend(td::specs());
        v.extend(tk::specs());
        v.extend(vc::specs());
        v.extend(vd::specs());
        v.extend(vdmcn::specs());
        v.extend(vdvmc::specs());
        v
    })
}

/// A StructuralApps menu may expose only the built-in tools its buttons actually name.
/// This grants no file access, registration, or execution of external assemblies.
fn menu_tool(s: &Session, app: &App, name: &str) -> bool {
    use super::cui::{Action, Item};
    fn names(items: &[Item], name: &str) -> bool {
        items.iter().any(|item| match item {
            Item::Action { action: Action::Command(id), .. } => id.eq_ignore_ascii_case(name),
            Item::Sub { items, .. } => names(items, name),
            _ => false,
        })
    }
    if app.dll == setup::SETUP || (app.dll == setup::DEMAND && !name.ends_with("load") && name != "netloadall" && name != "aboutst") {
        return false;
    }
    s.cui.groups.iter().any(|g| {
        g.name.eq_ignore_ascii_case("STRUCTURALAPPS")
            && (g.menus.iter().chain(&g.toolbars).any(|m| names(&m.items, name))
                || g.ribbon.iter().flat_map(|t| &t.panels).any(|p| names(&p.items, name)))
    }) && !s.lisp_defines_command(name)
}

/// Explicit NETLOAD takes priority. Menu tools last only while the group is present.
pub fn find(s: &Session, name: &str) -> Option<&'static CommandSpec> {
    let l = name.trim_start_matches(['_', '.']).to_ascii_lowercase();
    let app = APPS.iter().find(|a| a.commands.contains(&l.as_str()))?;
    if s.netlpc.loaded.contains(app.dll) || menu_tool(s, app, &l) { specs().iter().find(|c| c.id == l) } else { None }
}

/// The loaded apps' commands, for command lists.
pub fn loaded_specs(s: &Session) -> impl Iterator<Item = &'static CommandSpec> + '_ {
    specs().iter().filter(|c| find(s, c.id).is_some())
}

/// Which app a DLL is and its file name: by its file name, and (when its bytes are at hand) that it
/// is a .NET assembly built against AutoCAD's managed API (`acmgd` up to AutoCAD 2012, written
/// `Acmgd` by LPC's CAD12_previous builds; `accoremgd` from 2013).
pub fn identify(path: &str, bytes: Option<&[u8]>) -> Result<(&'static App, &'static str)> {
    let file = path.trim().trim_matches('"').rsplit(['/', '\\']).next().unwrap_or_default();
    let n = file.len();
    let stem = if n > 4 && file.is_char_boundary(n - 4) && file[n - 4..].eq_ignore_ascii_case(".dll") { &file[..n - 4] } else { file };
    let unsupported = || {
        let apps = APPS.iter().flat_map(|a| a.files).map(|f| format!("{f}.dll")).collect::<Vec<_>>().join(", ");
        EngineError::Other(format!(
            "NETLOAD: UbotCAD does not run .NET plug-ins for AutoCAD; {file} is not one of the LPC apps built in ({apps}). Tell the UbotCAD team which of its commands you use."
        ))
    };
    let (app, name) = APPS.iter().find_map(|a| a.files.iter().find(|f| f.eq_ignore_ascii_case(stem)).map(|f| (a, *f))).ok_or_else(unsupported)?;
    if let Some(b) = bytes {
        let contains = |needle: &[u8]| b.windows(needle.len()).any(|w| w == needle);
        let contains_any_case = |needle: &[u8]| b.windows(needle.len()).any(|w| w.eq_ignore_ascii_case(needle));
        if !b.starts_with(b"MZ") || !contains(b"BSJB") || !(contains_any_case(b"accoremgd") || contains_any_case(b"acmgd")) {
            return Err(unsupported());
        }
    }
    Ok((app, name))
}

#[cfg(not(target_arch = "wasm32"))]
fn read(path: &str) -> Result<Option<Vec<u8>>> {
    if crate::remote::remote_input() {
        return Err(bad("netload", "a remote request cannot read files"));
    }
    let path = path.trim().trim_matches('"');
    match std::fs::metadata(path) {
        Ok(m) if m.len() > 64 * 1024 * 1024 => Err(bad("netload", format!("{path}: the file is too large"))),
        Ok(_) => std::fs::read(path).map(Some).map_err(|e| bad("netload", format!("{path}: {e}"))),
        Err(_) => Err(EngineError::Other(format!("NETLOAD: cannot find {path}"))),
    }
}
#[cfg(target_arch = "wasm32")]
fn read(_path: &str) -> Result<Option<Vec<u8>>> {
    Ok(None)
}

/// Load an app: its commands exist from now on in this session.
pub fn load(s: &mut Session, path: &str) -> Result<Value> {
    identify(path, None)?;
    let bytes = read(path)?;
    let (app, name) = identify(path, bytes.as_deref())?;
    s.netlpc.loaded.insert(app.dll);
    Ok(json!({"dll": format!("{name}.dll"), "commands": app.commands.iter().map(|c| c.to_ascii_uppercase()).collect::<Vec<_>>()}))
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let path = str_param(p, "path").ok_or_else(|| bad("netload", "`path` (the .dll) is required"))?;
    load(s, path)
}

pub(super) fn netload_spec() -> CommandSpec {
    CommandSpec::new("netload", "Load .NET Application", run)
        .params("{path: one of the LPC apps PRS.dll, SHT.dll, TD.dll, TK.dll, VC.dll, VD.dll, or Setup_CAD13later.dll / DemandLoad13.dll that install them (or the CAD12 ones)} → {dll, commands}")
        .enabled(crate::cmd::always)
        .noundo()
        .interactive(|_| Ok(Box::new(NetloadM)))
}

/// NETLOAD at the command line (FILEDIA 0, scripts, `(command "_netload" path)`).
struct NetloadM;

impl Interactive for NetloadM {
    fn name(&self) -> &'static str {
        "NETLOAD"
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        Prompt::new("Assembly file name", Accept::TEXT)
    }
    fn input(&mut self, s: &mut Session, input: Input) -> Result<Step> {
        match input {
            Input::Text(t) | Input::Keyword(t) if !t.trim().is_empty() => {
                let r = load(s, &t)?;
                report(s, &r);
                Ok(Step::Done)
            }
            Input::Enter | Input::Text(_) | Input::Keyword(_) => Ok(Step::Done),
            _ => Ok(Step::Continue),
        }
    }
}

/// What NETLOAD loaded, one line.
pub fn report(s: &mut Session, r: &Value) {
    let dll = r.get("dll").and_then(Value::as_str).unwrap_or_default();
    let commands: Vec<&str> = r.get("commands").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let commands = commands.join(", ");
    s.echo(format!("{dll} loaded: {commands}"));
}

/// `Math.Round(v, 4)` then `Conversions.ToString`: the coordinates the apps write.
pub(crate) fn vb_coord(v: f64) -> String {
    let r = (v * 10_000.0).round_ties_even() / 10_000.0;
    crate::cmd::vbarun::vb_str(r)
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

/// The apps' InsertDynBlock: block `name` at `at` turned `rot`, on `layer`, its attributes from
/// `attribs` by tag (others at their defaults), then its dynamic properties in the block's order:
/// a text from `texts` or a number from `props` (the last of a name wins); `Origin` and names the
/// block lacks are left alone. A value the block does not allow stops the command (`cmd`).
pub(super) fn insert_dyn(
    s: &mut Session,
    cmd: &str,
    name: &str,
    at: cadcraft_geom::Vec2,
    rot: f64,
    layer: &str,
    props: &[(&str, f64)],
    texts: &[(&str, &str)],
    attribs: &serde_json::Map<String, Value>,
) -> Result<cadcraft_doc::Handle> {
    let h = crate::cmd::blocks::insert(s, name, at, 1.0, rot, attribs)?;
    let d = s.doc_mut()?;
    d.modify_entity(h, |e| e.common.layer = layer.into())?;
    let Some((_, have)) = cadcraft_doc::dynblock::all_properties(d, h) else { return Ok(h) };
    for p in have {
        let value = if let Some((_, t)) = texts.iter().rev().find(|(k, _)| *k == p.name) {
            t.to_string()
        } else if p.name == "Origin" {
            continue;
        } else if let Some((_, v)) = props.iter().rev().find(|(k, _)| *k == p.name) {
            format!("{v}")
        } else {
            continue;
        };
        let name = &p.name;
        cadcraft_doc::dynblock::set_property(d, h, name, &value).map_err(|e| EngineError::Other(format!("{cmd}: {name}: {e}")))?;
    }
    Ok(h)
}

/// A number as the apps show it (VB's `Conversions.ToString`, with a point): `3.6`, `12`.
pub fn number_text(v: f64) -> String {
    crate::cmd::vbarun::vb_str(v)
}
