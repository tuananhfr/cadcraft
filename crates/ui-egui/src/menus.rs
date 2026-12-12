//! Menus (in-window menu bar; the native macOS menu is built from the same tree), UI-only
//! commands and keyboard shortcuts.

use serde_json::{Value, json};

use crate::CadApp;
use crate::wsprofile::schema::{Density, RibbonMode};

/// The top-level menus, in order.
pub const MENUS: &[&str] = &["File", "Edit", "View", "Insert", "Format", "Tools", "Draw", "Dimension", "Modify", "Window", "Help"];

/// File ▸ Open Recent: one `ui.recent.<n>` item per recent file, then Clear Recent Files.
pub const OPEN_RECENT: &str = "Open Recent";
const RECENT_ITEM: &str = "ui.recent.";
const RECENT_CLEAR: &str = "ui.recent.clear";

/// UI-only commands: (id, label, menu path, shortcut).
pub const UI_COMMANDS: &[(&str, &str, &[&str], Option<&str>)] = &[
    ("ui.ubplot.jobs", "Plot Jobs", &["Window", "Plot Jobs"], None),
    ("ui.ubplot.profile", "Profile…", &[], None),
    ("ui.fullscreen", "Full Screen", &["View", "Full Screen"], None),
    ("ui.focusmode", "Focus Mode", &["View", "Focus Mode"], None),
    ("cleanscreenon", "Clean Screen On", &[], None),
    ("cleanscreenoff", "Clean Screen Off", &[], None),
    ("ui.spacemouse", "3D Mouse...", &["Tools", "3D Mouse..."], None),
    ("ui.spacemouse.calibrate", "Calibrate 3D Mouse", &[], None),
    ("ui.spacemouse.navigate", "3D Mouse Navigation", &[], None),
    ("ui.density", "Interface density", &[], None),
    ("ui.dock", "Arrange Panel", &[], None),
    ("ui.panel.autohide", "Auto-hide", &[], None),
    ("ui.panel.pin", "Pin panel", &[], None),
    ("ui.panel.peek", "Show Auto-hide Panel", &[], None),
    ("ui.panel.fonts", "Fonts", &[], None),
    ("ui.panel.lisp", "LISP", &[], None),
    ("ui.panel.blocks", "Blocks", &["Window", "Blocks"], None),
    ("ui.panel.history", "Command History", &[], None),
    // The menu and the status bar show pi-core's name for the agent instead ([`crate::assistant::name`]).
    ("ui.panel.assistant", "PI CAD", &["View", "PI CAD"], Some("Cmd+2")),
    ("ui.pdfimport", "PDF Import...", &["Insert", "PDF Import..."], None),
    ("ui.panel.toolsets", "Tool Sets", &[], None),
    ("ui.panel.externalreferences", "External References", &[], None),
    ("ui.dock.reset", "Reset Panel Layout", &["Window", "Reset Panel Layout"], None),
    ("ui.layout.undo", "Undo Layout Change", &["Window", "Undo Layout Change"], None),
    ("ui.layout.redo", "Redo Layout Change", &["Window", "Redo Layout Change"], None),
    ("ui.customize.open", "Customize Workspace...", &["Window", "Customize Workspace..."], None),
    ("ui.ribbon.tab.add", "Add Ribbon Tab", &[], None),
    ("ui.ribbon.tab.rename", "Rename Ribbon Tab", &[], None),
    ("ui.ribbon.tab.remove", "Remove Ribbon Tab", &[], None),
    ("ui.ribbon.tab.visible", "Show or Hide Ribbon Tab", &[], None),
    ("ui.ribbon.reset", "Reset Ribbon", &[], None),
    ("ui.ribbon.tab.move", "Move Ribbon Tab", &[], None),
    ("ui.ribbon.group.add", "Add Ribbon Group", &[], None),
    ("ui.ribbon.group.rename", "Rename Ribbon Group", &[], None),
    ("ui.ribbon.group.remove", "Remove Ribbon Group", &[], None),
    ("ui.ribbon.group.move", "Move Ribbon Group", &[], None),
    ("ui.ribbon.button.add", "Add to Ribbon", &[], None),
    ("ui.ribbon.button.remove", "Remove from Ribbon", &[], None),
    ("ui.ribbon.button.move", "Move Ribbon Command", &[], None),
    ("ui.ribbon.collapse", "Minimize Ribbon", &["Window", "Minimize Ribbon"], None),
    ("ui.ribbon.mode", "Ribbon Display Mode", &[], None),
    ("ui.ribbon.mode.expanded", "Expanded", &["View", "Ribbon", "Display Mode", "Expanded"], None),
    ("ui.ribbon.mode.compact", "Compact", &["View", "Ribbon", "Display Mode", "Compact"], None),
    ("ui.ribbon.mode.tabs_only", "Tabs Only", &["View", "Ribbon", "Display Mode", "Tabs Only"], None),
    ("ui.ribbon.mode.hidden", "Hidden", &["View", "Ribbon", "Display Mode", "Hidden"], None),
    ("ui.alias.set", "Assign Alias", &[], None),
    ("ui.alias.remove", "Remove Alias", &[], None),
    ("ui.alias.reset", "Reset Aliases", &[], None),
    ("ui.alias.export", "Export Aliases...", &[], None),
    ("ui.alias.import", "Import Aliases...", &[], None),
    ("ui.shortcut.bind", "Assign Shortcut", &[], None),
    ("ui.shortcut.unbind", "Remove Shortcut", &[], None),
    ("ui.quickaccess.pin", "Add to Quick Access", &[], None),
    ("ui.quickaccess.unpin", "Remove from Quick Access", &[], None),
    ("ui.quickaccess.move", "Move Quick Access Item", &[], None),
    ("ui.quickaccess.position", "Quick Access Position", &[], None),
    ("ui.favorite.add", "Add Favorite", &[], None),
    ("ui.favorite.remove", "Remove Favorite", &[], None),
    ("ui.toolbar.hide", "Hide Toolbar", &[], None),
    ("ui.toolbar.show", "Show Toolbar", &[], None),
    ("ui.toolbar.lock", "Lock Toolbar", &[], None),
    ("ui.toolbar.unlock", "Unlock Toolbar", &[], None),
    ("ui.toolbar.dock", "Dock Toolbar", &[], None),
    ("ui.toolbar.float", "Float Toolbar", &[], None),
    ("ui.toolbar.move", "Move Toolbar", &[], None),
    ("ui.toolbar.to_ribbon", "Convert Toolbar to Ribbon Group", &[], None),
    ("ui.workspace.select", "Select Workspace", &[], None),
    ("ui.workspace.reset", "Reset Workspace", &[], None),
    ("ui.workspace.saveas", "Save Workspace As...", &[], None),
    ("ui.workspace.export", "Export Workspace...", &[], None),
    ("ui.workspace.import", "Import Workspace...", &[], None),
    ("ui.workspace.restore", "Restore Workspace Revision", &[], None),
    ("ui.workspace.rollback", "Roll Back Workspace to 1.0.0", &[], None),
    ("ui.workspace.safemode", "Safe Mode", &["Window", "Safe Mode"], None),
    ("ui.workspace.status", "Workspace Save Status", &[], None),
    ("ui.recovery.status", "Recovery Status", &[], None),
    ("ui.aidraft.apply", "Apply AI Draft", &[], None),
    ("ui.aidraft.reject", "Reject AI Draft", &[], None),
    ("ui.aidraft.apply_selected", "Apply Selected Part of AI Draft", &[], None),
    ("ui.aidraft.before", "Show Drawing Before AI Draft", &[], None),
    ("ui.aidraft.panel", "AI Draft Panel", &[], None),
    ("ui.workspace.set", "Set Workspace Value", &[], None),
    ("ui.workspace.resolve", "Resolve Workspace Conflict", &[], None),
    ("ui.open", "Open...", &[], Some("Cmd+O")),
    ("ui.newtemplate", "New from Template...", &["File", "New from Template..."], None),
    ("ui.saveas", "Save As...", &[], None),
    ("ui.sample", "Open Sample Drawing", &["Help", "Open Sample Drawing"], None),
    ("ui.toggle.toolsets", "Tool Sets", &[], Some("Cmd+3")),
    ("ui.panel.properties", "Properties Inspector", &["Window", "Properties Inspector"], Some("Cmd+1")),
    ("ui.panel.layers", "Layers Palette", &["Window", "Layers Palette"], None),
    ("ui.panel.quickcalc", "QuickCalc", &["Window", "QuickCalc"], Some("Cmd+8")),
    ("ui.toggle.systemcursor", "Show System Cursor", &["View", "Accessibility", "Show System Cursor"], None),
    ("ui.animations.system", "Use System Setting", &["View", "Accessibility", "Animation Effects", "Use System Setting"], None),
    ("ui.animations.on", "On", &["View", "Accessibility", "Animation Effects", "On"], None),
    ("ui.animations.off", "Off", &["View", "Accessibility", "Animation Effects", "Off"], None),
    ("ui.animations", "Animation Effects", &[], None),
    ("ui.toggle.toolbar", "Tool Bar", &["Window", "Tool Bar"], None),
    ("ui.toggle.palettes", "Palettes", &[], None),
    ("ui.toggle.filetabs", "File Tab", &["Window", "File Tab"], None),
    ("ui.toggle.statusbar", "Status Bar", &["Window", "Status Bar"], None),
    ("ui.toggle.cmdline", "Command Line", &["Window", "Command Line"], Some("Cmd+9")),
    ("ui.toggle.viewcube", "ViewCube", &["View", "ViewCube", "On"], None),
    ("ui.toggle.ucsicon", "UCS Icon", &["View", "UCS Icon", "On"], None),
    ("ui.theme.system", "Use System Setting", &["View", "Interface Theme", "Use System Setting"], None),
    ("ui.theme.light", "Light", &["View", "Interface Theme", "Light"], None),
    ("ui.theme.dark", "Dark", &["View", "Interface Theme", "Dark"], None),
    ("ui.theme", "Interface Theme", &[], None),
    ("ui.saveformat.dxf", "DXF", &["File", "Default Save Format", "DXF"], None),
    ("ui.saveformat.dwg", "DWG", &["File", "Default Save Format", "DWG"], None),
    ("ui.saveformat", "Default Save Format", &[], None),
    ("ui.saveversion.2018", "Version 2018", &["File", "Default Save Format", "Version 2018"], None),
    ("ui.saveversion.2013", "Version 2013", &["File", "Default Save Format", "Version 2013"], None),
    ("ui.saveversion.2010", "Version 2010", &["File", "Default Save Format", "Version 2010"], None),
    ("ui.saveversion.2007", "Version 2007", &["File", "Default Save Format", "Version 2007"], None),
    ("ui.saveversion.2004", "Version 2004", &["File", "Default Save Format", "Version 2004"], None),
    ("ui.saveversion.2000", "Version 2000", &["File", "Default Save Format", "Version 2000"], None),
    ("ui.saveversion", "Default Save Version", &[], None),
    ("ui.toggle.menubar", "In-window Menu Bar", &["Window", "In-window Menu Bar"], None),
    ("ui.toggle.toolrail", "Tool Rail", &["Window", "Tool Rail"], None),
    ("ui.hidepalettes", "Hide Palettes", &["Window", "Hide Palettes"], None),
    ("ui.resetpalettes", "Reset Palettes", &["Window", "Reset Palettes"], None),
    ("ui.start", "Start", &["Window", "Start"], None),
    ("ui.dialog.layers", "Layer Properties Manager", &["Window", "Layers"], None),
    // Tool bar drop-down lists (Layers and Styles tool bars); `{name}` makes one current.
    ("ui.combo.layer", "Current layer", &[], None),
    ("ui.combo.textstyle", "Text Style", &[], None),
    ("ui.combo.dimstyle", "Dimension Style", &[], None),
    ("ui.combo.tablestyle", "Table Style", &[], None),
    ("ui.combo.mleaderstyle", "Multileader Style", &[], None),
    ("ui.dialog.blocks", "Blocks", &[], None),
    ("ui.dialog.qselect", "Quick Select...", &[], None),
    ("ui.dialog.parameters", "Parameters Manager", &["Window", "Parameters Manager"], None),
    ("ui.dialog.dsettings", "Drafting Settings...", &[], None),
    // Master V3 V3-PF-01/07: frame times to a CSV on the user's computer (zoom/pan lag evidence).
    ("perfrecord", "Record Performance", &["Help", "Record Performance"], None),
    ("ui.cui.shortcuts", "Customization Shortcuts...", &["Tools", "Customize", "Customization Shortcuts..."], None),
    ("ui.dialog.about", "About UbotCAD", &["Help", "About UbotCAD"], None),
    ("ui.dialog.notifications", "Notifications", &["Help", "Notifications"], None),
    ("ui.account", "Account...", &["Help", "Account..."], None),
    ("ui.account.signin", "Sign in", &[], None),
    ("ui.account.cancel", "Cancel sign-in", &[], None),
    ("ui.updates", "Check for Updates", &["Help", "Check for Updates"], None),
    ("ui.picore", "Connect to pi-core…", &["Help", "Connect to pi-core…"], None),
    ("ui.palette", "Command Palette...", &["Help", "Command Palette..."], None),
    ("ui.dialog.commands", "Command Reference", &["Help", "UbotCAD Help"], Some("F1")),
    ("ui.toggle.history", "Command History", &["Window", "Command History"], Some("F2")),
    ("ui.cmdline.lines", "Command Line History Lines", &[], None),
    ("ui.cmdline.clear", "Clear Command History", &[], None),
    ("ui.dialog.language", "Interface Language", &["Edit", "Interface Language"], None),
    ("ui.language", "Language", &[], None),
    ("ui.noop", "", &[], None),
    ("ui.quit", "Quit UbotCAD", &[], Some("Cmd+Q")),
];

/// Parameter-only panel actions remain available to control calls without offering unusable buttons.
pub(crate) fn command_hidden(id: &str) -> bool {
    matches!(id, "ui.panel.autohide" | "ui.panel.pin" | "ui.panel.peek")
}

pub fn is_ui_command(id: &str) -> bool {
    UI_COMMANDS.iter().any(|c| c.0 == id)
}

/// Run a UI-only command. `None` if `id` isn't one.
pub fn run_ui_command(app: &mut CadApp, id: &str, params: &Value) -> Option<Result<Value, String>> {
    // A pi-core request never reaches the interface (pickers, dialogs, panels). Other engine ids
    // fall through to the engine, which runs them without a dialog.
    if cadcraft_engine::remote::remote_input() {
        let lower = id.to_ascii_lowercase();
        let refused = lower.starts_with("ui.") || is_ui_command(&lower) || cadcraft_engine::remote::refusal(&lower, params).is_some();
        return refused.then(|| Err(cadcraft_engine::remote::REFUSAL.to_string()));
    }
    if id == "ui.fullscreen" {
        return Some(app.dispatch(id, params.clone()).result);
    }
    if let Some(result) = crate::i18n::with_language(app.language(), || crate::focus::route(app, id, params)) {
        return Some(result);
    }
    // Preview and rejected imports must not capture pending UI edits into the workspace.
    if id == "ui.workspace.import" {
        return crate::i18n::with_language(app.language(), || crate::wsprofile::commands::route(app, id, params));
    }
    // Pending interface edits belong to the command's undo step; automatic geometry repairs
    // belong to the existing drag instead of adding undo steps.
    let record = id != "ui.dock" || params.get("operation").and_then(Value::as_str) != Some("clamp");
    crate::wsprofile::observe(app, record);
    let result = crate::i18n::with_language(app.language(), || run_ui_command_inner(app, id, params));
    if result.is_some() {
        crate::wsprofile::observe(app, record);
    }
    result
}

fn run_ui_command_inner(app: &mut CadApp, id: &str, params: &Value) -> Option<Result<Value, String>> {
    if let Some(result) = crate::ai_draft::route(app, id, params) {
        return Some(result);
    }
    if let Some(result) = crate::ai_draft::ask_before_save(app, id, params) {
        return Some(result);
    }
    if crate::toolbars::combo::is_combo(id) {
        return Some(crate::toolbars::combo::route(app, id, params));
    }
    if id == "ui.density" {
        return Some((|| {
            let density = match params.get("density").and_then(Value::as_str) {
                Some("compact") => Density::Compact,
                Some("normal") => Density::Normal,
                Some("comfortable") => Density::Comfortable,
                _ => return Err(crate::tl!("density must be compact, normal or comfortable").to_string()),
            };
            let changed = crate::wsprofile::edit_layout(app, |layout| {
                layout.density = density;
                Ok(())
            })?;
            Ok(json!({"density": density, "changed": changed}))
        })());
    }
    if let Some(result) = crate::autohide::route(app, id, params) {
        return Some(result);
    }
    if let Some(result) = crate::wsprofile::commands::route(app, id, params) {
        return Some(result);
    }
    if let Some(result) = crate::shortcuts::route(app, id, params) {
        return Some(result);
    }
    if let Some(result) = crate::quick_access::route(app, id, params) {
        return Some(result);
    }
    if let Some(result) = crate::palette::route(app, id, params) {
        return Some(result);
    }
    if let Some(result) = crate::customize::alias_tab::route(app, id, params) {
        return Some(result);
    }
    if let Some(result) = crate::customize::route(app, id, params) {
        return Some(result);
    }
    if let Some(result) = crate::ribbon::route(app, id, params) {
        return Some(result);
    }
    if let Some(result) = crate::toolbars::route(app, id, params) {
        return Some(result);
    }
    if let Some(result) = crate::account::route(app, id, params) {
        return Some(result);
    }
    if let Some(result) = crate::updates::route(app, id) {
        return Some(result);
    }
    if let Some(result) = crate::picore::route(app, id) {
        return Some(result);
    }
    if let Some(result) = crate::assistant::panel::route(app, id, params) {
        return Some(result);
    }
    if let Some(result) = crate::spacemouse::route(app, id, params) {
        return Some(result);
    }
    if let Some(r) = crate::fielddlg::route(app, id, params) {
        return Some(r);
    }
    if let Some(r) = crate::fontmgr::route(app, id, params) {
        return Some(r);
    }
    if let Some(r) = crate::xrefs::route(app, id, params) {
        return Some(r);
    }
    if let Some(r) = crate::image_attach::route(app, id, params) {
        return Some(r);
    }
    if let Some(r) = crate::pdf_import::route(app, id, params) {
        return Some(r);
    }
    if let Some(r) = crate::bedit::route(app, id, params) {
        return Some(r);
    }
    if let Some(r) = crate::ubplot::route(app, id, params) {
        return Some(r);
    }
    if let Some(r) = crate::managers::route(app, id, params) {
        return Some(r);
    }
    if matches!(id, "ui.dock" | "ui.dock.reset") {
        return Some(crate::docking::command(app, id == "ui.dock.reset", params));
    }
    if id == "ui.dialog.blocks" {
        return run_ui_command_inner(app, "ui.panel.blocks", params);
    }
    if matches!(
        id,
        "ui.panel.properties"
            | "ui.panel.layers"
            | "ui.panel.fonts"
            | "ui.panel.lisp"
            | "ui.panel.toolsets"
            | "ui.panel.externalreferences"
            | "ui.panel.blocks"
            | "ui.panel.history"
    ) {
        let panel = match id {
            "ui.panel.toolsets" => "toolSets",
            "ui.panel.externalreferences" => "externalReferences",
            _ => id.strip_prefix("ui.panel.").unwrap_or_default(),
        };
        // Ctrl+1 and the Window menu show and hide the Properties and Layers palettes, as in
        // AutoCAD, so the drawing can have the room; JSON calls only open them.
        // On an auto-hide strip, one is closed with the strip, leaving the whole drawing area.
        let hideable = match id {
            "ui.panel.properties" => Some((crate::docking::Panel::Properties, crate::tl!("Properties"))),
            "ui.panel.layers" => Some((crate::docking::Panel::Layers, crate::tl!("Layers"))),
            _ => None,
        };
        if let Some((which, name)) = hideable.filter(|_| params.is_null()) {
            let on_edge = crate::autohide::on_edge(app, which);
            if on_edge || crate::docking::showing(&app.ui.docking.layout, which) {
                let r = if on_edge {
                    crate::autohide::close(app, which)
                } else {
                    crate::docking::command(app, false, &json!({"operation":"close", "panel":panel}))
                };
                if r.is_ok() {
                    let key = shortcut_hint(app, id);
                    app.set_status(crate::tf!("{panel} hidden; {key} shows it again", panel = name, key = key));
                }
                return Some(r);
            }
        }
        return Some(crate::docking::command(app, false, &json!({"operation":"open", "panel":panel})));
    }
    // QUICKCALC typed or from a menu opens the palette; with parameters it is CAL.
    if id == "ui.panel.quickcalc" || (matches!(id, "quickcalc" | "qc") && params.is_null()) {
        // Ctrl+8 and the Window menu hide it again, as in AutoCAD.
        let panel = crate::docking::Panel::QuickCalc;
        if id == "ui.panel.quickcalc" && params.is_null() && crate::docking::showing(&app.ui.docking.layout, panel) {
            return Some(crate::docking::command(app, false, &json!({"operation":"close", "panel":panel.id()})));
        }
        return Some(crate::palettes::quickcalc::open(app));
    }
    if let Some(r) = crate::plotstyles::route(app, id, params) {
        return Some(r);
    }
    if let Some(r) = crate::options::route(app, id, params) {
        return Some(r);
    }
    let toggle = |b: &mut bool, p: &Value| {
        *b = p.get("on").and_then(Value::as_bool).unwrap_or(!*b);
    };
    // When a file command should ask for a file. The `ui.*` commands are the pickers; the engine's
    // OPEN/SAVEAS/QSAVE ask only when typed or chosen from a menu (no parameters), so JSON calls
    // never open a picker.
    let no_path =
        if id.starts_with("ui.") { params.is_null() || (params.get("path").is_none() && params.get("data").is_none()) } else { params.is_null() };
    if let Some(r) = crate::cui::route(app, id) {
        return Some(r);
    }
    if id == RECENT_CLEAR {
        app.ui.recent_files.clear();
        return Some(Ok(Value::Null));
    }
    if let Some(i) = id.strip_prefix(RECENT_ITEM).and_then(|n| n.parse::<usize>().ok()) {
        let Some(path) = app.ui.recent_files.get(i).cloned() else { return Some(Err(format!("no recent file {i}"))) };
        app.open_path(&path);
        return Some(Ok(Value::Null));
    }
    let r = match id {
        "ui.language" => {
            if params.get("lang").and_then(Value::as_str) == Some("qps") {
                app.pseudo_locale = true;
                return Some(Ok(json!({"interfaceLanguage": "qps", "shown": "qps"})));
            }
            let Some(preference) = params.get("lang").and_then(Value::as_str).and_then(crate::i18n::Preference::parse) else {
                return Some(Err(format!("language must be {}", crate::i18n::Preference::codes())));
            };
            app.pseudo_locale = false;
            app.ui.interface_language = preference;
            let shown = app.language();
            if shown != preference.resolve(&app.system_languages) {
                app.set_status(if preference.resolve(&app.system_languages) == "vi" {
                    crate::tl!("No font covers the Vietnamese interface")
                } else if preference.resolve(&app.system_languages) == "ko" {
                    crate::tl!("No font covers the Korean interface, so it stays in English. Install a Hangul font (Malgun Gothic or Nanum Gothic), or build with a Hang/Kore craft-fonts face.")
                } else {
                    crate::tl!("No Chinese font is installed, so the interface stays in English. Install one (Noto Sans CJK, for example) to use Chinese.")
                });
            }
            Ok(json!({"interfaceLanguage": preference.code(), "shown": shown}))
        }
        "ui.open" | "open" if no_path => {
            let picked = app.services.pick_open.as_ref().and_then(|f| f());
            if let Some(p) = picked {
                app.open_path(&p);
                Ok(Value::Null)
            } else {
                Ok(json!({"cancelled": true}))
            }
        }
        // Pick a template (.dwt or .dxf) and start a new drawing from it.
        "ui.newtemplate" => {
            if let Some(p) = app.services.pick_open.as_ref().and_then(|f| f()) {
                return Some(app.session.execute("new", &json!({ "template": p })).map_err(|e| e.to_string()));
            }
            Ok(json!({"cancelled": true}))
        }
        // RECOVER from the menu or typed: pick the file. Without a picker the engine asks for the
        // file name on the command line.
        "recover" if no_path && app.services.pick_open.is_some() => {
            if let Some(p) = app.services.pick_open.as_ref().and_then(|f| f()) {
                let r = app.run("recover", json!({ "path": p }));
                app.opened(r);
                Ok(Value::Null)
            } else {
                Ok(json!({"cancelled": true}))
            }
        }
        "ui.saveas" | "saveas" if no_path => {
            let title = app.session.state().map(|s| s.title.clone()).ok();
            let name = app.ui.save_format.suggested_name(title.as_deref());
            if let Some(p) = app.services.pick_save.as_ref().and_then(|f| f(&name)) {
                let result = app.session.execute("saveas", &saveas_params(&app.ui, &p)).map_err(|e| e.to_string());
                if let Ok(saved) = &result {
                    app.record_drawing_save(saved);
                    app.saved_file(&p);
                }
                return Some(result);
            }
            Ok(json!({"cancelled": true}))
        }
        "qsave" if no_path && app.session.state().is_ok_and(|s| s.path.is_none()) => return run_ui_command(app, "ui.saveas", &Value::Null),
        // EXPORTPDF from the menu or typed: ask where to save the PDF (PLOT and PRINT open the Plot
        // dialog, `managers::route`). JSON calls (scripts, control channel, MCP) always carry
        // params, never get here and never open a dialog.
        "exportpdf" if params.is_null() && app.session.state().is_ok() => {
            let pick = app.services.pick_save.as_ref()?;
            let title = app.session.state().map(|s| s.title.clone()).unwrap_or_default();
            let stem = std::path::Path::new(&title).file_stem().map(|s| s.to_string_lossy().to_string()).filter(|s| !s.is_empty());
            let Some(path) = pick(&app.plot_file_name(&format!("{}.pdf", stem.unwrap_or_else(|| "Drawing".into())))) else {
                return Some(Ok(json!({"cancelled": true})));
            };
            let r = app.session.execute("exportpdf", &json!({ "path": path })).map_err(|e| e.to_string());
            app.session.echo(match &r {
                Ok(_) => crate::tf!("Plotted to {path}", path = path),
                Err(e) => e.clone(),
            });
            if r.is_ok() {
                app.saved_file(&path);
            }
            r
        }
        "ui.sample" => {
            let d = cadcraft_engine::sample::default_sample();
            app.session.open_drawing(d, "Bracket", None);
            app.canvas.zoom_pending = true;
            app.ui.start_tab = false;
            Ok(Value::Null)
        }
        "ui.toggle.toolsets" => {
            if params.get("on").and_then(Value::as_bool) == Some(true) {
                return Some(crate::docking::command(app, false, &json!({"operation":"open", "panel":"toolSets"})));
            }
            toggle(&mut app.ui.show_toolsets, params);
            Ok(Value::Null)
        }
        "ui.toggle.palettes" => {
            toggle(&mut app.ui.show_palettes, params);
            if !app.ui.show_palettes && params.is_null() {
                let key = shortcut_hint(app, id);
                app.set_status(crate::tf!("Palettes hidden; {key} shows them again", key = key));
            }
            Ok(Value::Null)
        }
        "ui.toggle.toolbar" => {
            toggle(&mut app.ui.show_toolbar, params);
            Ok(Value::Null)
        }
        "ui.toggle.filetabs" => {
            toggle(&mut app.ui.show_file_tabs, params);
            Ok(Value::Null)
        }
        // Typed or chosen from a menu or the tool bar: ask for the file (or show the preview).
        "export" | "exp" | "import" | "imp" | "publish" | "pdfbook" | "preview" | "pre" | "wblock" | "w"
            if params.is_null() && app.session.state().is_ok() =>
        {
            return Some(crate::exchange::route(app, id));
        }
        "ui.toggle.statusbar" => {
            toggle(&mut app.ui.show_status_bar, params);
            Ok(Value::Null)
        }
        "ui.toggle.cmdline" => {
            toggle(&mut app.ui.show_command_line, params);
            Ok(Value::Null)
        }
        "ui.toggle.systemcursor" => {
            toggle(&mut app.ui.system_cursor, params);
            Ok(Value::Null)
        }
        "ui.toggle.viewcube" => {
            toggle(&mut app.ui.show_viewcube, params);
            Ok(Value::Null)
        }
        "ui.toggle.ucsicon" => {
            // The drawing's UCSICON too, so typed UCSICON ON shows it again.
            let on = params.get("on").and_then(Value::as_bool).unwrap_or(crate::viewcube::ucsicon(app) & 1 == 0);
            app.ui.show_ucs_icon = on;
            let v = crate::viewcube::ucsicon(app);
            if let Ok(d) = app.session.doc_mut() {
                d.header.set_i64("UCSICON", if on { v | 1 } else { v & !1 });
            }
            Ok(Value::Null)
        }
        "ui.toggle.menubar" => {
            toggle(&mut app.ui.in_window_menu, params);
            Ok(Value::Null)
        }
        "ui.toggle.toolrail" => {
            toggle(&mut app.ui.show_tool_rail, params);
            Ok(Value::Null)
        }
        "ui.theme.system" | "ui.theme.light" | "ui.theme.dark" => {
            let pref = crate::theme::ThemePref::parse(id.trim_start_matches("ui.theme.")).unwrap_or_default();
            set_theme(app, pref)
        }
        // `{"theme": "system"|"light"|"dark"}` sets the choice; without it, reports it.
        "ui.theme" => match params.get("theme").and_then(Value::as_str) {
            Some(name) => match crate::theme::ThemePref::parse(name) {
                Some(pref) => set_theme(app, pref),
                None => Err(format!("unknown theme \"{name}\" (system, light or dark)")),
            },
            None => Ok(theme_json(app)),
        },
        "ui.animations.system" | "ui.animations.on" | "ui.animations.off" => {
            let pref = crate::animation::AnimationPref::parse(id.trim_start_matches("ui.animations.")).unwrap_or_default();
            Ok(set_animations(app, pref))
        }
        // `{"animations": "system"|"on"|"off"}` sets the choice; without it, reports it.
        "ui.animations" => match params.get("animations").and_then(Value::as_str) {
            Some(name) => match crate::animation::AnimationPref::parse(name) {
                Some(pref) => Ok(set_animations(app, pref)),
                None => Err(format!("unknown animations choice \"{}\" (system, on or off)", name.chars().take(40).collect::<String>())),
            },
            None => Ok(animations_json(app)),
        },
        "ui.saveformat.dxf" | "ui.saveformat.dwg" => {
            let format = crate::SaveFormat::parse(id.trim_start_matches("ui.saveformat.")).unwrap_or_default();
            Ok(set_save_format(app, format))
        }
        // `{"format": "dxf"|"dwg"}` sets the default save format for new drawings; without it,
        // reports it.
        "ui.saveformat" => match params.get("format").and_then(Value::as_str) {
            Some(name) => match crate::SaveFormat::parse(name) {
                Some(format) => Ok(set_save_format(app, format)),
                None => Err(format!("unknown save format \"{name}\" (dxf or dwg)")),
            },
            None => Ok(json!({ "saveFormat": app.ui.save_format.as_str() })),
        },
        // `{"version": "2000"…"2018"}` sets the version new drawings are saved in; without it,
        // reports it.
        id if id.starts_with("ui.saveversion") => {
            let name = id
                .strip_prefix("ui.saveversion.")
                .map(str::to_string)
                .or_else(|| params.get("version").map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_string)));
            match name {
                Some(name) => match crate::SaveVersion::parse(&name) {
                    Some(v) => {
                        app.ui.save_version = v.year().to_string();
                        app.session.echo(crate::tf!("New drawings will be saved as version {v}", v = v));
                        Ok(json!({ "saveVersion": app.ui.save_version }))
                    }
                    None => Err(format!("unknown version \"{}\" (2000, 2004, 2007, 2010, 2013 or 2018)", name.chars().take(40).collect::<String>())),
                },
                None => Ok(json!({ "saveVersion": app.ui.save_version })),
            }
        }
        "ui.hidepalettes" => {
            app.ui.show_palettes = false;
            app.ui.show_toolsets = false;
            Ok(Value::Null)
        }
        "ui.resetpalettes" => {
            let (menu, theme, interface_language, save_format) = (app.ui.in_window_menu, app.ui.theme, app.ui.interface_language, app.ui.save_format);
            let (animations, save_version) = (app.ui.animations, std::mem::take(&mut app.ui.save_version));
            let downloaded = std::mem::take(&mut app.ui.downloaded);
            let picore_agent_name = std::mem::take(&mut app.ui.picore_agent_name);
            app.ui = crate::UiState {
                in_window_menu: menu,
                theme,
                animations,
                interface_language,
                save_format,
                save_version,
                downloaded,
                picore_agent_name,
                ..Default::default()
            };
            Ok(Value::Null)
        }
        "ui.start" => {
            app.ui.start_tab = true;
            Ok(Value::Null)
        }
        // The expanded command history (AutoCAD's text window; TEXTSCR opens it).
        "ui.toggle.history" | "textscr" => {
            let open = json!({"on": true});
            toggle(&mut app.cmd.expanded, if id == "textscr" { &open } else { params });
            Ok(json!({ "on": app.cmd.expanded }))
        }
        // `{"lines": n}`: how many history lines show above the command line (0–12); without it, reports it.
        "ui.cmdline.lines" => {
            if let Some(n) = params.get("lines").and_then(Value::as_u64) {
                app.ui.history_lines = n.min(crate::cmdline::MAX_LINES as u64) as usize;
            }
            Ok(json!({ "lines": app.ui.history_lines }))
        }
        "ui.cmdline.clear" => {
            app.session.log.clear();
            Ok(Value::Null)
        }
        "ui.dialog.language"
        | "ui.dialog.layers"
        | "ui.dialog.dsettings"
        | "ui.dialog.about"
        | "ui.dialog.notifications"
        | "ui.dialog.commands"
        | "ui.dialog.qselect"
        | "ui.dialog.parameters" => {
            app.ui.dialog = Some(id.trim_start_matches("ui.dialog.").to_string());
            Ok(Value::Null)
        }
        "ui.dialog.close" => {
            app.ui.dialog = None;
            Ok(Value::Null)
        }
        "ui.quit" => {
            app.quit_requested = true;
            Ok(Value::Null)
        }
        "ui.noop" => Ok(Value::Null),
        // From a menu or typed, closing asks about unsaved changes; JSON calls close without asking.
        "close" if params.is_null() => {
            app.request_close(None);
            Ok(Value::Null)
        }
        "closeall" if params.is_null() => {
            app.request_close_all();
            Ok(Value::Null)
        }
        "layer" | "la" | "layers" if params.is_null() => {
            app.ui.dialog = Some("layers".into());
            Ok(Value::Null)
        }
        // Typed or menu-invoked (no parameters) these open their dialogs; JSON calls run the command.
        "qselect" | "qs" if params.is_null() => {
            app.ui.dialog = Some("qselect".into());
            Ok(Value::Null)
        }
        "units" | "un" if params.is_null() => {
            app.ui.dialog = Some("units".into());
            Ok(Value::Null)
        }
        "parameters" | "par" if params.is_null() => {
            app.ui.dialog = Some("parameters".into());
            Ok(Value::Null)
        }
        "parametersclose" if params.is_null() => {
            if app.ui.dialog.as_deref() == Some("parameters") {
                app.ui.dialog = None;
            }
            Ok(Value::Null)
        }
        "dsettings" | "ds" | "se" if params.is_null() => {
            app.ui.dialog = Some("dsettings".into());
            Ok(Value::Null)
        }
        // Typed or from a menu (no parameters): the Hatch and Gradient dialog (HPDLGMODE 1) and the
        // Hatch Edit dialog. -HATCH, -HATCHEDIT and JSON calls keep the command line and the JSON form.
        "hatch" | "h" | "bh" | "gradient" | "gd" if params.is_null() && crate::hatchdlg::dialog_on(app) => {
            crate::hatchdlg::open_create(app, matches!(id, "gradient" | "gd"));
            Ok(Value::Null)
        }
        // Typed alone or from the Tools menu: Load/Unload Applications with its file picker.
        // `appload path`, scripts and JSON calls keep the command-line and JSON forms.
        // Typed alone or from the Tools menu: the host's file picker (Choose .NET Assembly). Without
        // a picker, scripts and `netload path` keep the command line.
        "netload" if params.is_null() && (app.services.pick_open_kind.is_some() || app.services.pick_open.is_some()) => {
            crate::appload::browse_netload(app);
            Ok(Value::Null)
        }
        // CUILOAD/MENULOAD typed alone or from Tools ▸ Customize: the host's picker. With a path,
        // in a script or as JSON they keep the command-line and JSON forms.
        "cuiload" | "menuload" if params.is_null() && crate::cui::browse(app) => Ok(Value::Null),
        // PERFRECORD: starts recording frame times, or stops and writes the recording.
        "perfrecord" => app.perf_record(params.get("seconds").and_then(Value::as_f64)),
        "ui.cui.shortcuts" => {
            crate::cui::open_shortcuts(app, params.get("group").and_then(Value::as_str));
            Ok(Value::Null)
        }
        "appload" | "ap" if params.is_null() => {
            crate::appload::open(app);
            Ok(Value::Null)
        }
        // RTS typed after NETLOAD of SHT.dll: its form (Form2). The JSON form runs without it.
        "netlpc.rts" if params.is_null() && cadcraft_engine::cmd::netlpc::find(&app.session, "rts").is_some() => {
            crate::rtsdlg::open(app);
            Ok(Value::Null)
        }
        // VC typed after NETLOAD of VC.dll: its form (Form1). The JSON form runs without it.
        "netlpc.vc" if params.is_null() && cadcraft_engine::cmd::netlpc::find(&app.session, "vc").is_some() => {
            crate::vcdlg::open(app);
            Ok(Value::Null)
        }
        // VD typed after NETLOAD of VD.dll: its form (MainFrm). The JSON form runs without it.
        "netlpc.vd" if params.is_null() && cadcraft_engine::cmd::netlpc::find(&app.session, "vd").is_some() => {
            crate::vddlg::open(app);
            Ok(Value::Null)
        }
        // VMC typed after NETLOAD of VD.dll: its section form (Form3). The JSON form runs without it.
        "netlpc.vmc" if params.is_null() && cadcraft_engine::cmd::netlpc::find(&app.session, "vmc").is_some() => {
            crate::vddlg::open_vmc(app);
            Ok(Value::Null)
        }
        // PRS typed after NETLOAD of PRS.dll: its Prokon support window. JSON calls run without it.
        "netlpc.prs" if params.is_null() && cadcraft_engine::cmd::netlpc::find(&app.session, "prs").is_some() => {
            crate::prsdlg::open(app);
            Ok(Value::Null)
        }
        // Typed or from the Edit menu: how spreadsheet cells paste. JSON calls keep the JSON form.
        "pastespec" if params.is_null() => {
            app.ui.dialog = Some(crate::sheetpaste::DIALOG.into());
            Ok(Value::Null)
        }
        // Typed or from the Insert menu: the Data Link dialog (Excel or CSV). JSON calls keep the JSON form.
        "datalink" if params.is_null() => {
            app.ui.dialog = Some(crate::datalinkdlg::DIALOG.into());
            Ok(Value::Null)
        }
        // Typed or from the Tools menu: the Command Aliases dialog. JSON calls keep the JSON form.
        "aliasedit" if params.is_null() => {
            crate::aliasdlg::open(app);
            Ok(Value::Null)
        }
        "hatchedit" | "he" if params.is_null() && app.session.state().is_ok() => {
            crate::hatchdlg::open_edit(app);
            Ok(Value::Null)
        }
        "properties" | "pr" | "props" | "ch" if params.is_null() => {
            crate::docking::command(app, false, &json!({"operation":"open", "panel":"properties"}))
        }
        _ => return None,
    };
    Some(r)
}

/// The key bound to `id` now (the user's own binding, else the default), or its menu name.
fn shortcut_hint(app: &CadApp, id: &str) -> String {
    let keys = app.ws.effective.layout.shortcuts.get(id).cloned().or_else(|| crate::shortcuts::defaults().remove(id));
    keys.and_then(|k| k.split(',').next().map(|k| k.trim().to_string()))
        .filter(|k| !k.is_empty())
        .unwrap_or_else(|| UI_COMMANDS.iter().find(|c| c.0 == id).map(|c| crate::i18n::t(c.1).to_string()).unwrap_or_else(|| id.to_string()))
}

/// SAVEAS parameters for a path picked in the Save dialog: the engine writes it in the default
/// save version (`Session::save_version`, kept in step with Options), whatever file the drawing
/// came from.
fn saveas_params(ui: &crate::UiState, path: &str) -> Value {
    match crate::SaveVersion::parse(&ui.save_version) {
        Some(v) => json!({ "path": path, "version": v.year() }),
        None => json!({ "path": path }),
    }
}

fn set_save_format(app: &mut CadApp, format: crate::SaveFormat) -> Value {
    app.ui.save_format = format;
    app.session.echo(crate::tf!("New drawings will be saved as {format}", format = format.as_str().to_ascii_uppercase()));
    json!({ "saveFormat": format.as_str() })
}

fn set_theme(app: &mut CadApp, pref: crate::theme::ThemePref) -> Result<Value, String> {
    app.ui.theme = pref;
    Ok(theme_json(app))
}

/// The theme choice and, for an explicit choice, the theme it shows (System resolves on the next
/// frame against the OS appearance; see `ui.inspect` → `theme`).
fn theme_json(app: &CadApp) -> Value {
    let shown = match app.ui.theme {
        crate::theme::ThemePref::System => app.shown_theme(),
        p => p.resolve(None),
    };
    json!({ "theme": app.ui.theme.as_str(), "shown": if shown == egui::Theme::Light { "light" } else { "dark" } })
}

fn set_animations(app: &mut CadApp, pref: crate::animation::AnimationPref) -> Value {
    app.ui.animations = pref;
    let shown = if app.shows_animations() { crate::tl!("On") } else { crate::tl!("Off") };
    app.session.echo(match pref {
        crate::animation::AnimationPref::System => crate::tf!("Animation effects follow the system setting ({shown})", shown = shown),
        _ => crate::tf!("Animation effects are {shown}", shown = shown),
    });
    animations_json(app)
}

/// The animation effects choice and whether the interface animates with it (System resolves
/// against the OS setting).
fn animations_json(app: &CadApp) -> Value {
    json!({ "animations": app.ui.animations.as_str(), "shown": app.shows_animations() })
}

/// A menu entry.
#[derive(Clone, Debug)]
pub enum Entry {
    Item { label: String, id: String, shortcut: Option<String>, enabled: bool },
    Sub { label: String, children: Vec<Entry> },
}

/// The full menu tree from the command registry plus UI commands, in registration order.
pub fn tree(app: &CadApp) -> Vec<(String, Vec<Entry>)> {
    let mut out: Vec<(String, Vec<Entry>)> = MENUS.iter().map(|m| (m.to_string(), Vec::new())).collect();
    let mut add = |path: &[&str], label: &str, id: &str, shortcut: Option<&str>, enabled: bool| {
        let Some((top, rest)) = path.split_first() else { return };
        let Some((_, entries)) = out.iter_mut().find(|(m, _)| m == top) else { return };
        let mut cur = entries;
        let n = rest.len();
        for (i, seg) in rest.iter().enumerate() {
            if i + 1 == n {
                cur.push(Entry::Item {
                    label: if seg.is_empty() { label.to_string() } else { seg.to_string() },
                    id: id.to_string(),
                    shortcut: match app.ws.effective.layout.shortcuts.get(id) {
                        Some(keys) => crate::shortcuts::menu_shortcut_label(crate::shortcuts::CURRENT, keys).and_then(|keys| {
                            keys.split(',').next().map(str::trim).filter(|key| !key.is_empty()).map(|key| key.replace("Ctrl+", "Cmd+"))
                        }),
                        None => shortcut.and_then(|label| crate::shortcuts::menu_shortcut_label(crate::shortcuts::CURRENT, label)),
                    },
                    enabled,
                });
            } else {
                let pos = cur.iter().position(|e| matches!(e, Entry::Sub { label, .. } if label == seg));
                let idx = match pos {
                    Some(p) => p,
                    None => {
                        cur.push(Entry::Sub { label: seg.to_string(), children: Vec::new() });
                        cur.len() - 1
                    }
                };
                let Some(Entry::Sub { children, .. }) = cur.get_mut(idx) else { return };
                cur = children;
            }
        }
    };
    for c in cadcraft_engine::command_specs() {
        if !c.menu.is_empty() {
            add(c.menu, c.label, c.id, c.shortcut, (c.enabled)(&app.session).is_ok());
        }
    }
    for (id, label, menu, sc) in UI_COMMANDS {
        // Only a host with a sign-in has an Account item, and only one with pi-core the pi-core
        // and assistant items; the web and ungated builds match upstream.
        if !menu.is_empty()
            && (*id != crate::account::COMMAND || crate::account::enabled(app))
            && (*id != crate::updates::COMMAND || crate::updates::enabled(app))
            && (*id != crate::picore::COMMAND || crate::picore::enabled(app))
            && (*id != crate::assistant::panel::COMMAND || crate::assistant::panel::enabled(app))
            && (*id != crate::pdf_import::COMMAND || crate::pdf_import::enabled())
        {
            if *id == crate::assistant::panel::COMMAND
                && let Some((_, parents)) = menu.split_last()
            {
                // Named as pi-core names the agent, so a rename there shows here.
                let name = crate::assistant::name::name(app);
                let path: Vec<&str> = parents.iter().copied().chain([name.as_str()]).collect();
                add(path.as_slice(), name.as_str(), id, *sc, true);
            } else {
                add(menu, label, id, *sc, true);
            }
        }
    }
    if let Some((_, window)) = out.iter_mut().find(|(m, _)| m == "Window") {
        let at = window.iter().position(|e| matches!(e, Entry::Item { id, .. } if id == "ui.toggle.toolbar")).map_or(window.len(), |i| i + 1);
        window.insert(at, Entry::Sub { label: "Toolbars".into(), children: crate::toolbars::menu_entries(app) });
        window.push(Entry::Sub { label: crate::tl!("Panels").into(), children: panel_entries(app) });
    }
    if let Some((_, file)) = out.iter_mut().find(|(m, _)| m == "File") {
        let at = file.iter().position(|e| matches!(e, Entry::Item { id, .. } if id == "open")).map_or(0, |i| i + 1);
        file.insert(at, Entry::Sub { label: crate::tl!("Open Recent").into(), children: recent_entries(app) });
    }
    let loaded = crate::cui::menus(app);
    // StructuralApps.cuix loaded with CUILOAD brings its own menu: not shown twice.
    if cadcraft_engine::cmd::netlpc::setup::installed(&app.session) && !loaded.iter().any(|(m, _)| m.eq_ignore_ascii_case(STRUCTURAL_APPS)) {
        out.push((STRUCTURAL_APPS.to_string(), structural_apps()));
    }
    out.extend(loaded);
    out
}

/// The menu LPC's StructuralApps.cuix puts on the menu bar after SAYHELLO (DemandLoad loaded).
pub const STRUCTURAL_APPS: &str = "StructuralApps";

/// StructuralApps' items, as its .cuix names them (LPC's own Vietnamese labels).
fn structural_apps() -> Vec<Entry> {
    let item = |label: &str, id: &str| Entry::Item { label: label.into(), id: id.into(), shortcut: None, enabled: true };
    let sub = |label: &str, children: Vec<Entry>| Entry::Sub { label: label.into(), children };
    vec![
        sub(
            "LoadApps",
            vec![
                sub(
                    "SubApps",
                    vec![
                        item("Load cột/vách", "vcload"),
                        item("Load dầm", "vdload"),
                        item("Load sàn", "shtload"),
                        item("Load thống kê", "tkload"),
                        item("Load prokon", "prsload"),
                    ],
                ),
                item("Load All", "netloadall"),
            ],
        ),
        sub(
            "Dầm",
            vec![
                item("Vẽ dầm VD", "vd"),
                item("Cắt mặt cắt MCN", "mcn"),
                item("Thống kê TKD", "tkd"),
                item("Vẽ dầm VMC", "vmc"),
                item("Thống kê TKMC", "tkmc"),
            ],
        ),
        sub("Cột/Vách", vec![item("Vẽ cột VC", "vc"), item("Hoàn thiện cột HTC", "htc"), item("Thống kê TKTC", "tktc")]),
        sub(
            "Sàn",
            vec![
                item("Rải thép sàn RTS", "rts"),
                item("Đánh số hiệu tự động SHT", "sht"),
                item("Đánh số hiệu tay SHTT", "shtt"),
                item("Thống kê TKS", "tks"),
            ],
        ),
        sub("Khác", vec![item("Thống kê ghi chú thép TKT", "tkt"), item("Prokon support PRS", "prs")]),
        item("About", "aboutst"),
    ]
}

/// The items of File ▸ Open Recent: the recent files by name, newest first, then Clear Recent Files.
pub fn recent_entries(app: &CadApp) -> Vec<Entry> {
    let mut entries: Vec<Entry> = app
        .ui
        .recent_files
        .iter()
        .enumerate()
        .map(|(i, path)| Entry::Item { label: file_name(path), id: format!("{RECENT_ITEM}{i}"), shortcut: None, enabled: true })
        .collect();
    let enabled = !app.ui.recent_files.is_empty();
    entries.push(Entry::Item { label: crate::tl!("Clear Recent Files").into(), id: RECENT_CLEAR.into(), shortcut: None, enabled });
    entries
}

/// The file name of `path` (the whole path when it has none).
pub(crate) fn file_name(path: &str) -> String {
    std::path::Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().to_string())
}

/// Turn a registry shortcut ("Cmd+Shift+Z") into the form shown on this platform: macOS symbols ("⇧⌘Z") or
/// Windows/Linux text ("Ctrl+Shift+Z"). `mac` comes from the runtime OS (`ctx.os()`), so the web build is right too.
pub(crate) fn shortcut_label(s: &str, mac: bool) -> String {
    if !mac {
        return s.replace("Cmd+", "Ctrl+");
    }
    let shift = if s.contains("Shift+") { "⇧" } else { "" };
    let cmd = if s.contains("Cmd+") { "⌘" } else { "" };
    format!("{shift}{cmd}{}", s.replace("Cmd+", "").replace("Shift+", ""))
}

pub(crate) fn entry_ui(ui: &mut egui::Ui, e: &Entry, clicked: &mut Option<String>) {
    entry_ui_with_ribbon(ui, e, clicked, None);
}

fn entry_ui_with_ribbon(ui: &mut egui::Ui, e: &Entry, clicked: &mut Option<String>, collapsed: Option<bool>) {
    match e {
        Entry::Item { label, id, enabled, .. } if id == "ui.ribbon.collapse" && collapsed.is_some() => {
            let mut checked = collapsed.unwrap_or(false);
            if ui.add_enabled(*enabled, egui::Checkbox::new(&mut checked, crate::i18n::t(label))).changed() {
                *clicked = Some(id.clone());
                ui.close();
            }
        }
        Entry::Item { label, id, enabled, .. } if crate::toolbars::menu_check_state(id).is_some() => {
            let mut shown = crate::toolbars::menu_check_state(id).unwrap_or(false);
            if ui.add_enabled(*enabled, egui::Checkbox::new(&mut shown, crate::i18n::t(label))).clicked() {
                *clicked = Some(id.clone());
                ui.close();
            }
        }
        Entry::Item { label, id, shortcut, enabled } => {
            let mut b = egui::Button::new(crate::i18n::t(label));
            if let Some(s) = shortcut {
                b = b.shortcut_text(shortcut_label(s, ui.ctx().os().is_mac()));
            }
            if ui.add_enabled(*enabled, b).clicked() {
                *clicked = Some(id.clone());
                ui.close();
            }
        }
        Entry::Sub { label, children } => {
            ui.menu_button(crate::i18n::menu(label), |ui| {
                for c in children {
                    entry_ui_with_ribbon(ui, c, clicked, collapsed);
                }
            });
        }
    }
}

pub fn menu_bar(app: &mut CadApp, ui: &mut egui::Ui) {
    let t = crate::theme::Tokens::get();
    let tree = tree(app);
    let collapsed = app.ws.effective.layout.ribbon.effective_mode() == RibbonMode::TabsOnly;
    let mut clicked = None;
    // Menu names are buttons of the density's interact height; Normal keeps the original 22 pt bar.
    let height = app.ws.effective.layout.density.metrics().interact_height + 2.0;
    egui::Panel::top("cc_menubar").exact_size(height).frame(egui::Frame::NONE.fill(t.chrome_dark).inner_margin(egui::Margin::symmetric(6, 0))).show(
        ui,
        |ui| {
            // Preserve scrolling, ribbon menu state and upstream hover switching.
            egui::ScrollArea::horizontal().id_salt("cc_menubar_scroll").auto_shrink([false, false]).show(ui, |ui| {
                egui::MenuBar::new().ui(ui, |ui| {
                    // Titles first, so a hovered title can take over before any menu is drawn.
                    let titles: Vec<egui::Response> = tree.iter().map(|(name, _)| ui.add(egui::Button::new(crate::i18n::menu(name)))).collect();
                    switch_on_hover(ui.ctx(), &titles);
                    for ((_, entries), title) in tree.iter().zip(&titles) {
                        egui::Popup::menu(title).show(|ui| {
                            for e in entries {
                                entry_ui_with_ribbon(ui, e, &mut clicked, Some(collapsed));
                            }
                        });
                    }
                });
            });
        },
    );
    if let Some(id) = clicked {
        activate(app, &id);
    }
}

/// The menu bar's menus behind one button, for when the bar itself is hidden.
pub fn menu_button(app: &mut CadApp, ui: &mut egui::Ui, size: f32) {
    let tree = tree(app);
    let collapsed = app.ws.effective.layout.ribbon.effective_mode() == RibbonMode::TabsOnly;
    let mut clicked = None;
    let response = crate::icons::button(ui, crate::icons::Icon::Menu, size, crate::tl!("Menu"), false);
    egui::Popup::menu(&response).id(response.id.with("cc_menu_button")).show(|ui| {
        for (name, entries) in &tree {
            ui.menu_button(crate::i18n::menu(name), |ui| {
                for e in entries {
                    entry_ui_with_ribbon(ui, e, &mut clicked, Some(collapsed));
                }
            });
        }
    });
    if let Some(id) = clicked {
        activate(app, &id);
    }
}

/// While one menu of the bar is open, pointing at another title opens that menu instead.
fn switch_on_hover(ctx: &egui::Context, titles: &[egui::Response]) {
    let is_open = |title: &egui::Response| egui::Popup::is_id_open(ctx, egui::Popup::default_response_id(title));
    if !titles.iter().any(is_open) {
        return;
    }
    // A click on a title toggles its menu by itself.
    if let Some(title) = titles.iter().find(|t| t.hovered() && !t.clicked() && !is_open(t)) {
        egui::Popup::open_id(ctx, egui::Popup::default_response_id(title));
    }
}

/// Like choosing a menu item: starts the command interactively.
pub fn activate(app: &mut CadApp, id: &str) {
    if id.eq_ignore_ascii_case("ui.fullscreen") {
        let gesture = app.command_context.input(|input| input.pointer.any_click());
        let _ = crate::fullscreen::dispatch(app, gesture);
        return;
    }
    if matches!(id, "ui.focusmode" | "cleanscreenon" | "cleanscreenoff") {
        app.start(id);
        return;
    }
    app.cmd.buffer.clear();
    // A loaded LPC .NET command (the StructuralApps menu's `^C^CVD`): as typed, its form first.
    if cadcraft_engine::find_command(id).is_none()
        && let Some(net) = cadcraft_engine::cmd::netlpc::find(&app.session, id).map(|c| c.id)
    {
        app.session.cancel();
        match run_ui_command(app, &format!("netlpc.{net}"), &Value::Null) {
            Some(Err(error)) => app.session.echo(error),
            Some(Ok(_)) => {}
            None => app.start(id),
        }
        return;
    }
    app.start(id);
}

/// Run `id` with default parameters without cancelling the active command, as the drafting
/// toggles (F3, F7-F12, the status bar buttons) are in AutoCAD.
pub fn run_transparent(app: &mut CadApp, id: &str) {
    match app.session.execute(id, &json!({})) {
        Ok(v) => {
            if let Some(m) = v.get("message").and_then(Value::as_str) {
                app.session.echo(m.to_string());
            }
        }
        Err(_) => {
            let _ = app.run(id, json!({}));
        }
    }
}

/// Keyboard shortcuts and function keys.
pub fn shortcuts(app: &mut CadApp, ctx: &egui::Context) {
    crate::clipboard::mirror(app, ctx);
    crate::toolbars::claim_menu_key(ctx);
    crate::ribbon::render::claim_menu_key(app, ctx);
    let customize = app.ui.dialog.as_deref() == Some(crate::customize::DIALOG);
    // Customize keeps focus on its page buttons, so only a focused text field there owns the undo keys.
    let focused = ctx.egui_wants_keyboard_input();
    if (focused && (!customize || ctx.text_edit_focused())) || app.closing.is_some() {
        return;
    }
    let fire = crate::shortcuts::pressed(app, ctx);
    for id in &fire {
        // Customize edits the layout, so its undo keys must not reach the drawing behind it.
        let id = match (customize, id.as_str()) {
            (true, "u") => "ui.layout.undo",
            (true, "redo") => "ui.layout.redo",
            _ if focused => continue,
            _ => id.as_str(),
        };
        // A key assigned from a loaded customization file runs its macro (V3-CU-02); once the file
        // is unloaded the key says so instead of running a macro nobody loaded.
        if id.starts_with(crate::cui::RUN_COMMAND) || id.starts_with(crate::cui::RUN_TYPED) {
            if !crate::cui::shortcut_loaded(app, id) {
                app.session.echo(crate::tl!("This key ran a macro of a customization file that is not loaded now."));
            } else if let Some(Err(e)) = crate::cui::route(app, id) {
                app.session.echo(e);
            }
            continue;
        }
        // ISOPLANE (F5, Ctrl+E) switches the plane without cancelling the active command.
        if id == "isoplane" {
            if let Some(m) = app.session.execute(id, &json!({})).ok().and_then(|v| v.get("message").and_then(Value::as_str).map(str::to_string)) {
                app.session.echo(m);
            }
            continue;
        }
        // Toggles run transparently (they don't cancel the active command).
        let transparent = ["osnap", "grid", "ortho", "snap", "polar", "otrack", "dynmode", "pickstyle"].contains(&id);
        // A palette key acts as its Window menu item (no parameters): Ctrl+1 and Ctrl+8 hide the
        // palette when it shows. `run_transparent`'s `{}` would only ever open it.
        if id.starts_with("ui.panel.") {
            if let Err(e) = app.run(id, Value::Null) {
                app.session.echo(e);
            }
        } else if transparent || id.starts_with("ui.") {
            run_transparent(app, id);
        } else {
            activate(app, id);
        }
    }
}

/// Unknown capabilities remain visible as disabled entries and stay in the profile.
pub fn panel_entries(app: &CadApp) -> Vec<Entry> {
    let mut entries: Vec<_> = crate::docking::Panel::ALL
        .iter()
        .chain(crate::docking::Panel::ON_DEMAND)
        .filter(|panel| **panel != crate::docking::Panel::Canvas)
        .filter(|panel| **panel != crate::docking::Panel::Assistant || crate::assistant::panel::enabled(app))
        .map(|panel| Entry::Item {
            label: panel.label().into(),
            id: format!("ui.panel.{}", panel.id().to_ascii_lowercase()),
            shortcut: None,
            enabled: true,
        })
        .collect();
    for id in &app.ws.report.unknown_panels {
        let label = if id.eq_ignore_ascii_case("sheetset") {
            crate::tl!("Sheet Set (not available in this version)").to_string()
        } else {
            crate::tf!("{name} (not available in this version)", name = id)
        };
        entries.push(Entry::Item { label, id: "ui.noop".into(), shortcut: None, enabled: false });
    }
    entries
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use cadcraft_engine::Session;
    use cadcraft_engine::cmd::file::{IoHooks, io, set_io};
    use serde_json::{Value, json};

    use crate::{CadApp, Services};

    fn fake_plot(_: &cadcraft_doc::Drawing, _: &cadcraft_doc::Space, _: &Value) -> Result<Vec<u8>, String> {
        Ok(b"%PDF-1.4 test".to_vec())
    }

    /// An app whose save dialog records the suggested name and answers `answer`.
    fn app_with_picker(answer: Option<String>) -> (CadApp, Rc<RefCell<Vec<String>>>) {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&asked);
        let services = Services {
            pick_open: None,
            pick_save: Some(Box::new(move |name: &str| {
                log.borrow_mut().push(name.to_string());
                answer.clone()
            })),
            ..Services::default()
        };
        (CadApp::new(Session::new(), services), asked)
    }

    #[test]
    fn plot_and_print_open_the_plot_dialog_and_exportpdf_asks_for_a_file() {
        // The hooks are set once per process; UBPLOT scans in other lib tests hash through the writer.
        set_io(IoHooks {
            read: |_, _| Err("no reader in tests".into()),
            write: |d, _| Ok(cadcraft_io::write_dxf(d).into_bytes()),
            plot: Some(fake_plot),
        });
        if io().and_then(|h| h.plot).is_none() {
            return; // another test installed hooks without a plotter first
        }
        let path = std::env::temp_dir().join(format!("cadcraft-print-test-{}.pdf", std::process::id()));
        let ps = path.to_string_lossy().to_string();
        let _ = std::fs::remove_file(&path);
        let (mut app, asked) = app_with_picker(Some(ps.clone()));

        // Toolbar, menu, Cmd+P and typed PRINT open the Plot dialog; its OK asks for the file.
        app.start("plot");
        assert_eq!(app.ui.dialog.as_deref(), Some("plot"));
        app.ui.dialog = None;
        app.cmdline("print");
        assert_eq!(app.ui.dialog.as_deref(), Some("plot"));
        assert!(asked.borrow().is_empty());

        // EXPORTPDF asks where to save straight away.
        app.start("exportpdf");
        assert_eq!(*asked.borrow(), vec!["Drawing1.pdf".to_string()]);
        assert!(std::fs::read(&path).unwrap().starts_with(b"%PDF"));
        assert!(app.session.log.iter().any(|l| l.contains(&ps)));
        let _ = std::fs::remove_file(&path);

        // With a PDF folder in Options the dialog opens in it (UBOT CAD góp ý 09/11 #3).
        let dir = std::env::temp_dir().to_string_lossy().into_owned();
        app.run("options", json!({ "plotFolder": dir })).unwrap();
        app.start("exportpdf");
        let expected = std::path::Path::new(&dir).join("Drawing1.pdf").to_string_lossy().into_owned();
        assert_eq!(asked.borrow().last(), Some(&expected));
        let _ = std::fs::remove_file(&path);

        // Programmatic calls never open a dialog.
        app.ui.dialog = None;
        let r = app.run("plot", json!({})).unwrap();
        assert!(r["data"].is_string());
        assert_eq!(asked.borrow().len(), 2);
        assert!(app.ui.dialog.is_none());
    }

    #[test]
    fn cancelled_export_writes_nothing() {
        let (mut app, asked) = app_with_picker(None);
        app.start("exportpdf");
        assert_eq!(asked.borrow().len(), 1);
        assert!(app.session.running.is_none());
    }
}

#[cfg(test)]
mod shortcut_label_tests {
    use super::shortcut_label;

    #[test]
    fn shortcut_label_per_platform() {
        assert_eq!(shortcut_label("Cmd+Shift+Z", true), "⇧⌘Z");
        assert_eq!(shortcut_label("Cmd+Z", true), "⌘Z");
        assert_eq!(shortcut_label("Cmd+Shift+Z", false), "Ctrl+Shift+Z");
        assert_eq!(shortcut_label("Cmd+Z", false), "Ctrl+Z");
        assert_eq!(shortcut_label("Shift+F3", false), "Shift+F3");
        assert_eq!(shortcut_label("Shift+F3", true), "⇧F3");
        assert_eq!(shortcut_label("F1", false), "F1");
        assert_eq!(shortcut_label("F1", true), "F1");
    }
}

#[cfg(test)]
mod units_dialog_tests {
    use cadcraft_engine::Session;
    use serde_json::json;

    use crate::{CadApp, Services};

    #[test]
    fn units_typed_opens_dialog_json_runs_command() {
        let mut app = CadApp::new(Session::new(), Services::default());
        app.cmdline("UNITS");
        assert_eq!(app.ui.dialog.as_deref(), Some("units"));
        app.ui.dialog = None;
        app.start("un");
        assert_eq!(app.ui.dialog.as_deref(), Some("units"));
        app.ui.dialog = None;
        let r = app.run("units", json!({ "lunits": 4, "luprec": 3, "insunits": 4 })).unwrap();
        assert_eq!(r["lunits"], 4);
        assert!(app.ui.dialog.is_none(), "JSON calls never open dialogs");
        let h = &app.session.doc().unwrap().header;
        assert_eq!((h.i64("LUNITS", 0), h.i64("LUPREC", 0), h.i64("INSUNITS", 0)), (4, 3, 4));
    }
}
