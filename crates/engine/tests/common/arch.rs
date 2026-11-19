//! Helpers shared by the `arch.apply` tests.

use cadcraft_engine::Session;
use cadcraft_engine::doc::{Handle, RawTag};
use serde_json::{Value, json};

/// Runs `arch.apply` and returns its result. `ops` is the op list, or the whole parameter object
/// (`{ops, layers}`).
pub fn apply(s: &mut Session, ops: Value) -> Value {
    let params = if ops.is_array() { json!({ "ops": ops }) } else { ops };
    s.execute("arch.apply", &params).unwrap_or_else(|e| panic!("arch.apply failed: {e}"))
}

/// Model-space entities whose `PICORE_ARCH` tag has this `kind`.
pub fn tagged(s: &Session, kind: &str) -> Vec<Handle> {
    let d = s.doc().unwrap();
    d.model.iter().filter(|e| tag_kind(&e.common.xdata).as_deref() == Some(kind)).map(|e| e.handle).collect()
}

/// The whole `PICORE_ARCH` tag of an entity, `kind` included.
pub fn tag_of(s: &Session, h: Handle) -> Option<Value> {
    tag_json(&s.doc().unwrap().entity(h)?.common.xdata)
}

fn tag_kind(xdata: &[RawTag]) -> Option<String> {
    tag_json(xdata)?.get("kind")?.as_str().map(str::to_string)
}

pub fn tag_json(xdata: &[RawTag]) -> Option<Value> {
    let at = xdata.iter().position(|t| t.code == 1001 && t.value == "PICORE_ARCH")?;
    let text: String = xdata[at + 1..].iter().take_while(|t| t.code != 1001).filter(|t| t.code == 1000).map(|t| t.value.as_str()).collect();
    serde_json::from_str::<Value>(&text).ok()
}
