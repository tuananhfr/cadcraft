//! The `raw` op: one engine command, run through `Session::execute` like any programmatic call,
//! so the caller's origin (pi-core, MCP) refuses the same commands it refuses outside a batch.

use cadcraft_doc::{Handle, Space};
use serde_json::{Map, Value};

use super::invalid;
use super::ops::Raw;
use crate::cmd::{find_command, resolve_alias};
use crate::{Result, Session};

/// Commands that would undo or redo the batch's own steps, or nest another batch.
const REFUSED: &[&str] = &["arch.apply", "undo", "u", "redo", "mredo"];

/// Run the command; returns the objects it created in model space and the current space.
pub(super) fn run(s: &mut Session, raw: &Raw) -> Result<Vec<Handle>> {
    let id = resolve_alias(raw.command.trim());
    let Some(spec) = find_command(&id) else {
        // Not phrased as "unknown command": callers read that as `arch.apply` itself missing.
        return Err(invalid(format!("`{}` is not an engine command", raw.command)));
    };
    if REFUSED.contains(&spec.id) {
        return Err(invalid(format!("`{}` cannot run inside a batch", spec.id)));
    }
    let params = raw.params.clone().unwrap_or_else(|| Value::Object(Map::new()));
    let seed = s.doc()?.handseed;
    s.execute(spec.id, &params)?;
    let space = s.space();
    let d = s.doc()?;
    let mut created: Vec<Handle> = d.model.iter().map(|e| e.handle).filter(|h| h.0 >= seed).collect();
    if let Space::Paper(_) = space {
        created.extend(d.space(&space).into_iter().flat_map(|st| st.iter()).map(|e| e.handle).filter(|h| h.0 >= seed));
    }
    Ok(created)
}
