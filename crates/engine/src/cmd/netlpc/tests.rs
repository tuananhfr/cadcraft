use cadcraft_doc::EntityKind;
use serde_json::json;

use super::*;

/// A stand-in for TD.dll: a PE file with .NET metadata built against AutoCAD's managed API.
fn fake_dll(name: &str) -> String {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("ubotcad-netlpc-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, b"MZ\x90\x00 ... BSJB ... accoremgd ... acdbmgd").unwrap();
    path.to_string_lossy().into_owned()
}

/// A block of one line plus attribute definitions.
fn define(s: &mut Session, name: &str, tags: &[&str]) {
    let mut hs = vec![s.execute("line", &json!({"points": [[0, 0], [10, 0]]})).unwrap()["handles"][0].clone()];
    for (i, tag) in tags.iter().enumerate() {
        hs.push(s.execute("attdef", &json!({"tag": tag, "default": "-", "at": [0, i], "height": 1})).unwrap()["handle"].clone());
    }
    s.execute("block", &json!({"name": name, "base": [0, 0], "handles": hs, "keep": "delete"})).unwrap();
}

/// A drawing with the TDC block (attributes STT, SH, X, Y), the pile block COC (STT, SHC) and
/// the layer PILE-1.
fn session() -> Session {
    let mut s = Session::new();
    define(&mut s, "TDC", &["STT", "SH", "X", "Y"]);
    define(&mut s, "COC", &["STT", "SHC"]);
    s.cmdline(r#"(command "_.-layer" "_m" "PILE-1" "_s" "0" "")"#).unwrap();
    s
}

/// A pile reference on `layer`.
fn pile(s: &mut Session, layer: &str, at: [f64; 2], stt: &str, shc: &str) {
    s.cmdline(&format!(r#"(setvar "CLAYER" "{layer}")"#)).unwrap();
    s.execute("insert", &json!({"name": "COC", "at": at, "attribs": {"STT": stt, "SHC": shc}})).unwrap();
    s.cmdline(r#"(setvar "CLAYER" "0")"#).unwrap();
}

/// The TDC rows: (insertion point, STT, SH, X, Y), top to bottom.
fn rows(s: &Session) -> Vec<((f64, f64), [String; 4])> {
    let d = s.doc().unwrap();
    let mut out: Vec<_> = d
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Insert(i) if i.block == "TDC" => {
                let a = |t: &str| i.attribs.iter().find(|a| a.tag == t).map(|a| a.text.value.clone()).unwrap_or_default();
                Some(((i.insert.x, i.insert.y), [a("STT"), a("SH"), a("X"), a("Y")]))
            }
            _ => None,
        })
        .collect();
    out.sort_by(|a, b| b.0.1.total_cmp(&a.0.1));
    out
}

#[test]
fn td_commands_exist_only_after_netload_of_td_dll() {
    let mut s = session();
    assert!(!s.knows("TD"));
    assert!(s.cmdline("TD").is_err());
    s.cmdline("NETLOAD").unwrap();
    s.cmdline(&fake_dll("TD.dll")).unwrap();
    assert!(s.log.iter().any(|l| l == "TD.dll loaded: TD, TDT"), "{:?}", s.log);
    assert!(s.knows("TD") && s.knows("_tdt") && !s.knows("-TD"));
    assert_eq!(loaded_specs(&s).map(|c| c.id).collect::<Vec<_>>(), ["td", "tdt"]);
}

#[test]
fn netload_takes_the_cad12_builds_that_write_acmgd_in_capitals() {
    let mut s = session();
    let path = fake_dll("VC.dll");
    std::fs::write(&path, b"MZ\x90\x00 ... BSJB ... Acmgd ... Acdbmgd").unwrap();
    s.execute("netload", &json!({"path": path})).unwrap();
    assert!(s.knows("VC"));
}

#[test]
fn the_guides_setup_installs_structural_apps_and_its_load_commands() {
    let mut s = session();
    assert!(!s.knows("SAYHELLO") && !setup::installed(&s));
    // NETLOAD Setup_CAD13later.dll, then SAYHELLO (Setup\0.HUONGDAN.pdf, I.1–2).
    s.cmdline("NETLOAD").unwrap();
    s.cmdline(&fake_dll("Setup_CAD13later.dll")).unwrap();
    assert!(s.log.iter().any(|l| l == "Setup_CAD13later.dll loaded: SAYHELLO, SAYBYE"), "{:?}", s.log);
    assert!(!s.knows("VDLOAD"));
    s.cmdline("SAYHELLO").unwrap();
    assert!(setup::installed(&s) && setup::registered(&s));
    assert!(s.log.iter().any(|l| l.starts_with("StructuralApps installed")), "{:?}", s.log);
    // StructuralApps > LoadApps ▸ Load dầm: VD's commands, without VD.dll next to it.
    assert!(!s.knows("VD"));
    s.cmdline("VDLOAD").unwrap();
    assert!(s.knows("VD") && s.knows("MCN") && s.knows("VMC") && !s.knows("TKD"));
    assert!(s.log.iter().any(|l| l == "VD.dll loaded: VD, MCN, VMC"), "{:?}", s.log);
    s.cmdline("NETLOADALL").unwrap();
    assert!(["TKD", "SHT", "PRS", "TD", "VC"].iter().all(|c| s.knows(c)));
    // SAYBYE takes the menu and DemandLoad away; the apps already loaded stay for the session.
    s.cmdline("SAYBYE").unwrap();
    assert!(!setup::installed(&s) && !setup::registered(&s) && !s.knows("VDLOAD") && s.knows("VD"));
    // The CAD12 setup and DemandLoad itself, loaded directly (I.4 of the guide), work the same.
    let mut s = session();
    s.execute("netload", &json!({"path": fake_dll("setup_cad12previous.DLL")})).unwrap();
    assert!(s.knows("SAYHELLO"));
    let mut s = session();
    let r = s.execute("netload", &json!({"path": fake_dll("DemandLoad13.dll")})).unwrap();
    assert_eq!(r["dll"], "DemandLoad13.dll");
    assert!(setup::installed(&s) && !setup::registered(&s) && s.knows("TKLOAD"));
    s.cmdline("REGISTERMYAPP").unwrap();
    assert!(setup::registered(&s));
}

#[test]
fn netload_refuses_other_assemblies_and_files_that_are_not_net() {
    let mut s = session();
    let other = s.execute("netload", &json!({"path": fake_dll("Other.dll")})).unwrap_err().to_string();
    assert!(other.contains("Other.dll is not one of the LPC apps"), "{other}");
    let path = fake_dll("TK.dll").replace("TK.dll", "TD.dll");
    std::fs::write(&path, b"not a program").unwrap();
    assert!(s.execute("netload", &json!({"path": path})).is_err());
    let missing = s.execute("netload", &json!({"path": "C:/nowhere/TD.dll"})).unwrap_err().to_string();
    assert!(missing.contains("cannot find"), "{missing}");
    assert!(s.netlpc.loaded.is_empty());
}

#[test]
fn td_adds_a_row_for_each_pile_picked_until_enter() {
    let mut s = session();
    s.execute("netload", &json!({"path": fake_dll("TD.dll")})).unwrap();
    for input in ["TD", "100,200", "12.345678,-5", "1000.5,250", ""] {
        s.cmdline(input).unwrap();
    }
    assert!(s.running.is_none());
    assert_eq!(
        rows(&s),
        [
            ((100.0, 200.0), ["1".into(), "1".into(), "12.3457".into(), "-5".into()]),
            ((100.0, 192.0), ["2".into(), "2".into(), "1000.5".into(), "250".into()]),
        ]
    );
    // One undo step for the command.
    s.cmdline("U").unwrap();
    assert!(rows(&s).is_empty());
}

#[test]
fn td_writes_the_points_in_the_current_ucs() {
    let mut s = session();
    s.execute("netload", &json!({"path": fake_dll("TD.dll")})).unwrap();
    s.execute("ucs", &json!({"origin": [1000, 2000]})).unwrap();
    // Typed points are in the UCS too; the schedule goes where it was picked.
    for input in ["TD", "0,10", "12.5,-5", "0,0"] {
        s.cmdline(input).unwrap();
    }
    assert!(s.running.is_none(), "{:?}", s.log);
    assert_eq!(rows(&s), [((1000.0, 2010.0), ["1".into(), "1".into(), "12.5".into(), "-5".into()])]);
    s.execute("td", &json!({"at": [0, 0], "points": [[1500, 2500]]})).unwrap();
    assert_eq!(rows(&s)[1].1, ["1".to_string(), "1".into(), "500".into(), "500".into()]);
}

#[test]
fn tdt_lists_the_pile_blocks_by_group_then_number() {
    let mut s = session();
    s.execute("netload", &json!({"path": fake_dll("TD.dll")})).unwrap();
    pile(&mut s, "PILE-1", [10.0, 0.0], "2", "b");
    pile(&mut s, "PILE-1", [20.0, 0.0], "1", "B");
    pile(&mut s, "PILE-1", [30.0, 0.0], "3", "a");
    // Not a pile: another layer.
    pile(&mut s, "0", [40.0, 0.0], "9", "A");
    for input in ["TDT", "ALL", "", "500,500"] {
        s.cmdline(input).unwrap();
    }
    let got: Vec<[String; 4]> = rows(&s).into_iter().map(|r| r.1).collect();
    assert_eq!(
        got,
        [
            ["1".to_string(), "3-CA".into(), "30".into(), "0".into()],
            ["2".to_string(), "1-CB".into(), "20".into(), "0".into()],
            ["3".to_string(), "2-CB".into(), "10".into(), "0".into()],
        ]
    );
}

#[test]
fn tdt_without_piles_says_how_their_layer_is_named() {
    let mut s = session();
    s.execute("netload", &json!({"path": fake_dll("TD.dll")})).unwrap();
    s.cmdline(r#"(command "_.line" "0,0" "10,0" "")"#).unwrap();
    for input in ["TDT", "ALL", "", "0,50"] {
        let _ = s.cmdline(input);
    }
    assert!(s.log.iter().any(|l| l.contains("LAYER CỌC PHẢI CÓ DẠNG")), "{:?}", s.log);
    assert!(rows(&s).is_empty());
}

#[test]
fn a_loaded_net_command_comes_before_a_routine_of_the_same_name() {
    let mut s = session();
    s.cmdline(r#"(defun c:td () (princ "routine TD") (princ))"#).unwrap();
    s.cmdline("TD").unwrap();
    assert_eq!(s.log.last().map(String::as_str), Some("routine TD"));
    s.execute("netload", &json!({"path": fake_dll("TD.dll")})).unwrap();
    s.cmdline("TD").unwrap();
    assert_eq!(s.running.as_ref().map(|r| r.id.as_str()), Some("td"));
}

#[test]
fn td_without_the_tdc_block_says_where_it_comes_from() {
    let mut s = Session::new();
    s.execute("netload", &json!({"path": fake_dll("TD.dll")})).unwrap();
    let e = s.execute("td", &json!({"at": [0, 0], "points": [[1, 2]]})).unwrap_err().to_string();
    assert!(e.contains("no block TDC") && e.contains("Pile template.dwg"), "{e}");
}

#[test]
fn bar_diameters_read_like_sht_dll() {
    use super::sht::{diameter_for_tests as dia, vb_val};
    assert_eq!(vb_val("16"), 16.0);
    assert_eq!(vb_val(" 1 6a"), 16.0);
    assert_eq!(vb_val("Ø8"), 0.0);
    assert_eq!(vb_val("1,5"), 1.0);
    assert_eq!(vb_val(".5"), 0.5);
    assert_eq!(vb_val("-2e2x"), -200.0);
    assert_eq!(dia("%%c16a200").unwrap(), 16);
    assert_eq!(dia("Ø8a150").unwrap(), 8);
    assert_eq!(dia("/g12a100").unwrap(), 12);
    // The two characters before the first `a`.
    assert_eq!(dia("2Ø16a200").unwrap(), 16);
    assert_eq!(dia("Ø16 a200").unwrap(), 6);
    assert!(dia("%%c16").is_err());
    assert!(dia("8a100").is_err());
}

/// A rebar mark (block `name`, attributes SH, SHA) on layer REBAR.
fn mark(s: &mut Session, name: &str, at: [f64; 2], rotation: f64) -> String {
    s.cmdline(r#"(setvar "CLAYER" "REBAR")"#).unwrap();
    let r = s.execute("insert", &json!({"name": name, "at": at, "rotation": rotation})).unwrap();
    s.cmdline(r#"(setvar "CLAYER" "0")"#).unwrap();
    r["handle"].as_str().unwrap().to_string()
}

fn sh(s: &Session, h: &str) -> (String, String) {
    let d = s.doc().unwrap();
    match &d.entity(cadcraft_doc::Handle::parse_hex(h).unwrap()).unwrap().kind {
        EntityKind::Insert(i) => {
            let a = |t: &str| i.attribs.iter().find(|a| a.tag == t).map(|a| a.text.value.clone()).unwrap_or_default();
            (a("SH"), a("SHA"))
        }
        _ => panic!(),
    }
}

#[test]
fn sht_numbers_vertical_bars_by_x_then_horizontal_by_y() {
    let mut s = Session::new();
    define(&mut s, "T1", &["SH", "SHA"]);
    define(&mut s, "T2", &["SH", "SHA"]);
    s.cmdline(r#"(command "_.-layer" "_m" "REBAR" "_s" "0" "")"#).unwrap();
    s.execute("netload", &json!({"path": fake_dll("SHT.dll")})).unwrap();
    let v_right = mark(&mut s, "T1", [500.0, 0.0], 90.0);
    let v_left = mark(&mut s, "T2", [100.0, 0.0], 90.0);
    let h_high = mark(&mut s, "T2", [0.0, 900.0], 0.0);
    let h_low = mark(&mut s, "T1", [0.0, 300.0], 0.0);
    // Not a mark: another layer.
    let other = s.execute("insert", &json!({"name": "T1", "at": [0, 0]})).unwrap()["handle"].as_str().unwrap().to_string();
    for input in ["SHT", "ALL", ""] {
        s.cmdline(input).unwrap();
    }
    // Plain blocks have no length or diameter: each block name is one bar.
    assert_eq!(sh(&s, &v_left), ("1".into(), "1a".into()));
    assert_eq!(sh(&s, &h_high), ("1".into(), "1a".into()));
    assert_eq!(sh(&s, &v_right), ("2".into(), "2a".into()));
    assert_eq!(sh(&s, &h_low), ("2".into(), "2a".into()));
    assert_eq!(sh(&s, &other), ("-".into(), "-".into()));
    assert!(s.log.iter().any(|l| l.contains("sai layer")), "{:?}", s.log);
}

#[test]
fn shtt_numbers_in_selection_order_and_goes_on_like_sht_dll() {
    let mut s = Session::new();
    define(&mut s, "T1", &["SH", "SHA"]);
    define(&mut s, "T2", &["SH", "SHA"]);
    s.cmdline(r#"(command "_.-layer" "_m" "REBAR" "_s" "0" "")"#).unwrap();
    s.execute("netload", &json!({"path": fake_dll("SHT.dll")})).unwrap();
    let a = mark(&mut s, "T2", [0.0, 0.0], 0.0);
    let b = mark(&mut s, "T1", [10.0, 0.0], 0.0);
    let c = mark(&mut s, "T2", [20.0, 0.0], 0.0);
    s.execute("shtt", &json!({"handles": [a, b, c]})).unwrap();
    assert_eq!([sh(&s, &a).0, sh(&s, &b).0, sh(&s, &c).0], ["1", "2", "1"]);
    // 2 numbers, then each group's first bar once more: the next run starts at 5.
    s.execute("shtt", &json!({"handles": [b]})).unwrap();
    assert_eq!(sh(&s, &b).0, "5");
}

/// A drawing for RTS: the bar block ST-Duong (plain, with SH FI SHA FIA), layers ST-Slab,
/// ST-Open and REBAR, SHT.dll loaded.
fn rts_session() -> Session {
    let mut s = Session::new();
    define(&mut s, "ST-Duong", &["SH", "FI", "SHA", "FIA"]);
    define(&mut s, "ST-Am", &["SH", "FI", "SHA", "FIA"]);
    for l in ["ST-Slab", "ST-Open", "REBAR"] {
        s.cmdline(&format!(r#"(command "_.-layer" "_m" "{l}" "")"#)).unwrap();
    }
    s.cmdline(r#"(setvar "CLAYER" "0")"#).unwrap();
    s.execute("netload", &json!({"path": fake_dll("SHT.dll")})).unwrap();
    s
}

fn outline(s: &mut Session, layer: &str, from: [f64; 2], to: [f64; 2]) {
    s.cmdline(&format!(r#"(setvar "CLAYER" "{layer}")"#)).unwrap();
    s.cmdline(&format!(r#"(command "_.rectang" "{},{}" "{},{}")"#, from[0], from[1], to[0], to[1])).unwrap();
    s.cmdline(r#"(setvar "CLAYER" "0")"#).unwrap();
}

/// The bar blocks RTS placed: (where, turn, layer, FI), left to right then bottom to top.
fn bar_blocks(s: &Session) -> Vec<((f64, f64), f64, String, String)> {
    let d = s.doc().unwrap();
    let mut out: Vec<_> = d
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Insert(i) if i.block.starts_with("ST-") => {
                let fi = i.attribs.iter().find(|a| a.tag == "FI").map(|a| a.text.value.clone()).unwrap_or_default();
                Some(((i.insert.x, i.insert.y), i.rotation, e.common.layer.clone(), fi))
            }
            _ => None,
        })
        .collect();
    out.sort_by(|a, b| a.0.0.total_cmp(&b.0.0).then(a.0.1.total_cmp(&b.0.1)));
    out
}

#[test]
fn rts_lays_one_block_for_the_bars_across_a_slab() {
    let mut s = rts_session();
    assert!(s.knows("rts"));
    outline(&mut s, "ST-Slab", [0.0, 0.0], [3000.0, 1000.0]);
    s.netlpc.rts.ext_left = "200".into();
    for input in ["RTS", "ALL", ""] {
        s.cmdline(input).unwrap();
    }
    // Bars at y = 150 … 900 (the edge y = 0 is not one): one group, its middle at y = 525.
    let got = bar_blocks(&s);
    assert_eq!(got.len(), 1, "{:?}", s.log);
    let ((x, y), rot, layer, fi) = &got[0];
    assert!((x + 200.0).abs() < 1e-9 && (y - 525.0).abs() < 1e-9, "{x},{y}");
    assert_eq!((*rot, layer.as_str(), fi.as_str()), (0.0, "REBAR", "/g10a150"));
    // One undo step.
    s.cmdline("U").unwrap();
    assert!(bar_blocks(&s).is_empty());
}

#[test]
fn rts_along_y_groups_the_bars_each_side_of_an_opening() {
    let mut s = rts_session();
    outline(&mut s, "ST-Slab", [0.0, 0.0], [3000.0, 3000.0]);
    outline(&mut s, "ST-Open", [1050.0, 1050.0], [1950.0, 1950.0]);
    let all: Vec<String> = s.doc().unwrap().model.iter().map(|e| e.handle.hex()).collect();
    let r = s.execute("rts", &json!({"handles": all, "dir": "Y", "fi": 8, "a": 150})).unwrap();
    assert_eq!(r["groups"], 4);
    let at: Vec<(f64, f64)> = bar_blocks(&s).iter().map(|b| b.0).collect();
    assert_eq!(at, vec![(525.0, 0.0), (1500.0, 0.0), (1500.0, 1950.0), (2475.0, 0.0)]);
    let b = &bar_blocks(&s)[0];
    assert!((b.1 - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
    assert_eq!(b.3, "%%c8a150");
}

#[test]
fn rts_with_too_few_bars_or_no_block_says_so_and_changes_nothing() {
    let mut s = rts_session();
    outline(&mut s, "ST-Slab", [10.0, 10.0], [100.0, 100.0]);
    let all: Vec<String> = s.doc().unwrap().model.iter().map(|e| e.handle.hex()).collect();
    let e = s.execute("rts", &json!({"handles": all})).unwrap_err().to_string();
    assert!(e.contains("Số lượng thanh thép quá ít"), "{e}");
    outline(&mut s, "ST-Slab", [0.0, 0.0], [3000.0, 1000.0]);
    let all: Vec<String> = s.doc().unwrap().model.iter().map(|e| e.handle.hex()).collect();
    let e = s.execute("rts", &json!({"handles": all, "sample": "ST-SH1ktlt0lp0x0tb0at0tt0ap0td0ab0di0"})).unwrap_err().to_string();
    assert!(e.contains("Block ST-SH1 does not exist."), "{e}");
    let e = s.execute("rts", &json!({"handles": all, "sample": ""})).unwrap_err().to_string();
    assert!(e.contains("Thép mẫu"), "{e}");
    assert!(bar_blocks(&s).is_empty());
}

#[test]
fn rts_sample_pick_reads_the_block_into_the_form() {
    let mut s = rts_session();
    let other = s.execute("insert", &json!({"name": "ST-Duong", "at": [0, 0]})).unwrap()["handle"].as_str().unwrap().to_string();
    let am = s.execute("insert", &json!({"name": "ST-Am", "at": [0, 0]})).unwrap()["handle"].as_str().unwrap().to_string();
    let line = s.execute("line", &json!({"points": [[0, 0], [1, 1]]})).unwrap()["handles"][0].as_str().unwrap().to_string();
    let h = |t: &str| cadcraft_doc::Handle::parse_hex(t).unwrap();
    s.cmdline("RTS").unwrap();
    s.cmdline("S").unwrap();
    s.input(crate::Input::Pick(vec![h(&line)])).unwrap();
    assert!(s.log.iter().any(|l| l.contains("Entity is not a block.")), "{:?}", s.log);
    s.input(crate::Input::Pick(vec![h(&am)])).unwrap();
    assert_eq!(s.netlpc.rts.sample, "ST-Amktlt0lp0x0tb0at0tt0ap0td0ab0di0");
    assert!(s.running.is_none());
    // ST-Duong is a sample too; Esc keeps what the form has.
    s.cmdline("RTS").unwrap();
    s.cmdline("S").unwrap();
    s.input(crate::Input::Pick(vec![h(&other)])).unwrap();
    assert!(s.netlpc.rts.sample.starts_with("ST-Duongkt"));
}

#[test]
fn rts_reads_the_sample_text_like_sht_dll() {
    let form = |sample: &str| rts::Form { sample: sample.into(), ext_left: "100".into(), ext_right: "0".into(), ..Default::default() };
    let (at, rot, p) = rts::for_tests::place(&form(rts::DEFAULT_SAMPLE), (0.0, 150.0, 3000.0, 900.0), true).unwrap();
    assert_eq!((at, rot), (cadcraft_geom::Vec2::new(-100.0, 525.0), 0.0));
    let get = |p: &[(&str, f64)], n: &str| p.iter().find(|(k, _)| *k == n).map(|(_, v)| *v);
    assert_eq!(get(&p, "L"), Some(3100.0));
    assert_eq!(get(&p, "b"), Some(750.0));
    assert_eq!(get(&p, "Y"), Some(375.0));
    assert_eq!([get(&p, "Ln1"), get(&p, "Ln2"), get(&p, "X"), get(&p, "TrinhBay")], [Some(250.0), Some(250.0), Some(3300.0), Some(4566.0)]);
    assert_eq!([get(&p, "Angle1"), get(&p, "Ttren"), get(&p, "Angle2")], [Some(184.0), Some(300.0), Some(180.0)]);
    // On a slab, an end with no extension is covered (100).
    assert_eq!([get(&p, "bvt"), get(&p, "bvp")], [Some(0.0), Some(100.0)]);
    // ST-SH2 without `ab` (SHT.dll stopped on it): Tduoi up to `di`.
    let (_, _, p) = rts::for_tests::place(&form("ST-SH2ktDonlt1lp2x3tb4at5tt6ap7td8di9"), (0.0, 0.0, 10.0, 10.0), false).unwrap();
    assert_eq!([get(&p, "Tduoi"), get(&p, "Distance"), get(&p, "bvp")], [Some(8.0), Some(9.0), Some(0.0)]);
    // ST-DuongG: L1 and L2 from the middle.
    let (at, _, p) = rts::for_tests::place(&form("ST-DuongGktDonlt1lp2x3tb4at5tt6ap7td8ab45di9"), (0.0, 0.0, 1000.0, 300.0), false).unwrap();
    assert_eq!(at, cadcraft_geom::Vec2::new(500.0, 150.0));
    assert_eq!([get(&p, "L"), get(&p, "L1"), get(&p, "L2"), get(&p, "Angle3")], [None, Some(600.0), Some(500.0), Some(45.0)]);
}

fn stories(heights: &[&str]) -> Vec<vc::Story> {
    heights.iter().enumerate().map(|(i, h)| vc::Story { name: (i + 1).to_string(), height: h.to_string(), change: false }).collect()
}

/// A drawing for VC: blocks Mong, Tang, ThepDoc (plain), layers STORY and REBAR, VC.dll loaded.
fn vc_session() -> Session {
    let mut s = Session::new();
    define(&mut s, "Mong", &["CAODO", "TENCOT", "SOLUONG"]);
    define(&mut s, "Tang", &["TANG", "CAODO", "SOTANG", "TANGCAO", "LCRT", "LCRB"]);
    define(&mut s, "ThepDoc", &["SH"]);
    for l in ["STORY", "REBAR"] {
        s.cmdline(&format!(r#"(command "_.-layer" "_m" "{l}" "")"#)).unwrap();
    }
    s.cmdline(r#"(setvar "CLAYER" "0")"#).unwrap();
    s.execute("netload", &json!({"path": fake_dll("VC.dll")})).unwrap();
    s
}

/// The blocks VC drew: (block, where, layer, attributes by tag), in drawing order.
fn vc_blocks(s: &Session) -> Vec<(String, (f64, f64), String, std::collections::BTreeMap<String, String>)> {
    s.doc()
        .unwrap()
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Insert(i) => {
                let a = i.attribs.iter().map(|a| (a.tag.clone(), a.text.value.clone())).collect();
                Some((i.block.clone(), (i.insert.x, i.insert.y), e.common.layer.clone(), a))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn vc_elevation_texts_are_signed_with_three_decimals() {
    assert_eq!(vc::elevation_text(3.3), "+3.300");
    assert_eq!(vc::elevation_text(-1.5), "-1.500");
    assert_eq!(vc::elevation_text(0.0004), "%%p0.000");
    assert_eq!(vc::elevation_text(-0.0004), "%%p0.000");
}

#[test]
fn vc_numbers_bars_like_vc_dll() {
    let one = vc::Form { stories: stories(&["3600", "3300", "3300", "3300", "3300"]), ..Default::default() };
    let m: Vec<(String, String)> = vc::for_tests::marks(&one);
    let want = [("1", "1a"), ("2", "2a"), ("2", "2a"), ("2", "2a"), ("3", "3a")];
    assert_eq!(m, want.map(|(a, b)| (a.to_string(), b.to_string())));
    let two = vc::Form { splice_one: false, stories: stories(&["3300", "3300", "3300", "3300"]), ..Default::default() };
    let want = [("1", "tc"), ("1", "1a"), ("1", "1a"), ("1", "2a")];
    assert_eq!(vc::for_tests::marks(&two), want.map(|(a, b)| (a.to_string(), b.to_string())));
    // "Thay đổi thép" starts a new number.
    let mut changed = one.clone();
    changed.stories[2].change = true;
    assert_eq!(vc::for_tests::marks(&changed)[2], ("3".to_string(), "3a".to_string()));
}

#[test]
fn vc_draws_the_foundation_a_row_per_story_and_merges_three_like_stories() {
    let mut s = vc_session();
    s.netlpc.vc = vc::Form { name: "C1".into(), qty: "4".into(), base: "-1.5".into(), stories: stories(&["3600", "3300", "3300", "3300", "3300"]), ..Default::default() };
    for input in ["VC", "1000,2000"] {
        s.cmdline(input).unwrap();
    }
    let b = vc_blocks(&s);
    let names: Vec<&str> = b.iter().map(|x| x.0.as_str()).collect();
    assert_eq!(names, ["Mong", "Tang", "ThepDoc", "ThepDoc", "Tang", "ThepDoc", "ThepDoc", "Tang", "ThepDoc", "ThepDoc"], "{:?}", s.log);
    assert_eq!((b[0].1, b[0].2.as_str()), ((1000.0, 2000.0), "STORY"));
    assert_eq!([&b[0].3["CAODO"], &b[0].3["TENCOT"], &b[0].3["SOLUONG"]], ["-1.500", "C1", "04"]);
    assert_eq!([&b[1].3["TANG"], &b[1].3["CAODO"], &b[1].3["SOTANG"], &b[1].3["TANGCAO"]], ["1", "+2.100", "", "3600"]);
    // Stories 2–4 are one row, 3300 above.
    assert_eq!(b[4].1, (1000.0, 5300.0));
    assert_eq!([&b[4].3["TANG"], &b[4].3["CAODO"], &b[4].3["SOTANG"], &b[4].3["LCRT"]], ["2-4", "+12.000", "X 3", "####"]);
    assert_eq!([&b[7].3["TANG"], &b[7].3["CAODO"]], ["5", "+15.300"]);
    // Bars on REBAR, X alternating ±25, bar 2 550 up.
    assert_eq!((b[2].1, b[2].2.as_str(), b[2].3["SH"].as_str()), ((5400.0, 2000.0), "REBAR", "1"));
    assert_eq!((b[3].1, b[3].3["SH"].as_str()), ((5850.0, 2550.0), "1a"));
    assert_eq!((b[5].1, b[5].3["SH"].as_str()), ((5450.0, 5300.0), "2"));
    assert_eq!((b[9].1, b[9].3["SH"].as_str()), ((5850.0, 9150.0), "3a"));
    s.cmdline("U").unwrap();
    assert!(vc_blocks(&s).is_empty());
}

#[test]
fn vc_scan_fills_the_stories_from_story_lines() {
    let mut s = vc_session();
    s.cmdline(r#"(setvar "CLAYER" "STORY")"#).unwrap();
    for y in [6900, 0, 3600] {
        s.execute("line", &json!({"points": [[0, y], [500, y + 7]]})).unwrap();
    }
    s.cmdline(r#"(setvar "CLAYER" "0")"#).unwrap();
    s.execute("line", &json!({"points": [[0, 9000], [500, 9000]]})).unwrap();
    for input in ["VC", "S", "ALL", ""] {
        s.cmdline(input).unwrap();
    }
    let f = &s.netlpc.vc;
    assert_eq!(f.base, "0");
    assert_eq!(f.stories, vec![vc::Story { name: "1".into(), height: "3600".into(), change: false }, vc::Story { name: "2".into(), height: "3300".into(), change: false }]);
    assert_eq!(f.elevations(), Some(vec![0.0, 3.6, 6.9]));
}

#[test]
fn vc_form_edits_renumber_like_form1() {
    let mut f = vc::Form { stories: stories(&["3300", "3300", "", "3300"]), ..Default::default() };
    f.stories[0].name = "5".into();
    f.renamed(0);
    let names: Vec<&str> = f.stories.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["5", "6", "3", "7"]);
    f.stories[2].name.clear();
    f.stories[2].height = "abc".into();
    assert!(!f.height_changed(2));
    assert_eq!(f.stories[2].name, "7");
}

#[test]
fn vc_without_rebar_layer_draws_nothing() {
    let mut s = Session::new();
    define(&mut s, "Mong", &["CAODO"]);
    s.cmdline(r#"(command "_.-layer" "_m" "STORY" "")"#).unwrap();
    s.execute("netload", &json!({"path": fake_dll("VC.dll")})).unwrap();
    let e = s.execute("vc", &json!({"at": [0, 0], "stories": [{"name": "1", "height": 3300}]})).unwrap_err().to_string();
    assert!(e.contains("no layer REBAR"), "{e}");
    assert!(vc_blocks(&s).is_empty());
    // Blocks missing: one message each, the rest drawn.
    s.cmdline(r#"(command "_.-layer" "_m" "REBAR" "")"#).unwrap();
    let r = s.execute("vc", &json!({"at": [0, 0], "stories": [{"name": "1", "height": 3300}, {"name": "2", "height": 3300}]})).unwrap();
    assert_eq!(r["rows"], 0);
    assert_eq!(s.log.iter().filter(|l| l.contains("Block Tang does not exist.")).count(), 1);
    assert_eq!(vc_blocks(&s).len(), 1);
}

/// ETABS 2016's export: Program Control, Column Forces (two stations each), the sections, and
/// piers. `schema`: with the inline schema DataSet writes.
fn etabs_xml(schema: bool) -> String {
    let mut x = String::from("<?xml version=\"1.0\" standalone=\"yes\"?>\n<NewDataSet>\n");
    if schema {
        x.push_str(r#"<xs:schema id="NewDataSet" xmlns:xs="http://www.w3.org/2001/XMLSchema"><xs:element name="NewDataSet"><xs:complexType><xs:choice>
<xs:element name="Program_x0020_Control"><xs:complexType><xs:sequence><xs:element name="ProgramName" type="xs:string" minOccurs="0"/><xs:element name="Version" type="xs:string" minOccurs="0"/><xs:element name="ProgLevel" type="xs:string" minOccurs="0"/><xs:element name="LicenseNum" type="xs:string" minOccurs="0"/><xs:element name="CurrUnits" type="xs:string" minOccurs="0"/></xs:sequence></xs:complexType></xs:element>
</xs:choice></xs:complexType></xs:element></xs:schema>
"#);
        // Fields listed by the schema come first even when a row writes them in another order.
        x.push_str("<Program_x0020_Control><CurrUnits>KN, m, C</CurrUnits><ProgramName>ETABS</ProgramName><Version>16.2.0</Version></Program_x0020_Control>\n");
    } else {
        x.push_str("<Program_x0020_Control><ProgramName>ETABS</ProgramName><Version>16.2.0</Version><ProgLevel>Ultimate</ProgLevel><LicenseNum>1</LicenseNum><CurrUnits>KN, m, C</CurrUnits></Program_x0020_Control>\n");
    }
    let col = |story: &str, c: &str, case: &str, st: f64, p: f64, m2: f64, m3: f64| {
        format!(
            "<Column_x0020_Forces><Story>{story}</Story><Column>{c}</Column><UniqueName>1</UniqueName><Output_x0020_Case>{case}</Output_x0020_Case><Station>{st}</Station><P>{p}</P><V2>0</V2><V3>0</V3><T>0</T><M2>{m2}</M2><M3>{m3}</M3></Column_x0020_Forces>\n"
        )
    };
    x.push_str(&col("Story2", "C2", "TH1", 0.0, -1000.125, 1.005, 2.0));
    x.push_str(&col("Story1", "C10", "TH1", 0.0, -2000.0, 3.0, 4.0));
    x.push_str(&col("Story1", "C10", "TH1", 3.0, -1990.0, 5.0, 6.375));
    x.push_str(&col("Story2", "C2", "TH1", 3.3, -990.0, 7.0, 8.0));
    x.push_str("<Frame_x0020_Assignments_x0020_-_x0020_Summary><Story>Story1</Story><Label>C10</Label><UniqueName>1</UniqueName><Type>Column</Type><DesignType>Concrete</DesignType><Section>C40X60</Section></Frame_x0020_Assignments_x0020_-_x0020_Summary>\n");
    x.push_str("<Pier_x0020_Forces><Story>Story1</Story><Pier>P1</Pier><Load>TH1</Load><Loc>Top</Loc><P>-500</P><V2>0</V2><V3>0</V3><T>0</T><M2>10</M2><M3>20</M3></Pier_x0020_Forces>\n");
    x.push_str("<Pier_x0020_Forces><Story>Story1</Story><Pier>P1</Pier><Load>TH1</Load><Loc>Bottom</Loc><P>-520</P><V2>0</V2><V3>0</V3><T>0</T><M2>30</M2><M3>40</M3></Pier_x0020_Forces>\n");
    x.push_str("<Pier_x0020_Section_x0020_Properties><Story>Story1</Story><Pier>P1</Pier><NumArea>1</NumArea><NumLine>0</NumLine><AxisAngle>0</AxisAngle><WidthBot>3.2</WidthBot><ThickBot>0.25</ThickBot></Pier_x0020_Section_x0020_Properties>\n");
    x.push_str("</NewDataSet>\n");
    x
}

#[test]
fn prs_reads_names_and_field_order_of_a_dataset_xml() {
    assert_eq!(prs::for_tests::decode("Frame_x0020_Assignments_x0020_-_x0020_Summary"), "Frame Assignments - Summary");
    assert_eq!(prs::for_tests::decode("a_xZZ_b_x0041_"), "a_xZZ_bA");
    let t = prs::read_xml(&etabs_xml(true)).unwrap();
    let pc = t.iter().find(|t| t.name == "Program Control").unwrap();
    assert_eq!(pc.fields, ["ProgramName", "Version", "ProgLevel", "LicenseNum", "CurrUnits"]);
    assert_eq!(pc.rows[0], ["ETABS", "16.2.0", "", "", "KN, m, C"]);
    let e = prs::load_xml(&etabs_xml(false), "a.xml").unwrap();
    assert_eq!((e.version.as_str(), e.units.as_str()), ("16.2.0", "KN, m, C"));
    let cf = e.tables.iter().find(|t| t.name == "Column Forces").unwrap();
    assert_eq!(cf.fields[3], "Output Case");
    assert!(prs::load_xml("<NewDataSet><X><a>1</a></X></NewDataSet>", "b.xml").unwrap_err().to_string().contains("Program Control"));
}

#[test]
fn prs_forces_group_by_element_story_and_combination_with_prokon_signs() {
    let e = prs::load_xml(&etabs_xml(false), "a.xml").unwrap();
    let f = prs::forces(&e, false).unwrap();
    let keys: Vec<&str> = f.rows.iter().map(|r| r.key.as_str()).collect();
    // Sorted by element as text: C10 before C2; piers after columns.
    assert_eq!(keys, ["C10-Story1-TH1", "C2-Story2-TH1", "P1-Story1-TH1"]);
    // Column: P at the bottom, MX = M3, MY = M2, top = last station; P and the top moments change sign.
    assert_eq!(f.rows[0].section, "C40X60");
    assert_eq!(f.rows[0].values, [2000.0, -6.38, -5.0, 4.0, 3.0]);
    // Half to even: 1000.125 → 1000.12; no section found.
    assert_eq!(f.rows[1].section, "");
    assert_eq!(f.rows[1].values[0], 1000.12);
    // Pier: P from the last (bottom) row, MX = M2, top = first row; section b X h in cm.
    assert_eq!(f.rows[2].section, "25X320");
    assert_eq!(f.rows[2].values, [520.0, -10.0, -20.0, 30.0, 40.0]);
    assert_eq!(f.text().lines().next().unwrap(), "C10-Story1-TH1\tC40X60\t2000\t-6.38\t-5\t4\t3");
    let mut g = prs::forces(&e, true).unwrap();
    assert_eq!(g.columns(1, 1), ("2".to_string(), "C2-Story2-TH1".to_string(), "".to_string()));
    assert_eq!(g.choices()[2], ["Story1", "Story2"]);
    g.filters[2] = "Story1".into();
    assert_eq!(g.visible(), [0, 2]);
    assert!(g.text().starts_with("1\tC10-Story1-TH1\t") && g.text().contains("\r\n2\tP1-Story1-TH1\t"), "{}", g.text());
}

#[test]
fn prs_scans_a_section_like_prs_dll() {
    let mut s = Session::new();
    for l in ["Plus", "Minus", "Rebar"] {
        s.cmdline(&format!(r#"(command "_.-layer" "_m" "{l}" "")"#)).unwrap();
    }
    s.execute("netload", &json!({"path": fake_dll("PRS.dll")})).unwrap();
    let on = |s: &mut Session, layer: &str, cmd: &str| {
        s.cmdline(&format!(r#"(setvar "CLAYER" "{layer}")"#)).unwrap();
        s.cmdline(cmd).unwrap();
    };
    on(&mut s, "Minus", r#"(command "_.circle" "200,300" "50")"#);
    on(&mut s, "Plus", r#"(command "_.pline" "1000,2000" "1400,2000" "1400,2600" "1000,2600" "_c")"#);
    on(&mut s, "Rebar", r#"(command "_.circle" "1050,2050" "10.4")"#);
    s.cmdline(r#"(setvar "CLAYER" "0")"#).unwrap();
    // In selection order: the Minus circle, the Plus outline, the Rebar circle.
    let all: Vec<String> = s.doc().unwrap().model.iter().map(|e| e.handle.hex()).collect();
    assert_eq!(s.execute("prs", &json!({"scan": all})).unwrap()["rows"], 9);
    let rows: Vec<(String, String, String)> = s.netlpc.prs.section.iter().map(|r| (r.code.clone(), r.x.clone(), r.y.clone())).collect();
    let want = [("+", "0", "0"), ("A", "", ""), ("", "400", "0"), ("", "0", "600"), ("", "-400", "0"), ("-", "-800", "-1700"), ("C", "50", ""), ("+", "50", "50"), ("B", "20", "")];
    assert_eq!(rows, want.map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string())), "{:?}", s.log);
    assert!(prs::section_text(&s.netlpc.prs.section).starts_with("+\t0\t0\r\nA\t\t\r\n"));
}

// ---------------- TK ----------------

/// A block reference as TK reads it, without a drawing.
fn blk(name: &str, layer: &str, at: [f64; 2], attrs: &[(&str, &str)], props: &[(&str, &str)]) -> tk::Blk {
    let pairs = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    tk::Blk { h: cadcraft_doc::Handle(0), name: name.into(), layer: layer.into(), at: cadcraft_geom::Vec2::new(at[0], at[1]), attrs: pairs(attrs), props: pairs(props) }
}

fn row(sh: &str, dia: i64, count: i64, qty: i64, l: [i64; 3], block: &'static str) -> tk::Row {
    tk::Row { sh: sh.into(), dia, count, qty, l, block }
}

#[test]
fn tk_reads_bar_notation_and_works_out_a_row_like_tk_dll() {
    assert_eq!(tk::pa("%%c8a150", "T").unwrap(), (8, 150.0));
    assert_eq!(tk::pa("%%c16a200", "T").unwrap(), (16, 200.0));
    assert!(tk::pa("a150", "T").is_err());
    assert_eq!(tk::pg("4/g20", "T").unwrap(), (4, 20));
    // %%c16 is Ø16 (TK.dll's TKD and TKTC read the last digit only).
    assert_eq!(tk::pg("2%%c16", "T").unwrap(), (2, 16));
    let st = tk::Settings::default();
    let m = tk::row_values(&row("1", 20, 3, 2, [500, 11500, 500], tk::AM), &st).unwrap();
    let v = |k: &str| m[k].as_str().unwrap().to_string();
    assert_eq!([v("CD"), v("SLTB"), v("TCD"), v("TKL"), v("CDTONG")], ["13400", "6", "80.4", "198", "(12500+1*900)"]);
    // Below Ø10 no lap; a stirrup's length is doubled.
    let m = tk::row_values(&row("2", 8, 10, 2, [80, 12000, 250], tk::DAI), &st).unwrap();
    assert_eq!((m["CD"].as_str().unwrap(), m.get("CDTONG")), ("24660", None));
}

#[test]
fn tks_merges_marks_and_picks_the_bar_shape_from_the_block() {
    let am = |b: &str| blk("ST-Am", "REBAR", [0.0, 0.0], &[("SH", "1"), ("FI", "%%C10a200")], &[("L", "3000"), ("b", b), ("Ln1", "400"), ("Ln2", "300"), ("LopBV1", "15"), ("LopBV2", "15")]);
    let blks = [
        am("2000"),
        blk("ST-SH2", "REBAR", [0.0, 0.0], &[("SH", "3"), ("FI", "%%c12a250"), ("SHA", "4"), ("FIA", "%%c8a200")], &[("Kieuthep", "N"), ("L", "4000"), ("b", "1000"), ("Ln1", "100"), ("Ln2", "100")]),
        blk("ST-Duong", "REBAR", [0.0, 0.0], &[("SH", "2"), ("FI", "%%c8a150")], &[("L", "2500"), ("b", "900"), ("Ln2", "200")]),
        am("1000"),
        blk("False", "REBAR", [0.0, 0.0], &[("SH", "9"), ("FI", "%%c8a150")], &[]),
    ];
    let (sch, notes) = tk::tks(&blks).unwrap();
    assert_eq!(
        sch.rows,
        [
            row("1", 10, 17, 1, [400, 2970, 300], tk::AM),
            // One anchor only: no third length (TK.dll kept the previous row's).
            row("2", 8, 7, 1, [200, 2500, 0], tk::MOCTRAI),
            row("3", 12, 5, 1, [100, 4000, 100], tk::AM),
            row("4", 8, 6, 1, [100, 4000, 100], tk::AM),
        ]
    );
    assert_eq!((sch.header, notes.len()), (None, 1));
}

#[test]
fn tkd_lists_stirrups_bars_and_side_ties_of_a_beam() {
    let blks = [
        blk("Nhipdam", "BEAM", [0.0, 0.0], &[("MC", "1"), ("DAIGOI", "%%c8a100"), ("DAINHIP", "%%c8a200")], &[("L1", "1000"), ("L2", "2000"), ("NhipThongThuy", "4000"), ("DamCao", "500")]),
        blk("MC", "SECTION", [0.0, -2000.0], &[("SH", "5"), ("SH1", "7"), ("FI1", "%%c6a200"), ("MC", "MC-1")], &[("DamRong", "550"), ("NhanhDai", "3")]),
        blk("ThepDam", "REBAR", [-300.0, -50.0], &[("SH", "1"), ("FI", "2/g18")], &[("L", "4600"), ("bp", "300"), ("L1", "500"), ("L2", "500"), ("F1", "0")]),
        blk("ThepDam", "REBAR", [0.0, -250.0], &[("SH", "3"), ("FI", "3%%c14")], &[("L", "4000"), ("bp", "0"), ("L1", "0"), ("L2", "0")]),
        blk("ThepDam", "REBAR", [4000.0, -50.0], &[("SH", "1"), ("FI", "2/g18")], &[("L", "1000"), ("L1", "0"), ("L2", "300")]),
        blk("Finish", "DIM", [0.0, 500.0], &[("TENDAM", "D1 (SL:2)")], &[]),
    ];
    let mut notes = Vec::new();
    let sch = tkbeam::tkd(&blks, &mut notes).unwrap();
    assert_eq!(
        sch.rows,
        [
            row("5", 8, 30, 2, [80, 150, 170], tk::DAI),
            row("7", 6, 30, 2, [60, 150, 60], tk::LUOI),
            row("1", 18, 2, 2, [200, 5240, 200], tk::AM),
            row("3", 14, 3, 2, [4000, 0, 0], tk::THANG),
            row("6", 8, 13, 2, [80, 170, 80], tk::LUOI),
        ]
    );
    assert_eq!(sch.header, Some(("D1".to_string(), 2)));
    assert!(notes.is_empty());
    let bad = [blk("Finish", "DIM", [0.0, 0.0], &[("TENDAM", "D1")], &[])];
    assert!(tkbeam::tkd(&bad, &mut notes).unwrap_err().to_string().contains("D1 (SL:2)"));
}

#[test]
fn tkd_counts_a_short_spans_stirrups_at_the_spacing_vd_wrote_on_it() {
    // VD draws a span under 3500 as Nhipngan, whose block (Beam template.dwg) has DAIGOI only:
    // the beam D3.1 of LPC's house, span 2-3 (3070 between axes, 2850 clear), stirrups a100.
    let blks = [
        blk("Nhipngan", "BEAM", [0.0, 0.0], &[("MC", "1"), ("DAIGOI", "%%c8a100")], &[("NhipThongThuy", "2850"), ("DamCao", "1000")]),
        blk("MC", "SECTION", [0.0, -2000.0], &[("SH", "5"), ("MC", "MC-1")], &[("DamRong", "550"), ("NhanhDai", "2")]),
        blk("Finish", "DIM", [0.0, 500.0], &[("TENDAM", "D3.1 (SL:2)")], &[]),
    ];
    let sch = tkbeam::tkd(&blks, &mut Vec::new()).unwrap();
    assert_eq!((sch.rows[0].sh.as_str(), sch.rows[0].dia, sch.rows[0].count), ("5", 8, 28));
}

#[test]
fn tkmc_lists_a_section_by_bar_position_with_anchors_into_supports() {
    let blks = [
        blk("MC", "SECTION", [0.0, 0.0], &[("SH", "5"), ("FI", "%%c8a150"), ("MC", "D2 (SL:3)"), ("L", "6000"), ("BT", "300"), ("BP", "0")], &[("DamRong", "750"), ("DamCao", "1250"), ("NhanhDai", "2")]),
        blk("SHthep", "REBAR_LINE", [100.0, -100.0], &[("SH", "1"), ("FI", "3%%c20")], &[]),
        blk("SHthep", "REBAR_LINE", [200.0, -100.0], &[("SH", "9"), ("FI", "2/g16")], &[]),
        blk("SHthep", "REBAR_LINE", [100.0, -1200.0], &[("SH", "2"), ("FI", "4/g22")], &[]),
        blk("SHthep", "REBAR_LINE", [100.0, -600.0], &[("SH", "4"), ("FI", "2/g12")], &[]),
        blk("Moc", "REBAR_LINE", [100.0, -600.0], &[("SH", "8"), ("FI", "%%c6a300")], &[]),
        blk("SHthep", "REBAR_LINE", [5000.0, 0.0], &[("SH", "0"), ("FI", "9/g40")], &[]),
    ];
    let sch = tkbeam::tkmc(&blks, &tk::Settings::default()).unwrap();
    assert_eq!(
        sch.rows,
        [
            row("5", 8, 40, 3, [80, 450, 250], tk::DAI),
            row("1", 20, 5, 3, [630, 7170, 0], tk::MOCTRAI),
            row("2", 22, 4, 3, [720, 7260, 0], tk::MOCTRAI),
            row("4", 12, 2, 3, [6570, 0, 0], tk::THANG),
            row("6", 6, 20, 3, [60, 250, 60], tk::LUOI),
        ]
    );
    assert_eq!(sch.header, Some(("D2".to_string(), 3)));
    assert!(tkbeam::tkmc(&blks[..1], &tk::Settings::default()).is_err());
}

#[test]
fn tktc_lists_a_columns_stirrups_then_bars_with_story_heights_and_laps() {
    let blks = [
        blk("Mong", "STORY", [0.0, 0.0], &[("TENCOT", "C1"), ("SOLUONG", "4")], &[]),
        blk("Tang", "STORY", [0.0, 0.0], &[("TANGCAO", "3600"), ("LCRT", "600"), ("LCRB", "600"), ("SOTANG", "")], &[("NoiThep", "2Tang-Cot-DD"), ("TrinhBay", "1000"), ("TrinhBay1", "1000")]),
        blk("DaiVong", "REBAR", [500.0, 1000.0], &[("SH", "5"), ("FI", "%%c8a100")], &[("b", "500"), ("h", "600")]),
        blk("ThepDoc", "REBAR", [100.0, -500.0], &[("SH", "1")], &[("L", "4000"), ("KieuThep", "Neo")]),
        blk("GCThepDoc", "REBAR", [200.0, 1000.0], &[("SH", "1"), ("FI", "4%%c20")], &[]),
    ];
    assert!(tkcol::needs_beam_height(&blks));
    let sch = tkcol::tktc(&blks, 600).unwrap();
    assert_eq!(sch.rows, [row("5", 8, 27, 4, [120, 200, 250], tk::DAI), row("1", 20, 4, 4, [200, 4440, 500], tk::AM)]);
    assert_eq!(sch.header, Some(("C1".to_string(), 4)));
    // Stirrups only: the column's quantity still, no header.
    let sch = tkcol::tktc(&blks[..3], 600).unwrap();
    assert_eq!((sch.rows[0].qty, sch.header), (4, None));
}

/// A drawing with TK's row blocks, the header TenSLCK and their layers, TK.dll loaded.
fn tk_session() -> Session {
    let mut s = Session::new();
    let tags = ["SH", "DK", "SLKC", "SLT", "L1", "L2", "L3", "CD", "SLTB", "TCD", "TKL", "CDTONG"];
    for b in [tk::THANG, tk::MOCTRAI, tk::AM, tk::DAI, tk::LUOI] {
        define(&mut s, b, &tags);
    }
    define(&mut s, "TenSLCK", &["TENCK", "SL"]);
    for l in ["TKT-Steel", "TEXT1"] {
        s.cmdline(&format!(r#"(command "_.-layer" "_m" "{l}" "")"#)).unwrap();
    }
    s.cmdline(r#"(setvar "CLAYER" "0")"#).unwrap();
    assert!(find(&s, "tks").is_none());
    s.execute("netload", &json!({"path": fake_dll("TK.dll")})).unwrap();
    assert!(find(&s, "tks").is_some() && find(&s, "ss").is_some());
    s
}

#[test]
fn tk_rows_go_down_from_the_point_and_ss_edits_them() {
    let mut s = tk_session();
    let sch = tk::Schedule { rows: vec![row("1", 20, 3, 2, [500, 11500, 500], tk::AM), row("2", 8, 10, 2, [80, 200, 250], tk::DAI)], header: Some(("D1".into(), 2)) };
    tk::emit(&mut s, "TKT", cadcraft_geom::Vec2::new(1000.0, 2000.0), &sch).unwrap();
    let b = vc_blocks(&s);
    let names: Vec<(&str, (f64, f64), &str)> = b.iter().map(|x| (x.0.as_str(), x.1, x.2.as_str())).collect();
    assert_eq!(names, [(tk::AM, (1000.0, 2000.0), "TKT-Steel"), (tk::DAI, (1000.0, 1437.5), "TKT-Steel"), ("TenSLCK", (1000.0, 1437.5), "TEXT1")]);
    assert_eq!([&b[0].3["TCD"], &b[0].3["TKL"], &b[0].3["CDTONG"]], ["80.4", "198", "(12500+1*900)"]);
    assert_eq!([&b[1].3["CD"], &b[1].3["SLTB"], &b[1].3["TCD"], &b[1].3["TKL"], &b[1].3["CDTONG"]], ["1060", "20", "21.2", "8", "-"]);
    assert_eq!([&b[2].3["TENCK"], &b[2].3["SL"]], ["D1", "02"]);
    // SS: the boxes filled change, the rest is kept; lengths and weights again.
    let hs: Vec<String> = s.doc().unwrap().model.iter().map(|e| e.handle.hex()).collect();
    s.execute("ss", &json!({"handles": [hs[0]], "l2": "12000"})).unwrap();
    s.execute("ss", &json!({"handles": [hs[1]], "sl": "12"})).unwrap();
    let b = vc_blocks(&s);
    assert_eq!([&b[0].3["L1"], &b[0].3["L2"], &b[0].3["CD"], &b[0].3["TCD"], &b[0].3["TKL"], &b[0].3["CDTONG"]], ["500", "12000", "13900", "83.4", "206", "(13000+1*900)"]);
    assert_eq!([&b[1].3["SLT"], &b[1].3["CD"], &b[1].3["SLTB"], &b[1].3["TCD"], &b[1].3["TKL"], &b[1].3["CDTONG"]], ["12", "1060", "24", "25.44", "10", ""]);
    // SS typed: the rows selected wait for the dialog (not the header).
    for input in ["SS", "ALL", ""] {
        s.cmdline(input).unwrap();
    }
    assert_eq!(s.netlpc.tk.ss_queue.len(), 2);
    // A block missing: nothing drawn.
    let n = s.doc().unwrap().model.len();
    let e = tk::emit(&mut s, "TKT", cadcraft_geom::Vec2::new(0.0, 0.0), &tk::Schedule { rows: vec![row("1", 8, 1, 1, [100, 0, 0], tk::TRON)], header: None }).unwrap_err();
    assert!(e.to_string().contains(tk::TRON));
    assert_eq!(s.doc().unwrap().model.len(), n);
}

#[test]
fn htc_writes_story_heights_and_critical_zones() {
    let mut s = Session::new();
    define(&mut s, "Tang", &["TANG", "CAODO", "SOTANG", "TANGCAO", "LCRT", "LCRB"]);
    let tang = |s: &mut Session, y: f64, name: &str, level: &str| {
        s.execute("insert", &json!({"name": "Tang", "at": [0, y], "attribs": {"TANG": name, "CAODO": level, "SOTANG": ""}})).unwrap();
        s.doc().unwrap().model.last().unwrap().handle
    };
    let (h1, h2) = (tang(&mut s, 0.0, "1", "+3.600"), tang(&mut s, 3300.0, "2", "+3.000"));
    let props = [("NoiThep", "1Tang-Cot-DD"), ("TrinhBay", "1000"), ("TrinhBay1", "1000")];
    let mut t1 = blk("Tang", "STORY", [0.0, 0.0], &[("TANG", "1"), ("CAODO", "+3.600"), ("SOTANG", "")], &props);
    let mut t2 = blk("Tang", "STORY", [0.0, 3300.0], &[("TANG", "2"), ("CAODO", "+3.000"), ("SOTANG", "")], &props);
    (t1.h, t2.h) = (h1, h2);
    let blks = [
        t1,
        t2,
        blk("Mong", "STORY", [0.0, 0.0], &[("CAODO", "%%p0.000")], &[]),
        blk("GCThepDoc", "REBAR", [500.0, 100.0], &[("FI", "4%%c20")], &[]),
        blk("DaiVong", "REBAR", [500.0, 1000.0], &[], &[("b", "500"), ("h", "600")]),
    ];
    let r = tkcol::htc(&mut s, &blks).unwrap();
    assert_eq!(r, json!({"stories": 2, "errors": 1}));
    let b = vc_blocks(&s);
    assert_eq!([&b[0].3["TANGCAO"], &b[0].3["LCRB"], &b[0].3["LCRT"]], ["3600", "2000", "600"]);
    assert_eq!(b[1].3["TANGCAO"], "-600");
    assert!(s.log.iter().any(|l| l.contains("story 2")), "{:?}", s.log);
}

/// Lists the dynamic properties of LPC template blocks (`NETLPC_TEMPLATE` = a template .dwg,
/// `NETLPC_BLOCKS` = names separated by commas). A probe for the port, not a check.
#[test]
#[ignore]
fn probe_template_blocks() {
    let Ok(path) = std::env::var("NETLPC_TEMPLATE") else { return };
    crate::cmd::file::set_io(crate::cmd::file::IoHooks { read: |b, name| cadcraft_io::read(b, name).map_err(|e| e.to_string()), write: |_, _| Err("no writer".into()), plot: None });
    let mut s = Session::new();
    let r = s.execute("open", &json!({"path": path})).unwrap();
    println!("open: {}", r.get("warnings").cloned().unwrap_or_default());
    let names: Vec<String> = std::env::var("NETLPC_BLOCKS").unwrap_or_default().split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
    for name in names {
        if s.doc().unwrap().block(&name).is_none() {
            println!("== {name}: MISSING");
            continue;
        }
        let h = match crate::cmd::blocks::insert(&mut s, &name, cadcraft_geom::Vec2::new(0.0, 0.0), 1.0, 0.0, &serde_json::Map::new()) {
            Ok(h) => h,
            Err(e) => {
                println!("== {name}: insert failed {e}");
                continue;
            }
        };
        let d = s.doc().unwrap();
        let attrs: Vec<String> = match &d.entity(h).unwrap().kind {
            EntityKind::Insert(i) => i.attribs.iter().map(|a| format!("{}={}", a.tag, a.text.value)).collect(),
            _ => vec![],
        };
        match cadcraft_doc::dynblock::custom_properties(d, h) {
            Some((_, props)) => {
                println!("== {name}: attrs {attrs:?}");
                for p in props {
                    println!("   {} = {:?} editable={} choices={:?}", p.name, p.value, p.editable, p.choices);
                }
            }
            None => println!("== {name}: not dynamic; attrs {attrs:?}"),
        }
    }
}

/// Dumps the raw groups of flip and rotation parameters and actions of a template.
#[test]
#[ignore]
fn probe_template_flips() {
    let Ok(path) = std::env::var("NETLPC_TEMPLATE") else { return };
    crate::cmd::file::set_io(crate::cmd::file::IoHooks { read: |b, name| cadcraft_io::read(b, name).map_err(|e| e.to_string()), write: |_, _| Err("no writer".into()), plot: None });
    let mut s = Session::new();
    s.execute("open", &json!({"path": path})).unwrap();
    let d = s.doc().unwrap();
    let mut seen: std::collections::HashMap<String, usize> = Default::default();
    for o in d.foreign.objects.iter() {
        let k = o.kind.to_ascii_uppercase();
        if !(k.contains("FLIP") || k.contains("ROTAT")) {
            continue;
        }
        let n = seen.entry(k.clone()).or_default();
        *n += 1;
        if *n > 2 {
            continue;
        }
        println!("== {k} {}", o.handle.hex());
        for t in &o.tags {
            println!("   {} {}", t.code, t.value);
        }
    }
    println!("{seen:?}");
}

/// Dumps the value records of flip parameters on a template's references.
#[test]
#[ignore]
fn probe_template_flip_values() {
    let Ok(path) = std::env::var("NETLPC_TEMPLATE") else { return };
    crate::cmd::file::set_io(crate::cmd::file::IoHooks { read: |b, name| cadcraft_io::read(b, name).map_err(|e| e.to_string()), write: |_, _| Err("no writer".into()), plot: None });
    let mut s = Session::new();
    s.execute("open", &json!({"path": path})).unwrap();
    let d = s.doc().unwrap();
    let objs: std::collections::HashMap<cadcraft_doc::Handle, &_> = d.foreign.objects.iter().map(|o| (o.handle, o)).collect();
    let entries = |h: cadcraft_doc::Handle| -> Vec<(String, cadcraft_doc::Handle)> {
        let Some(o) = objs.get(&h) else { return vec![] };
        let mut out = vec![];
        let mut key = None;
        for t in &o.tags {
            match t.code {
                3 => key = Some(t.value.clone()),
                350 | 360 => {
                    if let (Some(k), Some(h)) = (key.take(), cadcraft_doc::Handle::parse_hex(&t.value)) {
                        out.push((k, h));
                    }
                }
                _ => {}
            }
        }
        out
    };
    let get = |h: cadcraft_doc::Handle, k: &str| entries(h).into_iter().find(|(x, _)| x.eq_ignore_ascii_case(k)).map(|(_, h)| h);
    let mut shown = 0;
    for e in d.model.iter() {
        let EntityKind::Insert(i) = &e.kind else { continue };
        let Some(r) = cadcraft_doc::dynblock::reference(d, e.handle) else { continue };
        let Some(m) = cadcraft_doc::dynblock::dynamic_block(d, &r.definition) else { continue };
        let flips: Vec<i32> = m.parameters.iter().filter(|p| matches!(p.kind, cadcraft_doc::dynblock::ParameterKind::Flip { .. })).map(|p| p.node).collect();
        if flips.is_empty() {
            continue;
        }
        let Some(x) = d.foreign.entities.get(&e.handle).and_then(|x| x.xdict) else { continue };
        let Some(rep) = get(x, "AcDbBlockRepresentation") else { continue };
        let Some(data) = get(rep, "AppDataCache").and_then(|c| get(c, "ACAD_ENHANCEDBLOCKDATA")) else { continue };
        println!("== {} {} ({}) flips {flips:?}", r.definition, e.handle.hex(), i.block);
        for (k, h) in entries(data) {
            if let Ok(n) = k.parse::<i32>() && flips.contains(&n) {
                if let Some(o) = objs.get(&h) {
                    println!("  node {n} {}: {:?}", o.kind, o.tags.iter().map(|t| format!("{}={}", t.code, t.value)).collect::<Vec<_>>());
                    for (k2, h2) in entries(h) {
                        if let Some(o2) = objs.get(&h2) {
                            println!("     {k2} {}: {:?}", o2.kind, o2.tags.iter().map(|t| format!("{}={}", t.code, t.value)).collect::<Vec<_>>());
                        }
                    }
                }
            }
        }
        // History.
        if let Some(hist) = get(rep, "AcDbRepData") {
            let _ = hist;
        }
        for (k, h) in entries(rep) {
            if let Some(o) = objs.get(&h) && o.kind.to_ascii_uppercase().contains("HISTORY") {
                println!("  {k} {}: {:?}", o.kind, o.tags.iter().map(|t| format!("{}={}", t.code, t.value)).collect::<Vec<_>>());
            }
        }
        shown += 1;
        if shown >= 4 {
            break;
        }
    }
}

#[test]
fn vd_reads_bars_areas_and_cross_beams_like_mainfrm() {
    assert_eq!((vd::nd("4d25"), vd::nd("2d18"), vd::nd("")), ((4, 25), (2, 18), (0, 0)));
    assert_eq!((vd::letter(1), vd::letter(15), vd::letter(0), vd::letter(16)), ("a", "o", "", ""));
    let mut f = vd::Form::default();
    assert_eq!(vd::supports(&f), 4);
    // 4Ø25 = 19.63 cm².
    assert_eq!(vd::areas(&f)[0], (19.6, 19.6));
    // No "Ngắt thép": span 2's main bars come from span 1; a cut takes its own.
    f.bars[0].top = "3d20".into();
    f.bars[1].top = "5d28".into();
    f.bars[2].cut = "NGAT".into();
    f.bars[2].top = "2d16".into();
    f.bars[1].top_extra = "2d22".into();
    assert_eq!(vd::main_bars(&f, 1), ("3d20".into(), "4d25".into()));
    assert_eq!(vd::main_bars(&f, 2), ("2d16".into(), "4d25".into()));
    assert_eq!(vd::main_bars(&f, 3), ("2d16".into(), "4d25".into()));
    let b = vd::bars(&f);
    assert_eq!((b[1][0], b[1][1], b[2][0]), ((3, 20), (2, 22), (2, 16)));
    assert_eq!(vd::areas(&f)[1].0, 17.0);
    assert_eq!(vd::cross("500a800b100c120").unwrap(), (500.0, 800.0, 100.0, 120.0));
    assert_eq!(vd::cross("400a700b-100c120").unwrap().2, -100.0);
    assert!(vd::cross("400x700").is_err());
    assert_eq!((vd::g7(33.33333), vd::g7(50.0), vd::g7(0.1234567)), ("33.33333".into(), "50".into(), "0.1234567".into()));
}

#[test]
fn vd_warns_like_mainfrm_before_drawing() {
    let mut f = vd::Form::default();
    f.bars[1].top_extra = "6d25".into();
    let w = vd::check(&f).unwrap();
    assert!(w.iter().any(|x| x.starts_with("Gia cường gối 2 vượt quá 50%")), "{w:?}");
    assert!(w.iter().any(|x| x.starts_with("Vùng tới hạn gối 2")), "{w:?}");
    f.last_name = f.name.clone();
    assert!(vd::check(&f).unwrap().iter().any(|x| x.contains("chưa thay đổi tên dầm")));
    f.geo.iter_mut().skip(1).for_each(|g| g.kind.clear());
    assert!(vd::check(&f).is_err());
}

#[test]
fn vd_picks_main_bar_shapes_like_vd_dll() {
    use vd::classify;
    let shape = |c: vd::Shape| (c.block, c.c, c.f, c.g);
    // Bars on through both supports.
    assert_eq!(shape(classify("", "", 900.0, 600.0, 500.0, -200.0, -200.0, -200.0)), ("Giua", 0, 600.0, 500.0));
    // The beam's ends: anchored into a wide support, straight into a narrow one.
    assert_eq!(shape(classify("UON", "UON", 900.0, 600.0, 500.0, 0.0, -200.0, 0.0)), ("Neo2", 0, 600.0, 500.0));
    assert_eq!(shape(classify("UON", "UON", 400.0, 600.0, 500.0, 0.0, -200.0, 0.0)), ("Thang0", 0, 400.0, 400.0));
    assert_eq!(shape(classify("UON", "UON", 550.0, 600.0, 500.0, 0.0, -200.0, 0.0)), ("Neo1", 1, 550.0, 500.0));
    // A level step over (v - 100) / 6 cuts the bar where it was meant to go on.
    assert_eq!(shape(classify("", "", 900.0, 600.0, 500.0, -200.0, -200.0, 100.0)).0, "Cuoi1");
    assert_eq!(shape(classify("", "", 900.0, 600.0, 500.0, -200.0, -200.0, -500.0)), ("Cuoi", 0, 600.0, 900.0));
    assert_eq!(shape(classify("UON", "", 900.0, 600.0, 500.0, 0.0, -200.0, -200.0)), ("Dau1", 0, 600.0, 500.0));
    assert_eq!(shape(classify("UON", "", 300.0, 600.0, 500.0, 0.0, -200.0, -200.0)), ("Dau0", 0, 300.0, 500.0));
}

/// A drawing with VD's layers and dimension style but no template blocks, VD.dll loaded.
fn vd_session() -> Session {
    let mut s = Session::new();
    for l in ["BEAM", "REBAR", "SECTION", "COLUMN", "DIM", "HIDDEN_LINE", "ketcau-8"] {
        s.cmdline(&format!(r#"(command "_.-layer" "_m" "{l}" "")"#)).unwrap();
    }
    s.cmdline(r#"(setvar "CLAYER" "0")"#).unwrap();
    assert!(find(&s, "vd").is_none());
    s.execute("netload", &json!({"path": fake_dll("VD.dll")})).unwrap();
    assert!(find(&s, "vd").is_some());
    s
}

#[test]
fn vd_without_the_template_says_what_is_missing_and_draws_nothing() {
    let mut s = vd_session();
    let n = s.doc().unwrap().model.len();
    let e = s.execute("vd", &json!({"at": [0, 0]})).unwrap_err().to_string();
    assert!(e.contains("1-50"), "{e}");
    s.execute("dimstyle", &json!({"name": "1-50"})).unwrap();
    let e = s.execute("vd", &json!({"at": [0, 0]})).unwrap_err().to_string();
    assert!(e.contains("Goicm") && e.contains("Nhipdam"), "{e}");
    assert_eq!(s.doc().unwrap().model.len(), n);
    // Typed: the point prompt; Enter ends it with nothing drawn.
    for input in ["VD", ""] {
        s.cmdline(input).unwrap();
    }
    assert_eq!(s.doc().unwrap().model.len(), n);
}

#[test]
fn vd_scan_reads_supports_and_cross_beams_from_a_plan_strip() {
    let mut f = vd::Form::default();
    let l = |layer: &str, x: f64, len: f64| (layer.to_string(), x, len);
    let lines = [l("COLUMN", 4700.0, 500.0), l("COLUMN", 0.0, 600.0), l("CENTER_LINE", 300.0, 1000.0), l("CENTER_LINE", 5000.0, 1000.0), l("BEAM", 2500.0, 300.0), l("BEAM", 0.0, 600.0), l("BEAM", 4700.0, 500.0)];
    vd::scan(&mut f, &lines);
    let rows: Vec<(&str, &str, &str, &str, &str)> = f.geo.iter().map(|g| (g.axis.as_str(), g.spacing.as_str(), g.kind.as_str(), g.width.as_str(), g.offset.as_str())).collect();
    assert_eq!(rows, [("", "4700", "COT", "600", "0"), ("", "0", "COT", "500", "-50")]);
    assert_eq!(f.geo[0].cross, ["600a0b0c140", "300a0b2350c140"]);
    assert_eq!(f.geo[1].cross, ["500a0b-50c140"]);
    assert_eq!((f.geo[0].beam_height.as_str(), f.bars.len()), ("", 2));
    // A column no axis crosses: "-", on the axis.
    vd::scan(&mut f, &[l("COLUMN", 0.0, 400.0)]);
    assert_eq!((f.geo[0].axis.as_str(), f.geo[0].offset.as_str()), ("-", "0"));
}

#[test]
fn mcn_reads_stirrups_and_bars_and_keys_sections_like_vd_dll() {
    assert_eq!((vdmcn::stirrup_text("%%c8a100"), vdmcn::stirrup_text("/g10a200")), ((8.0, 100.0), (10.0, 200.0)));
    assert_eq!((vdmcn::bar_text("4/g25"), vdmcn::bar_text("2%%c8")), ((4, 25), (2, 8)));
    let bar = |sh: &str, dia, cnt, depth| vdmcn::Bar { kind: 0.0, sh: sh.into(), dia, cnt, depth };
    // Top corners, a second top layer 75 lower, side bars mid-depth (not drawn), bottom.
    let mut sec = vdmcn::Section { e: 10.0, f: 4.0, h: 200.0, i: 1500.0, j: 2000.0, l: 200.0, ..Default::default() };
    sec.t = vec![bar("1", 25, 4, 1875.0), bar("5", 12, 2, 1000.0), bar("2", 25, 4, 125.0), bar("2a", 20, 2, 200.0), bar("1a", 22, 2, 1810.0)];
    vdmcn::classify(&mut sec);
    let kinds: Vec<(String, f64)> = sec.t.iter().map(|b| (b.sh.clone(), b.kind)).collect();
    assert_eq!(kinds, [("2".to_string(), 1.0), ("2a".into(), 3.0), ("5".into(), 1000.0), ("1a".into(), 4.0), ("1".into(), 6.0)]);
    assert_eq!(sec.c, "104200150020002001425322042226425");
    // 4Ø25 + 2Ø20 = 19.6 + 6.3; 2Ø22 + 4Ø25 = 7.6 + 19.6.
    assert_eq!(vdmcn::areas(&sec), (25.9, 27.2));
}

#[test]
fn vmc_puts_bars_that_do_not_fit_in_a_second_layer_and_needs_the_template() {
    let mut f = vdvmc::Form::default();
    let (sec, warn) = vdvmc::section(&f);
    assert_eq!((sec.i, sec.j, sec.m, sec.n, warn), (500.0, 1000.0, 0.001, std::f64::consts::PI, None));
    let bars: Vec<(f64, i64, i64)> = sec.t.iter().map(|b| (b.kind, b.cnt, b.dia)).collect();
    assert_eq!(bars, [(1.0, 2, 22), (6.0, 2, 20)]);
    assert_eq!(vdvmc::title(&f), "D.2-1 (SL:02)");
    // 200 wide: 5Ø22 do not fit 30 apart, 3 go in the first layer; legs over 5 are 5.
    f.top = "5d22".into();
    f.stirrup = "6d10a150".into();
    let (sec, warn) = vdvmc::section(&f);
    let bars: Vec<(f64, i64)> = sec.t.iter().map(|b| (b.kind, b.cnt)).collect();
    assert_eq!(bars, [(1.0, 3), (6.0, 2), (3.0, 2)]);
    assert_eq!(sec.f, 5.0);
    assert!(warn.is_some_and(|w| w.contains("tối đa đai 5 nhánh")));
    let mut s = vd_session();
    assert!(find(&s, "mcn").is_some() && find(&s, "vmc").is_some());
    let e = s.execute("vmc", &json!({"at": [0, 0]})).unwrap_err().to_string();
    assert!(e.contains("REBAR_LINE"), "{e}");
    let e = s.execute("mcn", &json!({"at": [0, 0], "handles": []})).unwrap_err().to_string();
    assert!(e.contains("REBAR_LINE"), "{e}");
}

/// Draws the form's default beam in Beam template.dwg (`NETLPC_TEMPLATE`) and lists what came
/// out. A probe for the port, not a check.
#[test]
#[ignore]
fn probe_vd_template() {
    let Ok(path) = std::env::var("NETLPC_TEMPLATE") else { return };
    crate::cmd::file::set_io(crate::cmd::file::IoHooks { read: |b, name| cadcraft_io::read(b, name).map_err(|e| e.to_string()), write: |_, _| Err("no writer".into()), plot: None });
    let mut s = Session::new();
    s.execute("open", &json!({"path": path})).unwrap();
    let n0 = s.doc().unwrap().model.len();
    let f = vd::Form::default();
    let r = vd::draw(&mut s, &f, cadcraft_geom::Vec2::new(100000.0, 0.0));
    println!("draw: {r:?}");
    let d = s.doc().unwrap();
    let mut count: std::collections::BTreeMap<String, usize> = Default::default();
    for e in d.model.iter().skip(n0) {
        let k = match &e.kind {
            EntityKind::Insert(i) => format!("{} [{}]", cadcraft_doc::dynblock::effective_name(d, e.handle).unwrap_or(i.block.clone()), e.common.layer),
            EntityKind::Dimension(_) => format!("dimension [{}]", e.common.layer),
            other => format!("{other:?}").chars().take(20).collect(),
        };
        *count.entry(k).or_default() += 1;
    }
    for (k, v) in count {
        println!("  {v:3} {k}");
    }
    for l in s.log.iter().filter(|l| l.starts_with("VD")) {
        println!("  log: {l}");
    }
    // NETLPC_MCN: MCN on everything drawn, the sections in a row below.
    if std::env::var("NETLPC_MCN").is_ok() {
        let hs: Vec<cadcraft_doc::Handle> = s.doc().unwrap().model.iter().skip(n0).map(|e| e.handle).collect();
        let r = vdmcn::mcn(&mut s, &hs, cadcraft_geom::Vec2::new(100000.0, -9000.0));
        println!("mcn: {r:?}");
        for l in s.log.iter().filter(|l| l.starts_with("MCN") || l.starts_with("Lỗi")) {
            println!("  log: {l}");
        }
    }
    // NETLPC_TK: TKD on the beam, TKMC on its sections (after NETLPC_MCN).
    if std::env::var("NETLPC_TK").is_ok() {
        s.execute("netload", &json!({"path": fake_dll("TK.dll")})).unwrap();
        let hs: Vec<String> = s.doc().unwrap().model.iter().skip(n0).map(|e| e.handle.hex()).collect();
        let n1 = s.doc().unwrap().model.len();
        probe_run(&mut s, "tkd", json!({"handles": hs, "at": [135000, 2000]}));
        probe_show(&s, n1, "tkd");
    }
    // NETLPC_VMC: VMC's default section, read back.
    if std::env::var("NETLPC_VMC").is_ok() {
        let n1 = s.doc().unwrap().model.len();
        let f = vdvmc::Form { top: "5d22".into(), ..Default::default() };
        println!("vmc: {:?}", vdvmc::draw(&mut s, &f, cadcraft_geom::Vec2::new(120000.0, -9000.0)));
        let hs: Vec<cadcraft_doc::Handle> = s.doc().unwrap().model.iter().skip(n1).map(|e| e.handle).collect();
        let mut back = vdvmc::Form { name: "?".into(), ..Default::default() };
        println!("read: {:?}", vdvmc::read_back(&s, &mut back, &hs));
        println!("  back {back:?}");
        if std::env::var("NETLPC_TK").is_ok() {
            let hs: Vec<String> = hs.iter().map(|h| h.hex()).collect();
            let n2 = s.doc().unwrap().model.len();
            probe_run(&mut s, "tkmc", json!({"handles": hs, "at": [150000, 2000]}));
            probe_show(&s, n2, "tkmc");
        }
    }
    // NETLPC_DUMP: blocks whose properties and attributes to list.
    let dump: Vec<String> = std::env::var("NETLPC_DUMP").unwrap_or_default().split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
    let d = s.doc().unwrap();
    for e in d.model.iter().skip(n0) {
        let EntityKind::Insert(i) = &e.kind else { continue };
        let name = cadcraft_doc::dynblock::effective_name(d, e.handle).unwrap_or(i.block.clone());
        if !dump.contains(&name) {
            continue;
        }
        println!("== {name} at ({:.0}, {:.0})", i.insert.x, i.insert.y);
        for a in &i.attribs {
            println!("   attr {}={} at ({:.0}, {:.0})", a.tag, a.text.value, a.text.insert.x, a.text.insert.y);
        }
        if let Some((_, props)) = cadcraft_doc::dynblock::custom_properties(d, e.handle) {
            println!("   {}", props.iter().map(|p| format!("{}={:?}", p.name, p.value)).collect::<Vec<_>>().join(" "));
        }
    }
    // NETLPC_OUT: a folder for a picture of the beam and the drawing.
    if let Ok(out) = std::env::var("NETLPC_OUT") {
        let d = s.doc().unwrap();
        let w = cadcraft_geom::Bounds2::new(cadcraft_geom::Vec2::new(98000.0, -11000.0), cadcraft_geom::Vec2::new(131000.0, 4000.0));
        std::fs::write(format!("{out}/vd.png"), cadcraft_io::write_framed(d, "vd.png", Some(w)).unwrap()).unwrap();
        let w = cadcraft_geom::Bounds2::new(cadcraft_geom::Vec2::new(99000.0, -3000.0), cadcraft_geom::Vec2::new(108000.0, 2500.0));
        std::fs::write(format!("{out}/vd-span1.png"), cadcraft_io::write_framed(d, "vd.png", Some(w)).unwrap()).unwrap();
        let w = cadcraft_geom::Bounds2::new(cadcraft_geom::Vec2::new(99000.0, -16000.0), cadcraft_geom::Vec2::new(125000.0, -8000.0));
        std::fs::write(format!("{out}/vd-mc.png"), cadcraft_io::write_framed(d, "vd.png", Some(w)).unwrap()).unwrap();
        std::fs::write(format!("{out}/vd.dwg"), cadcraft_io::write(d, "vd.dwg").unwrap()).unwrap();
    }
}

/// Sets properties of one template block step by step (`NETLPC_BLOCK`, `NETLPC_STEPS` =
/// "Ls=6900;F1=Flipped") and lists where its attributes go. A probe for the port.
#[test]
#[ignore]
fn probe_block_steps() {
    let Ok(path) = std::env::var("NETLPC_TEMPLATE") else { return };
    crate::cmd::file::set_io(crate::cmd::file::IoHooks { read: |b, name| cadcraft_io::read(b, name).map_err(|e| e.to_string()), write: |_, _| Err("no writer".into()), plot: None });
    let mut s = Session::new();
    s.execute("open", &json!({"path": path})).unwrap();
    let name = std::env::var("NETLPC_BLOCK").unwrap();
    let h = crate::cmd::blocks::insert(&mut s, &name, cadcraft_geom::Vec2::new(0.0, 0.0), 1.0, 0.0, &serde_json::Map::new()).unwrap();
    let show = |s: &Session, step: &str| {
        let d = s.doc().unwrap();
        let e = d.entity(h).unwrap();
        let EntityKind::Insert(i) = &e.kind else { return };
        let at: Vec<String> = i.attribs.iter().map(|a| format!("{} ({:.0},{:.0}) al{:?} h{:?} r{:.2}", a.tag, a.text.insert.x, a.text.insert.y, a.text.align_pt.map(|p| (p.x.round(), p.y.round())), a.text.halign, a.text.rotation)).collect();
        println!("{step}: {at:?}");
        if std::env::var("NETLPC_DIMS").is_ok() {
            for e in d.block(&i.block).unwrap().entities.iter() {
                if let EntityKind::Dimension(dm) = &e.kind {
                    println!("     dim {:?} p13 ({:.0},{:.0}) p14 ({:.0},{:.0}) def ({:.0},{:.0}) m {:.0} text {:?} block {:?}", dm.kind, dm.p13.x, dm.p13.y, dm.p14.x, dm.p14.y, dm.defpt.x, dm.defpt.y, dm.measurement, dm.text, dm.block);
                }
            }
        }
    };
    show(&s, "start");
    for step in std::env::var("NETLPC_STEPS").unwrap().split(';') {
        let (k, v) = step.split_once('=').unwrap();
        let r = cadcraft_doc::dynblock::set_property(s.doc_mut().unwrap(), h, k, v);
        show(&s, &format!("{step} {r:?}"));
    }
}

/// Lists the actions of one template block (`NETLPC_BLOCK`): their selections by object type and
/// stretch vertices. A probe for the port.
#[test]
#[ignore]
fn probe_block_actions() {
    let Ok(path) = std::env::var("NETLPC_TEMPLATE") else { return };
    crate::cmd::file::set_io(crate::cmd::file::IoHooks { read: |b, name| cadcraft_io::read(b, name).map_err(|e| e.to_string()), write: |_, _| Err("no writer".into()), plot: None });
    let mut s = Session::new();
    s.execute("open", &json!({"path": path})).unwrap();
    let name = std::env::var("NETLPC_BLOCK").unwrap();
    let d = s.doc().unwrap();
    let b = d.block(&name).unwrap();
    let m = cadcraft_doc::dynblock::dynamic_block(d, &name).unwrap();
    let what = |h: &cadcraft_doc::Handle| {
        if let Some(e) = b.entities.iter().find(|e| e.handle == *h) {
            let k = format!("{:?}", e.kind);
            return format!("{}:{}", h.hex(), k.split(['(', ' ', '{']).next().unwrap_or(""));
        }
        if let Some(p) = m.parameters.iter().find(|p| p.handle == *h) {
            return format!("{}:param {}", h.hex(), p.kind.label().unwrap_or_default());
        }
        format!("{}:?", h.hex())
    };
    for p in &m.parameters {
        println!("param {} node {} {:?}", p.kind.label().unwrap_or_default(), p.node, p.kind);
    }
    for a in &m.actions {
        println!("action {} conns {:?}", a.name, a.connections);
        println!("   sel {:?}", a.selection.iter().map(what).collect::<Vec<_>>());
        if let cadcraft_doc::dynblock::ActionKind::Stretch { frame, vertices, .. } = &a.kind {
            println!("   frame {frame:?}");
            println!("   verts {:?}", vertices.iter().map(|(h, v)| format!("{} {v:?}", what(h))).collect::<Vec<_>>());
        }
    }
}

/// Runs `cmd` with JSON `p`, and prints what it gave (a probe helper).
fn probe_run(s: &mut Session, cmd: &str, p: serde_json::Value) {
    let r = s.execute(cmd, &p);
    println!("{cmd}: {}", match &r { Ok(v) => v.to_string(), Err(e) => format!("ERROR {e}") });
}

/// Lists the blocks after model index `n0` by name and layer, and saves a picture of them
/// (`NETLPC_OUT/<name>.png`).
fn probe_show(s: &Session, n0: usize, name: &str) {
    let d = s.doc().unwrap();
    let mut count: std::collections::BTreeMap<String, usize> = Default::default();
    let mut bb = cadcraft_geom::Bounds2::EMPTY;
    for e in d.model.iter().skip(n0) {
        let k = match &e.kind {
            EntityKind::Insert(i) => {
                bb = bb.union(&cadcraft_geom::Bounds2::new(i.insert.xy(), i.insert.xy()));
                format!("{} [{}]", cadcraft_doc::dynblock::effective_name(d, e.handle).unwrap_or(i.block.clone()), e.common.layer)
            }
            other => format!("{other:?}").chars().take(16).collect(),
        };
        *count.entry(k).or_default() += 1;
    }
    for (k, v) in count {
        println!("  {v:3} {k}");
    }
    for l in s.log.iter().rev().take(8) {
        println!("  log: {l}");
    }
    if let (Ok(out), true) = (std::env::var("NETLPC_OUT"), bb.min.x.is_finite()) {
        let pad = cadcraft_geom::Vec2::new(6000.0, 6000.0);
        let w = cadcraft_geom::Bounds2::new(bb.min - pad, bb.max + pad);
        std::fs::write(format!("{out}/{name}.png"), cadcraft_io::write_framed(d, "x.png", Some(w)).unwrap()).unwrap();
    }
}

/// VC in Column template.dwg (`NETLPC_TEMPLATE`), then HTC and TKTC on what it drew.
#[test]
#[ignore]
fn probe_vc_template() {
    let Ok(path) = std::env::var("NETLPC_TEMPLATE") else { return };
    crate::cmd::file::set_io(crate::cmd::file::IoHooks { read: |b, name| cadcraft_io::read(b, name).map_err(|e| e.to_string()), write: |_, _| Err("no writer".into()), plot: None });
    let mut s = Session::new();
    s.execute("open", &json!({"path": path})).unwrap();
    for dll in ["VC.dll", "TK.dll"] {
        s.execute("netload", &json!({"path": fake_dll(dll)})).unwrap();
    }
    let n0 = s.doc().unwrap().model.len();
    s.netlpc.vc = vc::Form { name: "C1".into(), qty: "4".into(), base: "-1.5".into(), stories: stories(&["3600", "3300", "3300", "3300", "3300"]), ..Default::default() };
    probe_run(&mut s, "vc", json!({"at": [200000, 0]}));
    probe_show(&s, n0, "vc");
    // The callouts the user adds after VC (FI = bars), as TKTC reads them.
    let drawn: Vec<cadcraft_doc::Handle> = s.doc().unwrap().model.iter().skip(n0).map(|e| e.handle).collect();
    let bars: Vec<(String, cadcraft_geom::Vec2)> = tk::blocks(&s, &drawn, &[]).unwrap().into_iter().filter(|b| b.name == "ThepDoc").map(|b| (b.attr("SH").unwrap_or_default().to_string(), b.at)).collect();
    for (k, (sh, at)) in bars.iter().enumerate() {
        let fi = if k < 2 { "8%%c22" } else if k < 4 { "8%%c20" } else { "8%%c18" };
        let mut a = serde_json::Map::new();
        a.insert("SH".into(), json!(sh));
        a.insert("FI".into(), json!(fi));
        insert_dyn(&mut s, "probe", "GCThepDoc", cadcraft_geom::Vec2::new(at.x + 300.0, at.y + 600.0), 0.0, "REBAR", &[], &[], &a).unwrap();
    }
    let mut a = serde_json::Map::new();
    a.insert("SH".into(), json!("4"));
    a.insert("FI".into(), json!("%%c8a100"));
    insert_dyn(&mut s, "probe", "DaiVong", cadcraft_geom::Vec2::new(202000.0, 1500.0), 0.0, "REBAR", &[("b", 400.0), ("h", 600.0)], &[], &a).unwrap();
    let all: Vec<cadcraft_doc::Handle> = s.doc().unwrap().model.iter().skip(n0).map(|e| e.handle).collect();
    for b in tk::blocks(&s, &all, &[]).unwrap() {
        if b.name != "Tang" {
            eprintln!("  {} at {:?} attrs {:?} props {:?}", b.name, b.at, b.attrs, b.props);
        }
    }
    let hs: Vec<String> = s.doc().unwrap().model.iter().skip(n0).map(|e| e.handle.hex()).collect();
    probe_run(&mut s, "htc", json!({"handles": hs}));
    let n1 = s.doc().unwrap().model.len();
    probe_run(&mut s, "tktc", json!({"handles": hs, "at": [230000, 20000]}));
    probe_show(&s, n1, "tktc");
}

/// RTS → SHT → TKS in the real Slab template.dwg (`NETLPC_TEMPLATE`), pictures in `NETLPC_OUT`.
#[test]
#[ignore]
fn probe_slab_template() {
    let Ok(path) = std::env::var("NETLPC_TEMPLATE") else { return };
    crate::cmd::file::set_io(crate::cmd::file::IoHooks { read: |b, name| cadcraft_io::read(b, name).map_err(|e| e.to_string()), write: |_, _| Err("no writer".into()), plot: None });
    let mut s = Session::new();
    s.execute("open", &json!({"path": path})).unwrap();
    for dll in ["SHT.dll", "TK.dll"] {
        s.execute("netload", &json!({"path": fake_dll(dll)})).unwrap();
    }
    let n0 = s.doc().unwrap().model.len();
    outline(&mut s, "ST-Slab", [300000.0, 0.0], [306000.0, 4000.0]);
    outline(&mut s, "ST-Open", [302000.0, 1500.0], [303000.0, 2500.0]);
    let lines: Vec<String> = s.doc().unwrap().model.iter().skip(n0).map(|e| e.handle.hex()).collect();
    let n1 = s.doc().unwrap().model.len();
    probe_run(&mut s, "rts", json!({"handles": lines, "dir": "X", "ext_left": "200", "ext_right": "200"}));
    probe_run(&mut s, "rts", json!({"handles": lines, "dir": "Y", "fi": "8", "a": "200"}));
    let bars: Vec<String> = s.doc().unwrap().model.iter().skip(n1).map(|e| e.handle.hex()).collect();
    probe_run(&mut s, "sht", json!({"handles": bars}));
    let all: Vec<cadcraft_doc::Handle> = s.doc().unwrap().model.iter().skip(n1).map(|e| e.handle).collect();
    for b in tk::blocks(&s, &all, &[]).unwrap() {
        eprintln!("  {} [{}] at {:?} attrs {:?} props {:?}", b.name, b.layer, b.at, b.attrs, b.props);
    }
    probe_show(&s, n0, "rts");
    let n2 = s.doc().unwrap().model.len();
    probe_run(&mut s, "tks", json!({"handles": bars, "at": [310000, 4000]}));
    probe_show(&s, n2, "tks");
}

/// TDT on the pile blocks of Pile template.dwg (`NETLPC_TEMPLATE`), then TD on three points.
#[test]
#[ignore]
fn probe_pile_template() {
    let Ok(path) = std::env::var("NETLPC_TEMPLATE") else { return };
    crate::cmd::file::set_io(crate::cmd::file::IoHooks { read: |b, name| cadcraft_io::read(b, name).map_err(|e| e.to_string()), write: |_, _| Err("no writer".into()), plot: None });
    let mut s = Session::new();
    s.execute("open", &json!({"path": path})).unwrap();
    s.execute("netload", &json!({"path": fake_dll("TD.dll")})).unwrap();
    let d = s.doc().unwrap();
    let mut layers: std::collections::BTreeMap<String, usize> = Default::default();
    let mut hs = Vec::new();
    for e in d.model.iter() {
        if let EntityKind::Insert(i) = &e.kind {
            *layers.entry(format!("{} [{}] attrs {:?}", i.block, e.common.layer, i.attribs.iter().map(|a| a.tag.as_str()).collect::<Vec<_>>())).or_default() += 1;
            hs.push(e.handle.hex());
        }
    }
    for (k, v) in &layers {
        println!("  {v:3} {k}");
    }
    let mut bb = cadcraft_geom::Bounds2::EMPTY;
    for e in d.model.iter() {
        if let EntityKind::Insert(i) = &e.kind {
            bb = bb.union(&cadcraft_geom::Bounds2::new(i.insert.xy(), i.insert.xy()));
        }
    }
    println!("  inserts within {bb:?}");
    let n0 = s.doc().unwrap().model.len();
    let at = [bb.max.x + 5000.0, bb.max.y];
    probe_run(&mut s, "tdt", json!({"handles": hs, "at": at}));
    probe_show(&s, n0, "tdt");
    let n1 = s.doc().unwrap().model.len();
    probe_run(&mut s, "td", json!({"at": [at[0] + 20000.0, at[1]], "points": [[1000.5, 2000.25], [-3500, 1200], [0, -2500.75]]}));
    probe_show(&s, n1, "td");
    let d = s.doc().unwrap();
    for e in d.model.iter() {
        if let EntityKind::Insert(i) = &e.kind
            && (i.block == "TDC" || i.attribs.iter().any(|a| a.tag == "SHC"))
        {
            let a: Vec<String> = i.attribs.iter().map(|a| format!("{}={}", a.tag, a.text.value)).collect();
            println!("  {} at ({:.4}, {:.4}) scale {:.4} {}", i.block, i.insert.x, i.insert.y, i.scale.x, a.join(" "));
        }
    }
}
