//! A space ends an input and an empty input is Enter, in scripts and on the command line alike.

use cadcraft_engine::Session;
use cadcraft_engine::doc::{EntityKind, Space};

fn kinds(s: &Session) -> Vec<EntityKind> {
    s.doc().ok().and_then(|d| d.space(&Space::Model)).map(|st| st.iter().map(|e| e.kind.clone()).collect()).unwrap_or_default()
}

fn moved_line(s: &Session) -> bool {
    matches!(kinds(s).as_slice(), [EntityKind::Line(l)] if l.a.x == 5.0 && l.a.y == 5.0)
}

fn text_value(s: &Session) -> Option<String> {
    kinds(s).iter().find_map(|k| match k {
        EntityKind::Text(t) => Some(t.value.clone()),
        _ => None,
    })
}

#[test]
fn trailing_and_double_spaces_are_enter() {
    // Script: the space at the end of `ERASE L ` ends the selection.
    let mut s = Session::new();
    s.script("LINE 0,0 5,5\n\nERASE L \n").unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    assert!(kinds(&s).is_empty());

    // Command line: the same trailing space, and a double space ending the selection mid-line.
    let mut s = Session::new();
    s.cmdline("LINE 0,0 5,5").unwrap();
    s.cmdline("").unwrap();
    s.cmdline("ERASE L ").unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    assert!(kinds(&s).is_empty());
    let mut s = Session::new();
    s.cmdline("LINE 0,0 5,5").unwrap();
    s.cmdline("").unwrap();
    s.cmdline("MOVE L  0,0 5,5").unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    assert!(moved_line(&s), "{:?}", kinds(&s));
    // The script path reads it the same way.
    let mut s = Session::new();
    s.script("LINE 0,0 5,5\n\nMOVE L  0,0 5,5\n").unwrap();
    assert!(moved_line(&s), "{:?}", kinds(&s));

    // Free text keeps its spaces: in a script line, and typed at the TEXT prompt.
    let mut s = Session::new();
    s.script("TEXT 0,0 2.5 0 Hello  big world\n").unwrap();
    assert_eq!(text_value(&s).as_deref(), Some("Hello  big world"));
    let mut s = Session::new();
    s.cmdline("TEXT 0,0 2.5 0").unwrap();
    s.cmdline("Hello big world ").unwrap();
    assert_eq!(text_value(&s).as_deref(), Some("Hello big world"));
}

#[test]
fn leading_blanks_before_a_command_name_are_not_enter() {
    // `" LINE ..."` at `Command:` starts LINE; it doesn't repeat the last command first.
    let mut s = Session::new();
    s.cmdline("  LINE 0,0 5,5").unwrap();
    s.cmdline("").unwrap();
    s.cmdline(" ERASE").unwrap();
    assert!(s.running.is_some(), "ERASE is waiting for objects");
    s.cmdline("L").unwrap();
    s.cmdline("").unwrap();
    assert!(kinds(&s).is_empty());
}

/// UbotCAD Master V3, V3-IN-01/02/07: MIRROR's "Erase source objects? [Yes/No] <No>" is a choice,
/// not free text: a space after `Y` confirms it (as in AutoCAD), Enter or a lone space takes the
/// default, and UNDO restores the source.
#[test]
fn a_space_confirms_mirrors_yes_no() {
    let line_at = |s: &Session| -> Vec<(f64, f64)> {
        kinds(s)
            .iter()
            .filter_map(|k| match k {
                EntityKind::Line(l) => Some((l.a.x, l.b.x)),
                _ => None,
            })
            .collect()
    };
    // Typed as one line: `Y` and its space answer the question.
    let mut s = Session::new();
    s.cmdline("LINE 1,0 2,0").unwrap();
    s.cmdline("").unwrap();
    s.cmdline("MIRROR L  0,0 0,1 Y ").unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    assert_eq!(line_at(&s), vec![(-1.0, -2.0)], "source erased, mirror kept");
    // UNDO brings the source back and takes the mirror away (V3-IN-07).
    s.cmdline("U").unwrap();
    assert_eq!(line_at(&s), vec![(1.0, 2.0)]);

    // At the question itself: `Y ` (what the command line sends when Space ends the answer).
    let mut s = Session::new();
    s.cmdline("LINE 1,0 2,0").unwrap();
    s.cmdline("").unwrap();
    s.cmdline("MIRROR L  0,0 0,1").unwrap();
    assert!(s.current_prompt().is_some_and(|p| p.is_choice() && !p.takes_spaces()), "{}", s.prompt_text());
    s.cmdline("Y ").unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    assert_eq!(line_at(&s), vec![(-1.0, -2.0)]);

    // A lone space is the default, No: the source stays (V3-IN-02).
    let mut s = Session::new();
    s.cmdline("LINE 1,0 2,0").unwrap();
    s.cmdline("").unwrap();
    s.cmdline("MIRROR L  0,0 0,1 ").unwrap();
    assert!(s.running.is_none(), "{}", s.prompt_text());
    let mut got = line_at(&s);
    got.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(got, vec![(-1.0, -2.0), (1.0, 2.0)]);

    // The same in a script.
    let mut s = Session::new();
    s.script("LINE 1,0 2,0\n\nMIRROR L  0,0 0,1 Y\n").unwrap();
    assert_eq!(line_at(&s), vec![(-1.0, -2.0)]);
}

/// V3-IN-03: free text keeps its spaces — a name prompt that offers `?` (a plot device such as
/// "Microsoft Print to PDF", a block name) is not a choice.
#[test]
fn name_prompts_keep_their_spaces() {
    use cadcraft_engine::prompt::{Accept, Prompt};
    let name = Prompt::new("Enter an output device name", Accept::TEXT).kw(&["?"]);
    assert!(name.takes_spaces() && !name.is_choice());
    let yes_no = Prompt::new("Plot upside down?", Accept::TEXT).kw(&["Yes", "No"]).default("No");
    assert!(yes_no.is_choice() && !yes_no.takes_spaces());
    let free = Prompt::new("Enter text", Accept::TEXT);
    assert!(free.takes_spaces());
    let point = Prompt::new("Specify first point", Accept::POINT).kw(&["Undo"]);
    assert!(!point.takes_spaces());
}
