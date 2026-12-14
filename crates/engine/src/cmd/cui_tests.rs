//! CUILOAD on synthetic customization files (written here, never files made by AutoCAD):
//! UbotCAD Master V3, V3-CU-01…V3-CU-05.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;
use crate::cmd::clipboard::xlsx_write::{zip_stored, zip_stored_bytes};

const MENU_GROUP: &str = r#"<?xml version="1.0"?>
<MenuGroup Name="LPCTOOLS" DisplayName="LPC Tools">
  <MacroGroup Name="M">
    <MenuMacro UID="M_TKT"><Macro type="Any"><Name>TKT</Name><Command>^C^CTKT</Command><HelpString>Thống kê thép</HelpString></Macro></MenuMacro>
    <MenuMacro UID="M_LINE"><Macro type="Any"><Name>Two lines</Name><Command>^C^C_LINE;0,0;10,0;;</Command></Macro></MenuMacro>
    <MenuMacro UID="M_LISP"><Macro type="Any"><Name>MenuBar</Name><Command>^P(defun c:x () (princ)) ^P^C^Cx</Command></Macro></MenuMacro>
    <MenuMacro UID="M_PAUSE"><Macro type="Any"><Name>Copy pause</Name><Command>^C^C_COPY \</Command></Macro></MenuMacro>
    <MenuMacro UID="M_CIRCLE"><Macro type="Any"><Name>Circle</Name><Command>^C^C_.circle</Command></Macro></MenuMacro>
  </MacroGroup>
</MenuGroup>"#;

const POP_MENUS: &str = r#"<?xml version="1.0"?>
<PopMenuRoot>
  <PopMenu UID="P1"><Alias>POP1</Alias><Name>LPC &amp;Tools</Name>
    <PopMenuRef pUID="P2" UID="R1" />
    <PopMenuItem IsSeparator="true" UID="S1" />
    <PopMenuItem UID="I1"><NameRef>&amp;About</NameRef><MenuItem><MacroRef MenuMacroID="M_CIRCLE" /></MenuItem></PopMenuItem>
  </PopMenu>
  <PopMenu UID="P2"><Name>Thép</Name>
    <PopMenuItem UID="I2"><Name>Thống kê TKT</Name><MenuItem><MacroRef MenuMacroID="M_TKT" /></MenuItem></PopMenuItem>
    <PopMenuItem UID="I3"><MenuItem><MacroRef MenuMacroID="M_LISP" /></MenuItem></PopMenuItem>
    <PopMenuRef pUID="P2" UID="R2" />
  </PopMenu>
  <PopMenu UID="P500"><Alias>POP500</Alias><Alias>GRIPS</Alias><Name>Context</Name></PopMenu>
</PopMenuRoot>"#;

const TOOLBARS: &str = r#"<?xml version="1.0"?>
<ToolbarRoot>
  <Toolbar ToolbarOrient="floating" ToolbarVisible="show" xval="200" yval="150" UID="T1"><Name>LPC</Name>
    <ToolbarButton UID="B1"><Name>Vẽ 2 nét</Name><MenuItem><MacroRef MenuMacroID="M_LINE" /></MenuItem></ToolbarButton>
    <ToolbarButton IsSeparator="true" UID="B2" />
    <ToolbarButton UID="B3"><Name>Missing</Name><MenuItem><MacroRef MenuMacroID="M_NONE" /></MenuItem></ToolbarButton>
  </Toolbar>
</ToolbarRoot>"#;

const ACCELERATORS: &str = r#"<?xml version="1.0"?>
<AcceleratorRoot>
  <Accelerator UID="A1"><Name>TKT</Name><MenuItem><MacroRef MenuMacroID="M_TKT" /></MenuItem><AcceleratorShortcutKey>CTRL+SHIFT+T</AcceleratorShortcutKey></Accelerator>
</AcceleratorRoot>"#;

#[test]
fn structuralapps_commands_follow_menu_lifetime_and_respect_lisp() {
    use crate::cmd::netlpc::find;
    let mut s = Session::new();
    let xml = MENU_GROUP.replace("LPCTOOLS", "StructuralApps").replace("^C^CTKT", "^C^CVC");
    let package = |text: &str| zip_stored(&[("MenuGroup.cui", text), ("PopMenuRoot.cui", POP_MENUS)]);
    assert!(find(&s, "vc").is_none());
    load(&mut s, "other.cuix", &package(&xml.replace("StructuralApps", "Other"))).unwrap();
    assert!(find(&s, "vc").is_none());
    load(&mut s, "test.cuix", &package(&xml)).unwrap();
    assert!(find(&s, "_.Vc").is_some());
    assert!(find(&s, "vd").is_none());
    assert!(s.netlpc.loaded.is_empty());
    load(&mut s, "test.cuix", &package(&xml.replace("^C^CVC", "^C^CVCLOAD"))).unwrap();
    assert!(find(&s, "vc").is_none());
    s.execute("vcload", &serde_json::Value::Null).unwrap();
    unload(&mut s, "StructuralApps").unwrap();
    assert!(find(&s, "vcload").is_none());
    assert!(find(&s, "vc").is_some(), "explicitly loaded tool stays available");
    let mut s = Session::new();
    s.cmdline("(defun c:vc () (princ))").unwrap();
    load(&mut s, "test.cuix", &package(&xml)).unwrap();
    assert!(find(&s, "vc").is_none());
}

fn cuix() -> Vec<u8> {
    zip_stored(&[("MenuGroup.cui", MENU_GROUP), ("PopMenuRoot.cui", POP_MENUS), ("ToolbarRoot.cui", TOOLBARS), ("AcceleratorRoot.cui", ACCELERATORS)])
}

fn action(items: &[Item], label_is: &str) -> Action {
    items
        .iter()
        .find_map(|i| match i {
            Item::Action { label, action, .. } if label == label_is => Some(action.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no item {label_is} in {items:?}"))
}

#[test]
fn macros_become_commands_typed_lines_or_unsupported() {
    assert_eq!(action_of(r#"(command "rccdraw")"#), Action::NamedCall("rccdraw".into()));
    assert_eq!(action_of(r#"^C^C(COMMAND "Import_CTK")"#), Action::NamedCall("Import_CTK".into()));
    for bad in [r#"(command "a" "b")"#, r#"(command "a")(load "b")"#, r#"(command "copytext""#, r#"(command "a"))"#, r#"(command "a;b")"#] {
        assert!(matches!(action_of(bad), Action::Unsupported(_)));
    }
    assert_eq!(action_of("^C^CTKT"), Action::Command("TKT".into()));
    assert_eq!(action_of("*^C^C_.circle"), Action::Command("circle".into()));
    assert_eq!(action_of("^C^C_LINE;0,0;10,0;;"), Action::Typed("_LINE 0,0 10,0  ".into()));
    assert!(matches!(action_of("^P(load \"x.lsp\") ^P"), Action::Unsupported(_)));
    assert!(matches!(action_of("^C^C_COPY \\"), Action::Unsupported(_)));
    assert!(matches!(action_of("$M=$(if,$(getvar,tilemode),x)"), Action::Unsupported(_)));
    assert!(matches!(action_of("^C^C"), Action::Unsupported(_)));
    assert!(matches!(action_of("^C^C^B"), Action::Unsupported(_)));
}

/// V3-CU-01: menus (menu bar only, submenus nested, `&` access keys dropped), tool bars and
/// keyboard shortcuts with their macros.
#[test]
fn a_cuix_gives_menus_toolbars_and_shortcuts() {
    let g = parse(&cuix()).unwrap();
    assert_eq!((g.name.as_str(), g.display.as_str()), ("LPCTOOLS", "LPC Tools"));
    assert_eq!(g.macros, 5);
    assert_eq!(g.menus.iter().map(|m| m.label.as_str()).collect::<Vec<_>>(), ["LPC Tools"], "POP500 is a shortcut menu");
    let menu = &g.menus[0].items;
    assert!(matches!(menu.get(1), Some(Item::Separator)));
    assert_eq!(action(menu, "About"), Action::Command("circle".into()));
    let Some(Item::Sub { label, items }) = menu.first() else { panic!("{menu:?}") };
    assert_eq!(label, "Thép");
    assert_eq!(action(items, "Thống kê TKT"), Action::Command("TKT".into()));
    assert!(matches!(action(items, "MenuBar"), Action::Unsupported(_)), "the label falls back to the macro's name");
    assert_eq!(items.len(), 2, "a submenu that opens itself is not followed");
    let bar = &g.toolbars[0];
    assert_eq!(bar.label, "LPC");
    assert_eq!(bar.place, Some(BarPlace { dock: "floating".into(), shown: true, x: 200, y: 150 }));
    assert_eq!(action(&bar.items, "Vẽ 2 nét"), Action::Typed("_LINE 0,0 10,0  ".into()));
    assert!(matches!(action(&bar.items, "Missing"), Action::Unsupported(_)));
    assert_eq!(g.shortcuts.len(), 1);
    assert_eq!((g.shortcuts[0].keys.as_str(), &g.shortcuts[0].action), ("CTRL+SHIFT+T", &Action::Command("TKT".into())));
    assert_eq!(g.unsupported.len(), 2, "{:?}", g.unsupported);
}

/// The older single-XML .cui reads the same way.
#[test]
fn a_single_xml_cui_reads_too() {
    let strip = |x: &str| x.replace(r#"<?xml version="1.0"?>"#, "");
    let cui = format!(
        r#"<?xml version="1.0"?><CustSection>{}<MenuRoot>{}{}</MenuRoot></CustSection>"#,
        strip(MENU_GROUP),
        strip(POP_MENUS),
        strip(TOOLBARS)
    );
    let g = parse(cui.as_bytes()).unwrap();
    assert_eq!(g.name, "LPCTOOLS");
    assert_eq!(g.menus.len(), 1);
    assert_eq!(g.toolbars.len(), 1);
}

/// V3-CU-03: load, load again (replaces, no duplicate), unload; the session reports each.
#[test]
fn load_again_replaces_and_unload_removes() {
    let mut s = Session::new();
    let r = s.execute("cuiload", &json!({"name": "lpc.cuix", "data": crate::cmd::file::base64_encode(&cuix())})).unwrap();
    assert_eq!(r["group"], "LPCTOOLS");
    assert_eq!(r["menus"], json!(["LPC Tools"]));
    assert!(s.log.iter().any(|l| l.starts_with("Customization group LPCTOOLS loaded")), "{:?}", s.log);
    s.execute("cuiload", &json!({"name": "lpc.cuix", "data": crate::cmd::file::base64_encode(&cuix())})).unwrap();
    assert_eq!(s.cui.groups.len(), 1);
    s.execute("cuiunload", &json!({"group": "lpctools"})).unwrap();
    assert!(s.cui.groups.is_empty());
    assert!(s.execute("cuiunload", &json!({"group": "lpctools"})).is_err());
}

/// V3-CU-04/05: damaged, hostile or oversized files are refused and nothing is loaded; a macro
/// never runs at load.
#[test]
fn hostile_files_are_refused() {
    let xxe = r#"<?xml version="1.0"?><!DOCTYPE m [<!ENTITY x SYSTEM "file:///c:/windows/win.ini">]><MenuGroup Name="X">&x;</MenuGroup>"#;
    assert!(parse(xxe.as_bytes()).unwrap_err().contains("DOCTYPE"));
    let laughs = zip_stored(&[("MenuGroup.cui", r#"<!DOCTYPE l [<!ENTITY a "aaaa">]><MenuGroup Name="L">&a;</MenuGroup>"#)]);
    assert!(parse(&laughs).is_err());
    assert!(parse(b"PK\x03\x04 not a zip").is_err());
    assert!(parse(b"").is_err());
    assert!(parse(b"plain text").is_err());
    assert!(parse(&zip_stored(&[("readme.txt", "hello")])).is_err(), "no MenuGroup.cui");
    let big = "x".repeat(MAX_PART + 1);
    assert!(parse(&zip_stored(&[("MenuGroup.cui", &big)])).unwrap_err().contains("larger than"));
    // A part named to climb out of a folder is never extracted: only the known parts are read.
    let climb = zip_stored(&[("../../evil.cui", "<MenuGroup Name=\"E\"/>"), ("MenuGroup.cui", MENU_GROUP)]);
    assert_eq!(parse(&climb).unwrap().name, "LPCTOOLS");
    // Loading runs nothing: the document is unchanged and no LISP function was defined.
    let mut s = Session::new();
    s.execute("cuiload", &json!({"name": "lpc.cuix", "data": crate::cmd::file::base64_encode(&cuix())})).unwrap();
    assert!(!s.lisp_defines_command("x"));
    assert!(s.doc().unwrap().space(&crate::doc::Space::Model).is_none_or(|m| m.iter().next().is_none()));
}

#[test]
fn deep_and_wide_menus_are_bounded() {
    let mut pops = String::from("<PopMenuRoot>");
    for i in 0..40 {
        pops.push_str(&format!(
            r#"<PopMenu UID="P{i}">{}<Name>M{i}</Name><PopMenuRef pUID="P{}" UID="R{i}"/></PopMenu>"#,
            if i == 0 { "<Alias>POP1</Alias>" } else { "" },
            i + 1
        ));
    }
    pops.push_str("</PopMenuRoot>");
    let g = parse(&zip_stored(&[("MenuGroup.cui", MENU_GROUP), ("PopMenuRoot.cui", &pops)])).unwrap();
    let mut depth = 0;
    let mut items = &g.menus[0].items;
    while let Some(Item::Sub { items: next, .. }) = items.first() {
        depth += 1;
        items = next;
    }
    assert!(depth < MAX_DEPTH, "{depth}");
}

/// LPC's own StructuralApps.cuix (not committed): `UBOTCAD_CUIX=<path> cargo test -p
/// cadcraft-engine --lib cui -- --ignored`.
#[test]
#[ignore = "needs LPC's StructuralApps.cuix (UBOTCAD_CUIX)"]
fn lpc_structural_apps_cuix() {
    let path = std::env::var("UBOTCAD_CUIX").expect("UBOTCAD_CUIX");
    let g = parse(&std::fs::read(&path).unwrap()).unwrap();
    eprintln!(
        "{} menus {:?} toolbars {:?} macros {} unsupported {:?}",
        g.name,
        g.menus.iter().map(|m| &m.label).collect::<Vec<_>>(),
        g.toolbars.iter().map(|m| (&m.label, m.items.len())).collect::<Vec<_>>(),
        g.macros,
        g.unsupported
    );
    assert_eq!(g.name, "STRUCTURALAPPS");
    assert!(g.menus.iter().any(|m| m.label == "StructuralApps"));
    let menu = serde_json::to_string(&g.menus).unwrap();
    for command in ["\"TKT\"", "\"VD\""] {
        assert!(menu.contains(command), "{command} in {menu}");
    }
    eprintln!("images {:?}", g.images.iter().map(|(k, v)| (k, v.len())).collect::<Vec<_>>());
    eprintln!("toolbars {}", serde_json::to_string(&g.toolbars).unwrap());
    assert!(!g.images.is_empty(), "its tool bar buttons carry their bitmaps");
}

/// A submenu opened from hundreds of places on every level would multiply; deep XML would
/// overflow the stack. Both stay bounded.
#[test]
fn multiplying_menus_and_deep_xml_are_bounded() {
    let mut pops = String::from("<PopMenuRoot>");
    for level in 0..6 {
        pops.push_str(&format!(r#"<PopMenu UID="L{level}">{}<Name>L{level}</Name>"#, if level == 0 { "<Alias>POP1</Alias>" } else { "" }));
        for i in 0..400 {
            pops.push_str(&format!(r#"<PopMenuRef pUID="L{}" UID="R{level}_{i}"/>"#, level + 1));
        }
        pops.push_str("</PopMenu>");
    }
    pops.push_str("</PopMenuRoot>");
    let g = parse(&zip_stored(&[("MenuGroup.cui", MENU_GROUP), ("PopMenuRoot.cui", &pops)])).unwrap();
    fn count(items: &[Item]) -> usize {
        items.iter().map(|i| 1 + if let Item::Sub { items, .. } = i { count(items) } else { 0 }).sum()
    }
    assert!(count(&g.menus[0].items) <= MAX_TOTAL_ITEMS);
    let deep = format!("{}{}", "<a>".repeat(100_000), "</a>".repeat(100_000));
    assert!(parse(&zip_stored(&[("MenuGroup.cui", &deep)])).unwrap_err().contains("nested deeper"));
}

const FLYOUT_MACROS: &str = r#"<?xml version="1.0"?>
<MenuGroup Name="FLY">
  <MacroGroup Name="M">
    <MenuMacro UID="M_A"><Macro type="Any"><Name>A</Name><Command>^C^CLINE</Command><SmallImage Name="RCDATA_16_LINE" /><LargeImage Name="Images\a32.BMP" /></Macro></MenuMacro>
    <MenuMacro UID="M_B"><Macro type="Any"><Name>B</Name><Command>^C^CCIRCLE</Command><SmallImage Name="b.png" /></Macro></MenuMacro>
    <MenuMacro UID="M_C"><Macro type="Any"><Name>C</Name><Command>^C^CARC</Command><SmallImage Name="missing.bmp" /></Macro></MenuMacro>
    <MenuMacro UID="M_D"><Macro type="Any"><Name>D</Name><Command>^C^CPLINE</Command><SmallImage Name="big.bmp" /></Macro></MenuMacro>
  </MacroGroup>
</MenuGroup>"#;

const FLYOUT_BARS: &str = r#"<?xml version="1.0"?>
<ToolbarRoot>
  <Toolbar UID="T_MAIN"><Alias>Main</Alias><Name>Main</Name>
    <ToolbarButton UID="B_A"><Name>Line</Name><MenuItem><MacroRef MenuMacroID="M_A" /></MenuItem></ToolbarButton>
    <ToolbarFlyout UID="F_1" ShowOwnIcon="false"><Name>Vẽ</Name><ToolbarReference ToolbarID="DRAW" /></ToolbarFlyout>
    <ToolbarFlyout UID="F_2" ToolbarRef="Nowhere"><Name>Lost</Name></ToolbarFlyout>
  </Toolbar>
  <Toolbar UID="T_DRAW" ToolbarVisible="hide"><Alias>Draw</Alias><Name>Draw</Name>
    <ToolbarButton UID="B_B"><Name>Circle</Name><MenuItem><MacroRef MenuMacroID="M_B" /></MenuItem></ToolbarButton>
    <ToolbarButton IsSeparator="true" UID="B_S" />
    <ToolbarButton UID="B_C"><Name>Arc</Name><MenuItem><MacroRef MenuMacroID="M_C" /></MenuItem></ToolbarButton>
    <ToolbarButton UID="B_D"><Name>Pline</Name><MenuItem><MacroRef MenuMacroID="M_D" /></MenuItem></ToolbarButton>
    <ToolbarFlyout UID="F_3"><Name>Back</Name><ToolbarReference>T_MAIN</ToolbarReference></ToolbarFlyout>
  </Toolbar>
</ToolbarRoot>"#;

fn icon_of(item: &Item) -> &str {
    match item {
        Item::Action { icon, .. } => icon,
        _ => "",
    }
}

/// V3-CU-01: a button shows the image the file holds for its macro (the small one, else the
/// large one; AutoCAD's own RCDATA images and images the file lacks leave it without), and a
/// flyout opens the buttons of the tool bar it names, by id or alias, one level deep.
#[test]
fn tool_bar_buttons_get_their_images_and_flyouts_their_buttons() {
    let big = vec![b'B'; MAX_IMAGE + 1];
    let file = zip_stored_bytes(&[
        ("MenuGroup.cui", FLYOUT_MACROS.as_bytes()),
        ("ToolbarRoot.cui", FLYOUT_BARS.as_bytes()),
        ("Images/A32.bmp", b"BM a32"),
        ("B.PNG", b"\x89PNG b"),
        ("big.bmp", &big),
    ]);
    let g = parse(&file).unwrap();
    assert_eq!(g.images.keys().map(String::as_str).collect::<Vec<_>>(), ["a32.bmp", "b.png"], "an image too large is left out");
    assert_eq!(g.images["a32.bmp"], b"BM a32");
    let main = &g.toolbars[0].items;
    assert_eq!(icon_of(&main[0]), "a32.bmp", "the large image when the small one is AutoCAD's own");
    let Item::Sub { label, items } = &main[1] else { panic!("{main:?}") };
    assert_eq!(label, "Vẽ");
    assert_eq!(items.len(), 4, "separators are left out of a flyout: {items:?}");
    assert_eq!(action(items, "Circle"), Action::Command("CIRCLE".into()));
    assert_eq!(icon_of(&items[0]), "b.png");
    assert_eq!(icon_of(&items[1]), "", "an image the file lacks");
    assert!(matches!(action(items, "Back"), Action::Unsupported(why) if why.contains("inside a flyout")));
    assert!(matches!(action(main, "Lost"), Action::Unsupported(why) if why.contains("nowhere")));
    let Some(Item::Sub { items: back, .. }) = g.toolbars[1].items.last() else { panic!("{:?}", g.toolbars[1]) };
    assert_eq!(action(back, "Line"), Action::Command("LINE".into()), "a flyout by the tool bar's id");
    let json = serde_json::to_string(&g).unwrap();
    assert!(!json.contains("BM a32"), "image bytes stay out of the report");
}

/// A file of many flyouts that each open a long tool bar stays bounded.
#[test]
fn many_flyouts_stay_bounded() {
    let mut bars = String::from(r#"<ToolbarRoot><Toolbar UID="LONG"><Name>Long</Name>"#);
    for i in 0..500 {
        bars.push_str(&format!(r#"<ToolbarButton UID="L{i}"><Name>b{i}</Name></ToolbarButton>"#));
    }
    bars.push_str("</Toolbar>");
    for t in 0..20 {
        bars.push_str(&format!(r#"<Toolbar UID="F{t}"><Name>F{t}</Name>"#));
        for i in 0..500 {
            bars.push_str(&format!(r#"<ToolbarFlyout UID="X{t}_{i}"><ToolbarReference ToolbarID="LONG" /></ToolbarFlyout>"#));
        }
        bars.push_str("</Toolbar>");
    }
    bars.push_str("</ToolbarRoot>");
    let g = parse(&zip_stored(&[("MenuGroup.cui", MENU_GROUP), ("ToolbarRoot.cui", &bars)])).unwrap();
    fn count(items: &[Item]) -> usize {
        items.iter().map(|i| 1 + if let Item::Sub { items, .. } = i { count(items) } else { 0 }).sum()
    }
    assert!(g.toolbars.iter().map(|b| count(&b.items)).sum::<usize>() <= MAX_TOTAL_ITEMS + g.toolbars.len());
}

const RIBBON: &str = r#"<?xml version="1.0"?>
<RibbonRoot>
  <RibbonPanelSourceCollection>
    <RibbonPanelSource UID="P_STEEL" Text="Steel"><Name>Thép</Name>
      <RibbonRow UID="R1">
        <RibbonCommandButton UID="C1" Text="Thống kê" ButtonStyle="LargeWithText" MenuMacroID="M_TKT" />
        <RibbonRowPanel UID="RP1">
          <RibbonRow UID="R2"><RibbonCommandButton UID="C2" Text="" ButtonStyle="SmallWithText" MenuMacroID="M_CIRCLE" /></RibbonRow>
          <RibbonRow UID="R3"><RibbonSeparator UID="S1" /><RibbonCommandButton UID="C3" Text="Gone" MenuMacroID="M_NONE" /></RibbonRow>
        </RibbonRowPanel>
        <RibbonSplitButton UID="SB" Text="Vẽ">
          <RibbonCommandButton UID="C4" Text="Hai nét" MenuMacroID="M_LINE" />
          <RibbonCommandButton UID="C5" Text="LISP" MenuMacroID="M_LISP" />
        </RibbonSplitButton>
      </RibbonRow>
      <RibbonPanelBreak UID="B1" />
      <RibbonRow UID="R4"><RibbonCommandButton UID="C6" Text="Slide-out" MenuMacroID="M_TKT" /></RibbonRow>
    </RibbonPanelSource>
    <RibbonPanelSource UID="P_ORPHAN" Text="Orphan"><RibbonRow><RibbonCommandButton UID="C7" MenuMacroID="M_TKT" /></RibbonRow></RibbonPanelSource>
    <RibbonPanelSource UID="P_EMPTY" Text="Empty"><RibbonRow /></RibbonPanelSource>
  </RibbonPanelSourceCollection>
  <RibbonTabSourceCollection>
    <RibbonTabSource Text="LPC" UID="T1"><Name>LPC Tools</Name>
      <RibbonPanelSourceReference UID="X1" PanelId="P_STEEL" />
      <RibbonPanelSourceReference UID="X2" PanelId="P_MISSING" />
      <RibbonPanelSourceReference UID="X3" PanelId="P_EMPTY" />
    </RibbonTabSource>
    <RibbonTabSource Text="Nothing" UID="T2"><RibbonPanelSourceReference UID="X4" PanelId="P_EMPTY" /></RibbonTabSource>
  </RibbonTabSourceCollection>
</RibbonRoot>"#;

/// V3-CU-01: a ribbon tab holds the panels it references, each panel its buttons in order with
/// the leading large ones counted; a split button is a submenu; empty and unreferenced panels
/// and tabs left without panels are not shown.
#[test]
fn ribbon_tabs_read_their_panels_and_buttons() {
    let g = parse(&zip_stored(&[("MenuGroup.cui", MENU_GROUP), ("RibbonRoot.cui", RIBBON)])).unwrap();
    assert_eq!(g.ribbon.len(), 1, "{:?}", g.ribbon);
    let tab = &g.ribbon[0];
    assert_eq!(tab.label, "LPC Tools");
    assert_eq!(tab.panels.len(), 1, "a missing or empty panel is left out");
    let panel = &tab.panels[0];
    assert_eq!((panel.label.as_str(), panel.large), ("Thép", 1));
    let items = &panel.items;
    assert_eq!(action(items, "Thống kê"), Action::Command("TKT".into()));
    assert_eq!(action(items, "Circle"), Action::Command("circle".into()), "no text: the macro's name");
    assert!(matches!(items.get(2), Some(Item::Separator)));
    assert!(matches!(action(items, "Gone"), Action::Unsupported(_)));
    let Some(Item::Sub { label, items: split }) = items.get(4) else { panic!("{items:?}") };
    assert_eq!(label, "Vẽ");
    assert_eq!(action(split, "Hai nét"), Action::Typed("_LINE 0,0 10,0  ".into()));
    assert!(matches!(action(split, "LISP"), Action::Unsupported(_)));
    assert_eq!(action(items, "Slide-out"), Action::Command("TKT".into()), "the slide-out part follows the panel");
    assert_eq!(items.len(), 6);
}
