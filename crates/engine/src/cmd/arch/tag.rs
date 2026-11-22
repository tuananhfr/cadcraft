//! The `PICORE_ARCH` xdata that marks every object `arch.apply` draws, so joins, cuts, room picks
//! and checks only ever touch objects the batch commands made, and pi-core finds its work again.

use std::collections::BTreeSet;

use cadcraft_doc::{Common, Drawing, RawTag};
use serde_json::{Map, Value};

use super::invalid;
use crate::Result;

pub(crate) const APP: &str = "PICORE_ARCH";

/// The field `adopt` sets (`true`) on what it redraws of the user's: it stays theirs for the
/// erase guard, even within the turn that adopted it.
pub(crate) const ADOPTED: &str = "adopted";

/// The field `adopt` sets (`false`) on a wall it takes back: it is left unfilled unless a batch
/// gives `wall_fill`.
pub(crate) const FILL: &str = "fill";

/// A DXF string holds 255 bytes; pieces stay under that on a character boundary.
const PIECE: usize = 250;

/// Longest id a caller may give an object.
const MAX_ID: usize = 100;

const APP_NAME: i32 = 1001;
const STRING: i32 = 1000;

/// Tag `common` as an arch object of `kind`, replacing any earlier tag and keeping other
/// applications' xdata. The fields of `data` (an object) are stored next to `kind`.
pub(crate) fn tag(common: &mut Common, kind: &str, data: &Value) {
    let mut fields = Map::new();
    fields.insert("kind".into(), Value::String(kind.into()));
    if let Value::Object(m) = data {
        fields.extend(m.iter().filter(|(k, _)| k.as_str() != "kind").map(|(k, v)| (k.clone(), v.clone())));
    }
    let text = Value::Object(fields).to_string();
    untag(&mut common.xdata);
    common.xdata.push(RawTag { code: APP_NAME, value: APP.into() });
    common.xdata.extend(pieces(&text).into_iter().map(|p| RawTag { code: STRING, value: p.into() }));
}

/// The kind and other fields of an arch tag; `None` without one or when it does not parse.
pub(crate) fn read_tag(common: &Common) -> Option<(String, Value)> {
    let start = common.xdata.iter().position(|t| t.code == APP_NAME && t.value.eq_ignore_ascii_case(APP))?;
    let text: String =
        common.xdata.iter().skip(start + 1).take_while(|t| t.code != APP_NAME).filter(|t| t.code == STRING).map(|t| t.value.as_str()).collect();
    let Value::Object(mut fields) = serde_json::from_str::<Value>(&text).ok()? else { return None };
    let Some(Value::String(kind)) = fields.remove("kind") else { return None };
    Some((kind, Value::Object(fields)))
}

/// Set `key` in the arch tag of `common`; an object without one stays untagged.
pub(crate) fn set_field(common: &mut Common, key: &str, value: Value) {
    let Some((kind, mut data)) = read_tag(common) else { return };
    if let Value::Object(fields) = &mut data {
        fields.insert(key.into(), value);
    }
    tag(common, &kind, &data);
}

/// Whether `common`'s arch tag says `adopt` made it of the user's objects.
pub(crate) fn is_adopted(common: &Common) -> bool {
    has_tag(common) && read_tag(common).is_some_and(|(_, data)| data.get(ADOPTED) == Some(&Value::Bool(true)))
}

/// Whether `common` carries arch xdata, judged by the application name alone.
pub(crate) fn has_tag(common: &Common) -> bool {
    common.xdata.iter().any(|t| t.code == APP_NAME && t.value.eq_ignore_ascii_case(APP))
}

/// The ids of the model-space objects tagged as `kind`.
pub(crate) fn ids(doc: &Drawing, kind: &str) -> BTreeSet<String> {
    doc.model
        .iter()
        .filter_map(|e| read_tag(&e.common))
        .filter(|(k, _)| k == kind)
        .filter_map(|(_, data)| data.get("id")?.as_str().map(str::to_string))
        .collect()
}

/// The creation number of a tagged object. A v1 tag has no `seq`: the number its id ends in
/// stands in, else 0.
pub(crate) fn seq_of(tag: &Value) -> u64 {
    if let Some(seq) = tag.get("seq").and_then(Value::as_u64) {
        return seq;
    }
    let id = tag.get("id").and_then(Value::as_str).unwrap_or_default();
    id.rsplit(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse().ok()).unwrap_or(0)
}

/// The creation number for the next object: one past the highest in the drawing.
pub(crate) fn next_seq(doc: &Drawing) -> u64 {
    doc.model.iter().filter_map(|e| read_tag(&e.common)).map(|(_, data)| seq_of(&data)).max().unwrap_or(0).saturating_add(1)
}

/// The caller's id for a new object of `kind`, refused when another one has it; without one,
/// the first free `<prefix><n>`.
pub(crate) fn new_id(given: Option<&str>, prefix: &str, taken: &BTreeSet<String>, kind: &str) -> Result<String> {
    let Some(id) = given else {
        return (1..=taken.len() + 1).map(|n| format!("{prefix}{n}")).find(|id| !taken.contains(id)).ok_or_else(|| invalid("no free id"));
    };
    if id.trim().is_empty() || id.chars().count() > MAX_ID || id.chars().any(char::is_control) {
        return Err(invalid(format!("`id` must be 1 to {MAX_ID} characters on one line")));
    }
    if taken.contains(id) {
        return Err(invalid(format!("a {kind} with id `{id}` is already in the drawing")));
    }
    Ok(id.to_string())
}

/// Take the arch tag off, keeping other applications' xdata.
pub(crate) fn untag(xdata: &mut Vec<RawTag>) {
    let Some(start) = xdata.iter().position(|t| t.code == APP_NAME && t.value.eq_ignore_ascii_case(APP)) else { return };
    let end = xdata.iter().skip(start + 1).position(|t| t.code == APP_NAME).map_or(xdata.len(), |n| start + 1 + n);
    xdata.drain(start..end);
}

fn pieces(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let cut = (1..=rest.len().min(PIECE)).rev().find(|&i| rest.is_char_boundary(i)).unwrap_or(rest.len());
        let (piece, tail) = rest.split_at(cut);
        out.push(piece);
        rest = tail;
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn long_tags_split_into_pieces_on_character_boundaries_and_read_back() {
        let mut c =
            Common { xdata: vec![RawTag { code: 1001, value: "OTHER".into() }, RawTag { code: 1000, value: "keep".into() }], ..Common::default() };
        let data = json!({"id": "w1", "name": "Phòng ngủ ".repeat(60)});
        tag(&mut c, "room", &data);
        let ours: Vec<&RawTag> = c.xdata.iter().skip(3).collect();
        assert!(ours.len() > 2 && ours.iter().all(|t| t.code == 1000 && t.value.len() <= 250));
        assert_eq!(&c.xdata[..2], &[RawTag { code: 1001, value: "OTHER".into() }, RawTag { code: 1000, value: "keep".into() }]);
        assert_eq!(read_tag(&c), Some(("room".to_string(), data)));
        tag(&mut c, "wall", &json!({"id": "w2"}));
        assert_eq!(c.xdata.iter().filter(|t| t.code == 1001 && t.value == APP).count(), 1);
        assert_eq!(read_tag(&c), Some(("wall".to_string(), json!({"id": "w2"}))));
    }

    #[test]
    fn other_apps_and_malformed_tags_read_as_none() {
        let mut c = Common {
            xdata: vec![RawTag { code: 1001, value: "OTHER".into() }, RawTag { code: 1000, value: r#"{"kind":"wall"}"#.into() }],
            ..Common::default()
        };
        assert_eq!(read_tag(&c), None);
        c.xdata = vec![RawTag { code: 1001, value: APP.into() }, RawTag { code: 1000, value: r#"{"kind":"wall""#.into() }];
        assert_eq!(read_tag(&c), None);
        c.xdata = vec![RawTag { code: 1001, value: APP.into() }, RawTag { code: 1000, value: r#"{"id":"w1"}"#.into() }];
        assert_eq!(read_tag(&c), None);
    }
}
