//! LAYOUT Template / Insert ▸ Layout ▸ Layout from Template: layouts copied from another drawing
//! or template (DWT, DWG, DXF) with their viewports, title blocks and page setups. The layers,
//! linetypes, styles and blocks they use come along when this drawing doesn't have them; a
//! name this drawing already has keeps its own definition, as with PASTECLIP.

use cadcraft_doc::{EntityStore, Layout};
use serde_json::{Value, json};

use super::super::file::{base64_decode, read_data};
use super::super::{bad, str_param};
use crate::{Result, Session};

const CMD: &str = "layout.import";
/// Largest file read, as for OPEN.
const MAX_FILE: usize = 512 << 20;
/// Most layouts one import adds.
const MAX_LAYOUTS: usize = 255;

fn file_name(path: &str) -> String {
    std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Template.dwt".into())
}

/// The file's bytes and name, from `data` (base64, with `name`) or `path`.
fn file(p: &Value) -> Result<(Vec<u8>, String)> {
    if let Some(data) = str_param(p, "data") {
        if data.len() > MAX_FILE / 3 * 4 + 4 {
            return Err(bad(CMD, "the file is too large"));
        }
        let bytes = base64_decode(data).ok_or_else(|| bad(CMD, "`data` is not base64"))?;
        return Ok((bytes, str_param(p, "name").map(file_name).unwrap_or_else(|| "Template.dwt".into())));
    }
    let Some(_path) = str_param(p, "path") else { return Err(bad(CMD, "`path` or `data` is required")) };
    crate::remote::check_path_read(CMD)?;
    #[cfg(not(target_arch = "wasm32"))]
    {
        let meta = std::fs::metadata(_path).map_err(|e| bad(CMD, format!("{_path}: {e}")))?;
        if meta.len() > MAX_FILE as u64 {
            return Err(bad(CMD, format!("{_path}: the file is too large")));
        }
        Ok((std::fs::read(_path).map_err(|e| bad(CMD, format!("{_path}: {e}")))?, file_name(_path)))
    }
    #[cfg(target_arch = "wasm32")]
    Err(bad(CMD, "files can't be read here: pass `data`"))
}

pub(super) fn run_import(s: &mut Session, p: &Value) -> Result<Value> {
    let (bytes, name) = file(p)?;
    let src = read_data(&bytes, &name).map_err(|e| bad(CMD, e))?.drawing;
    let wanted: Option<Vec<String>> =
        p.get("layouts").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect());
    let mut layouts: Vec<&Layout> =
        src.layouts.iter().filter(|l| wanted.as_ref().is_none_or(|w| w.iter().any(|n| n.trim().eq_ignore_ascii_case(&l.name)))).collect();
    layouts.sort_by_key(|l| l.tab_order);
    layouts.truncate(MAX_LAYOUTS);
    if layouts.is_empty() {
        return Err(bad(CMD, if wanted.is_some() { format!("{name} has no such layout") } else { format!("{name} has no layouts") }));
    }
    let d = s.doc_mut()?;
    let mut imported = Vec::new();
    for l in layouts {
        let ents: Vec<cadcraft_doc::Entity> = l.entities.iter().map(|e| cadcraft_doc::Entity::clone(e)).collect();
        let adopted = super::super::clipboard::transplant(d, &src, &ents);
        let to = if d.layout(&l.name).is_none() {
            l.name.clone()
        } else {
            (2..=10_000).map(|i| format!("{} ({i})", l.name)).find(|n| d.layout(n).is_none()).ok_or_else(|| bad(CMD, "no free layout name"))?
        };
        // The page setup's plot style table comes along when it is one of the file's own.
        let table = &l.page.plot_style_table;
        if let Some(t) = src.plot_style_tables.iter().find(|t| t.name.eq_ignore_ascii_case(table))
            && !d.plot_style_tables.iter().any(|o| o.name.eq_ignore_ascii_case(table))
        {
            d.plot_style_tables.push(t.clone());
        }
        let order = d.layouts.iter().map(|l| l.tab_order).max().unwrap_or(0).saturating_add(1);
        let mut store = EntityStore::new();
        for e in adopted {
            store.push(e);
        }
        d.layouts.push(Layout { name: to.clone(), tab_order: order, page: l.page.clone(), entities: store, view: l.view });
        imported.push(to);
    }
    s.echo(format!("Layouts added from {name}: {}", imported.join(", ")));
    Ok(json!({ "imported": imported }))
}
