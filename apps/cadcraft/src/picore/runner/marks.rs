//! `ai.mark`: the places pi-core's `cad_mark` shows the user ([`AiMark`]), checked before they
//! reach the turn's card and the canvas. It is the app's own command, not the engine's, so the
//! drawing and its undo history stay as they are. An independent check's marks are its own
//! ([`CadApp::ai_checks`]), not a turn's.

use cadcraft_engine::doc::{Drawing, Handle};
use cadcraft_engine::geom::Vec2;
use cadcraft_ui_egui::{AiCheckMarks, AiMark, AiMarkShape, CadApp};
use serde_json::Value;

pub const COMMAND: &str = "ai.mark";
const MAX_MARKS: usize = 20;
const MAX_LABEL_CHARS: usize = 80;
const MAX_HANDLES: usize = 50;
const SHAPES: [&str; 3] = ["at", "window", "handles"];

/// `{"marks": [{"label", "at" | "window" | "handles"}]}`: 1–20 marks, each with a label of 1–80
/// characters and exactly one shape.
pub fn parse_marks(params: &Value) -> Result<Vec<AiMark>, String> {
    let marks = params
        .get("marks")
        .and_then(Value::as_array)
        .filter(|marks| (1..=MAX_MARKS).contains(&marks.len()))
        .ok_or_else(|| format!("`marks` must list 1 to {MAX_MARKS} marks."))?;
    marks.iter().enumerate().map(|(i, mark)| parse_mark(mark).map_err(|error| format!("mark {}: {error}", i + 1))).collect()
}

fn parse_mark(mark: &Value) -> Result<AiMark, String> {
    let label = mark
        .get("label")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|label| (1..=MAX_LABEL_CHARS).contains(&label.chars().count()))
        .ok_or_else(|| format!("`label` must have 1 to {MAX_LABEL_CHARS} characters."))?;
    let given: Vec<&str> = SHAPES.into_iter().filter(|key| mark.get(key).is_some()).collect();
    let [key] = given[..] else { return Err("give exactly one of `at`, `window`, `handles`.".into()) };
    let value = &mark[key];
    let shape = match key {
        "at" => AiMarkShape::At(point(value).ok_or("`at` must be [x, y].")?),
        "window" => {
            let corners = value.as_array().filter(|corners| corners.len() == 2).and_then(|corners| Some((point(&corners[0])?, point(&corners[1])?)));
            let (a, b) = corners.ok_or("`window` must be [[x, y], [x, y]].")?;
            AiMarkShape::Window(a, b)
        }
        _ => AiMarkShape::Handles(handles(value)?),
    };
    Ok(AiMark { label: label.to_owned(), shape })
}

fn point(value: &Value) -> Option<Vec2> {
    let [x, y] = value.as_array()?.as_slice() else { return None };
    let p = Vec2::new(x.as_f64()?, y.as_f64()?);
    p.is_finite().then_some(p)
}

fn handles(value: &Value) -> Result<Vec<Handle>, String> {
    let texts = value
        .as_array()
        .filter(|list| (1..=MAX_HANDLES).contains(&list.len()))
        .and_then(|list| list.iter().map(Value::as_str).collect::<Option<Vec<_>>>())
        .ok_or_else(|| format!("`handles` must list 1 to {MAX_HANDLES} handles."))?;
    texts.into_iter().map(|text| Handle::parse_hex(text).ok_or_else(|| format!("`{text}` is not a handle."))).collect()
}

/// `ai.mark` of the check `check` on tab `uid`: the same check adds to its marks there, another
/// one replaces them.
pub fn add_check_marks(app: &mut CadApp, uid: u64, check: &str, marks: Vec<AiMark>) {
    match app.ai_checks.get_mut(&uid) {
        Some(held) if held.check == check => held.marks.extend(marks),
        _ => {
            app.ai_checks.insert(uid, AiCheckMarks { check: check.to_owned(), marks });
        }
    }
}

/// Every marked object must be in the tab's model space, the only space marks are drawn in.
pub fn check_handles(marks: &[AiMark], doc: &Drawing) -> Result<(), String> {
    for (i, mark) in marks.iter().enumerate() {
        let AiMarkShape::Handles(handles) = &mark.shape else { continue };
        if let Some(missing) = handles.iter().find(|h| !doc.model.contains(**h)) {
            return Err(format!("mark {}: no object `{}` in model space.", i + 1, missing.hex()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn parses_the_three_shapes() {
        let params = json!({"marks": [
            {"label": " Chỗ hở tường trục B ", "at": [1.5, -2]},
            {"label": "Cửa D3", "window": [[0, 0], [100, 50]]},
            {"label": "Cột", "handles": ["2F1", "a"]},
        ]});
        assert_eq!(
            parse_marks(&params).unwrap(),
            vec![
                AiMark { label: "Chỗ hở tường trục B".into(), shape: AiMarkShape::At(Vec2::new(1.5, -2.0)) },
                AiMark { label: "Cửa D3".into(), shape: AiMarkShape::Window(Vec2::new(0.0, 0.0), Vec2::new(100.0, 50.0)) },
                AiMark { label: "Cột".into(), shape: AiMarkShape::Handles(vec![Handle(0x2F1), Handle(0xA)]) },
            ]
        );
    }

    #[test]
    fn refuses_two_shapes_in_one_mark() {
        let params = json!({"marks": [{"label": "A", "at": [0, 0]}, {"label": "B", "at": [0, 0], "handles": ["1"]}]});
        let error = parse_marks(&params).unwrap_err();
        assert!(error.starts_with("mark 2:") && error.contains("exactly one"), "{error}");
        let none = json!({"marks": [{"label": "A"}]});
        assert!(parse_marks(&none).unwrap_err().contains("exactly one"));
    }

    #[test]
    fn refuses_21_marks() {
        let mark = json!({"label": "A", "at": [0, 0]});
        assert_eq!(parse_marks(&json!({"marks": vec![mark.clone(); 20]})).unwrap().len(), 20);
        assert_eq!(parse_marks(&json!({"marks": vec![mark; 21]})).unwrap_err(), "`marks` must list 1 to 20 marks.");
        assert!(parse_marks(&json!({"marks": []})).is_err());
    }

    #[test]
    fn refuses_an_empty_label() {
        for label in [json!(""), json!("   "), json!("x".repeat(81)), Value::Null] {
            let error = parse_marks(&json!({"marks": [{"label": label, "at": [0, 0]}]})).unwrap_err();
            assert!(error.contains("`label`"), "{error}");
        }
        assert!(parse_marks(&json!({"marks": [{"label": "ữ".repeat(80), "at": [0, 0]}]})).is_ok(), "80 characters, not bytes");
    }

    #[test]
    fn refuses_bad_shapes() {
        let cases = [
            (json!({"at": [0]}), "`at`"),
            (json!({"window": [[0, 0]]}), "`window`"),
            (json!({"handles": []}), "`handles`"),
            (json!({"handles": vec!["1"; 51]}), "`handles`"),
            (json!({"handles": ["xyz"]}), "`xyz` is not a handle"),
        ];
        for (shape, expected) in cases {
            let mut mark = shape.clone();
            mark["label"] = json!("A");
            let error = parse_marks(&json!({"marks": [mark]})).unwrap_err();
            assert!(error.contains(expected), "{shape}: {error}");
        }
    }
}
