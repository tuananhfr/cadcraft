use super::*;

#[test]
fn macro_names_resolve_like_vbarun() {
    assert_eq!(lookup("tub12").unwrap(), Macro::Swap { name: "TUB12", from: 1, to: 2 });
    assert_eq!(lookup("TUB.dvb!ThisDrawing.TUB43").unwrap(), Macro::Swap { name: "TUB43", from: 4, to: 3 });
    assert_eq!(lookup("ThisDrawing.tub34").unwrap(), Macro::Swap { name: "TUB34", from: 3, to: 4 });
    assert_eq!(lookup("tKTHEP").unwrap(), Macro::Tkthep);
    assert_eq!(lookup(" \"sld\" ").unwrap(), Macro::Sld);
    let err = lookup("Module1.VeDam").unwrap_err().to_string();
    assert!(err.contains("UbotCAD does not run VBA; macro Module1.VeDam is not supported"), "{err}");
}

#[test]
fn every_tub_wrapper_has_a_macro() {
    // TUB.lsp: c:tub12 … c:tub43, twelve wrappers.
    for (a, b) in [(1, 2), (2, 1), (1, 3), (3, 1), (2, 3), (3, 2), (1, 4), (2, 4), (3, 4), (4, 1), (4, 2), (4, 3)] {
        assert_eq!(
            lookup(&format!("tub{a}{b}")).unwrap(),
            Macro::Swap { name: SWAPS.iter().find(|s| s.1 == a && s.2 == b).unwrap().0, from: a, to: b }
        );
    }
}

#[test]
fn numbers_read_and_print_like_vb() {
    assert_eq!(vb_num("2.00"), Some(2.0));
    assert_eq!(vb_num(" 16 "), Some(16.0));
    assert_eq!(vb_num("%%c16"), Some(16.0));
    assert_eq!(vb_num("Ø10"), Some(10.0));
    assert_eq!(vb_num("0,25"), Some(0.25));
    assert_eq!(vb_num(""), None);
    assert_eq!(vb_num("abc"), None);
    assert_eq!(vb_num("NaN"), None);
    assert_eq!(vb_str(2.0 + 6.0 + 4.0 + 2.44 + 8.44 + 6.72 + 10.0 + 10.0 + 4.0 + 6.0 + 6.0 + 8.0), "73.6");
    assert_eq!(vb_str(0.1 + 0.2), "0.3");
    assert_eq!(vb_str(16.0), "16");
    assert_eq!(vb_str(0.0), "0");
    assert_eq!(vb_round2(1.11991), 1.12);
    assert_eq!(vb_round2(0.125), 0.12);
    assert_eq!(vb_round2(0.375), 0.38);
}
