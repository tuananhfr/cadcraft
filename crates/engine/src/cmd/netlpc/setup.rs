//! How LPC's guide (NETforLPC `Setup\0.HUONGDAN.pdf`) installs the apps, as Setup_CAD13later.dll /
//! Setup_CAD12previous.dll and DemandLoad13.dll / DemandLoad12.dll do it in AutoCAD:
//!
//! - NETLOAD of a Setup DLL gives SAYHELLO and SAYBYE.
//! - SAYHELLO loads DemandLoad (and with it the StructuralApps menu on the menu bar) and registers it
//!   to load again with UbotCAD (RegisterMyApp: AutoCAD's registry); SAYBYE takes them away.
//! - DemandLoad's commands load the apps: VDLOAD, TKLOAD, SHTLOAD, PRSLOAD, TDLOAD, VCLOAD and
//!   NETLOADALL. They load `..\CAD13_later\<app>.dll` in AutoCAD; UbotCAD has the apps built in, so
//!   no file is needed.

use serde_json::{Value, json};

use super::{APPS, report};
use crate::cmd::CommandSpec;
use crate::{Result, Session};

/// The key of the Setup DLL in [`APPS`].
pub const SETUP: &str = "Setup";
/// The key of the DemandLoad DLL in [`APPS`]: its commands and the StructuralApps menu.
pub const DEMAND: &str = "DemandLoad";

pub(super) fn specs() -> Vec<CommandSpec> {
    let spec = |id: &'static str, label: &'static str, run: fn(&mut Session, &Value) -> Result<Value>| {
        CommandSpec::new(id, label, run).params("{} → {}").enabled(crate::cmd::always).noundo()
    };
    vec![
        spec("sayhello", "SAYHELLO: install StructuralApps", say_hello),
        spec("saybye", "SAYBYE: remove StructuralApps", say_bye),
        spec("registermyapp", "RegisterMyApp: load StructuralApps with UbotCAD", register),
        spec("unregistermyapp", "UnregisterMyApp: stop loading StructuralApps with UbotCAD", unregister),
        spec("vdload", "VDLOAD: load VD.dll", |s, _| load_app(s, "VD")),
        spec("tkload", "TKLOAD: load TK.dll", |s, _| load_app(s, "TK")),
        spec("shtload", "SHTLOAD: load SHT.dll", |s, _| load_app(s, "SHT")),
        spec("prsload", "PRSLOAD: load PRS.dll", |s, _| load_app(s, "PRS")),
        spec("tdload", "TDLOAD: load TD.dll", |s, _| load_app(s, "TD")),
        spec("vcload", "VCLOAD: load VC.dll", |s, _| load_app(s, "VC")),
        spec("netloadall", "NETLOADALL: load all the apps", load_all),
        spec("aboutst", "AboutST: about StructuralApps", about),
    ]
}

/// Whether DemandLoad is loaded: its commands and the StructuralApps menu are there.
pub fn installed(s: &Session) -> bool {
    s.netlpc.loaded.contains(DEMAND)
}

/// Whether StructuralApps loads with UbotCAD (RegisterMyApp), for the host to keep.
pub fn registered(s: &Session) -> bool {
    s.netlpc.registered
}

/// UbotCAD starting with StructuralApps registered: DemandLoad loads, as AutoCAD loads it.
pub fn restore(s: &mut Session) {
    s.netlpc.registered = true;
    s.netlpc.loaded.insert(DEMAND);
}

fn say_hello(s: &mut Session, _: &Value) -> Result<Value> {
    restore(s);
    s.echo("StructuralApps installed: its menu is on the menu bar and it loads with UbotCAD from now on. Load the apps from StructuralApps > LoadApps (or VDLOAD, TKLOAD, SHTLOAD, VCLOAD, PRSLOAD, TDLOAD, NETLOADALL).");
    Ok(json!({"installed": true}))
}

fn say_bye(s: &mut Session, _: &Value) -> Result<Value> {
    s.netlpc.registered = false;
    s.netlpc.loaded.remove(DEMAND);
    s.echo("StructuralApps removed: its menu is off the menu bar and it no longer loads with UbotCAD.");
    Ok(json!({"installed": false}))
}

fn register(s: &mut Session, _: &Value) -> Result<Value> {
    s.netlpc.registered = true;
    Ok(json!({"registered": true}))
}

fn unregister(s: &mut Session, _: &Value) -> Result<Value> {
    s.netlpc.registered = false;
    Ok(json!({"registered": false}))
}

fn load_app(s: &mut Session, dll: &'static str) -> Result<Value> {
    let app = APPS.iter().find(|a| a.dll == dll).ok_or_else(|| crate::EngineError::Internal("netlpc".into(), dll.into()))?;
    s.netlpc.loaded.insert(app.dll);
    let r = json!({"dll": format!("{}.dll", app.dll), "commands": app.commands.iter().map(|c| c.to_ascii_uppercase()).collect::<Vec<_>>()});
    report(s, &r);
    Ok(r)
}

fn load_all(s: &mut Session, _: &Value) -> Result<Value> {
    // DemandLoad's order: VD, TK, SHT, PRS, TD, VC.
    let loaded = ["VD", "TK", "SHT", "PRS", "TD", "VC"].into_iter().map(|dll| load_app(s, dll)).collect::<Result<Vec<_>>>()?;
    Ok(json!({"loaded": loaded}))
}

fn about(s: &mut Session, _: &Value) -> Result<Value> {
    s.echo("StructuralApps: LPC's structural tools (VD, TK, SHT, VC, PRS, TD), built into UbotCAD.");
    Ok(Value::Null)
}
