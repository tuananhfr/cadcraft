//! UCSICON, MIRRTEXT and the AutoCAD plug-in loaders (góp ý UbotCAD 10/11).

use cadcraft_engine::Session;
use serde_json::json;

fn ucsicon(s: &mut Session) -> i64 {
    s.execute("getvar", &json!({ "name": "UCSICON" })).unwrap()["value"].as_i64().unwrap()
}

#[test]
fn ucsicon_typed_options_switch_the_icon_and_its_place() {
    let mut s = Session::new();
    assert_eq!(ucsicon(&mut s), 1, "shown, in the corner");
    for (typed, want) in [("OFF", 0), ("ON", 1), ("OR", 3), ("N", 1), ("off", 0)] {
        s.cmdline("ucsicon").unwrap();
        s.cmdline(typed).unwrap();
        assert!(!s.prompting(), "{typed} ends the command");
        assert_eq!(ucsicon(&mut s), want, "{typed}");
    }
    assert!(s.execute("ucsicon", &json!({ "option": "sideways" })).is_err());
}

#[test]
fn mirrtext_is_a_variable_that_keeps_text_readable() {
    let mut s = Session::new();
    s.cmdline("mirrtext").unwrap();
    assert!(s.prompting(), "typed MIRRTEXT asks for its value");
    s.cmdline("").unwrap();
    assert!(s.execute("setvar", &json!({ "name": "MIRRTEXT", "value": 0 })).is_ok());
    let err = s.execute("setvar", &json!({ "name": "MIRRTEXT", "value": 1 })).unwrap_err().to_string();
    assert!(err.contains("MIRRTEXT"), "{err}");
}

#[test]
fn autocad_plugin_loaders_say_why_they_do_not_load() {
    let mut s = Session::new();
    for (cmd, word) in [("netload", ".NET"), ("vbaload", "TUB.lsp"), ("arx", "ObjectARX")] {
        let err = s.execute(cmd, &json!({"path": "C:/plugins/Other.dll"})).unwrap_err().to_string();
        assert!(err.contains(word), "{cmd}: {err}");
    }
}
