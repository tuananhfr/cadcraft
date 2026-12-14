//! The clipboard every open drawing shares (COPYCLIP, CUTCLIP, COPYBASE; PASTECLIP, PASTEORIG,
//! PASTEBLOCK).
//!
//! Like AutoCAD's, it holds the copied objects together with what they refer to in their drawing:
//! layers, linetypes, text, dimension, multileader and table styles, and the blocks they reference
//! (nested ones too). Pasting adds the ones the target drawing doesn't have; a name the target
//! already has keeps the target's definition, and a generated (anonymous `*…`) block whose name is
//! taken gets a fresh one. Pasted objects get new handles.
//!
//! The clipboard can also travel as DXF text ([`system_text`], [`load_system_text`]), so a front
//! end can put it on the system clipboard and paste it into another CADCraft window. Cells copied
//! from a spreadsheet arrive as tab-separated text and become a TABLE ([`load_sheet_text`]).

pub mod docx_write;
pub mod rich;
pub mod sheet;
pub mod xlsx;
pub mod xlsx_write;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use cadcraft_doc::{Block, Drawing, Entity, EntityKind, HVal, Handle, entity_bounds};
use cadcraft_geom::{Mat3, Vec2};
use serde_json::json;

use super::{bad, has_doc};
use crate::{Result, Session};

/// More objects than this aren't mirrored to (or read from) the system clipboard.
const MAX_SYSTEM_OBJECTS: usize = 50_000;
/// Bounds the walk through nested block references.
const MAX_WALK: usize = 5_000_000;

/// Where the clipboard's objects came from, and the definitions they need.
#[derive(Clone, Debug)]
pub struct ClipSource {
    /// `DocState::uid` of the drawing they were copied from; `None` when they came from the system
    /// clipboard.
    pub uid: Option<u64>,
    /// The layers, linetypes, styles and blocks the objects reference (and the source's header).
    pub defs: Arc<Drawing>,
    /// Counts copies, so a front end mirrors each new clipboard to the system clipboard once.
    pub serial: u64,
    /// Made in the active drawing's units (a table from spreadsheet cells): pasted at scale 1.
    pub drawing_units: bool,
}

/// Put copies of `ents` from the active drawing on the clipboard, with `base` as base point.
pub(crate) fn copy(s: &mut Session, ents: Vec<Entity>, base: Vec2) -> Result<()> {
    let uid = s.state()?.uid;
    let defs = defs_for(s.doc()?, &ents);
    set(s, ents, base, defs, Some(uid));
    Ok(())
}

fn set(s: &mut Session, ents: Vec<Entity>, base: Vec2, defs: Drawing, uid: Option<u64>) {
    let serial = s.clipboard_source.as_ref().map_or(0, |c| c.serial).wrapping_add(1);
    s.clipboard = ents;
    s.clipboard_base = base;
    s.clipboard_source = Some(ClipSource { uid, defs: Arc::new(defs), serial, drawing_units: false });
}

/// Enabled check of PASTECLIP and PASTEBLOCK: something to paste.
pub(crate) fn has_clip(s: &Session) -> std::result::Result<(), String> {
    has_doc(s)?;
    if s.clipboard.is_empty() { Err("the clipboard is empty".into()) } else { Ok(()) }
}

/// Enabled check of PASTEORIG: as in AutoCAD, it pastes objects copied from another drawing.
pub(crate) fn can_paste_orig(s: &Session) -> std::result::Result<(), String> {
    has_clip(s)?;
    if from_active(s) {
        return Err("the clipboard holds objects from this drawing; Paste to Original Coordinates pastes into another drawing".into());
    }
    Ok(())
}

/// Whether the clipboard was copied from the active drawing.
pub fn from_active(s: &Session) -> bool {
    let active = s.state().ok().map(|st| st.uid);
    s.clipboard_source.as_ref().is_some_and(|c| c.uid.is_some() && c.uid == active)
}

/// Physical source/target unit conversion. Unitless cross-document data requires a
/// decision from the caller; copying within one document keeps its drawing units.
pub(crate) fn automatic_scale(s: &Session) -> Option<f64> {
    if from_active(s) {
        return Some(1.0);
    }
    let Some(source) = &s.clipboard_source else { return Some(1.0) };
    if source.drawing_units {
        return Some(1.0);
    }
    let from = cadcraft_render::paper::insunits_mm(source.defs.header.i64("INSUNITS", 0))?;
    let to = cadcraft_render::paper::insunits_mm(s.doc().ok()?.header.i64("INSUNITS", 0))?;
    let factor = from / to;
    (factor.is_finite() && (1e-12..=1e12).contains(&factor)).then_some(factor)
}

/// Paste the clipboard into the active drawing's current space, moved by `m`; selects and
/// returns the new objects.
pub(crate) fn paste(s: &mut Session, m: &Mat3) -> Result<Vec<Handle>> {
    validate_transform(s, m)?;
    let ents = s.clipboard.clone();
    let defs = s.clipboard_source.as_ref().map(|c| c.defs.clone());
    let space = s.space();
    let d = s.doc_mut()?;
    let renames = defs.as_ref().map(|x| merge(d, x)).unwrap_or_default();
    let mut out = Vec::new();
    for e in &ents {
        let mut e = adopt(d, e, &renames, defs.as_deref());
        scale_annotations(d, &mut e.kind, m.scale_factor());
        e.kind.transform(m);
        d.ensure_layer(&e.common.layer);
        out.push(e.handle);
        if let Some(st) = d.space_mut(&space) {
            st.push(e);
        }
    }
    s.set_selection(out.clone());
    Ok(out)
}

/// PASTEBLOCK: the clipboard becomes a new block (named `A$C…`, base point = the clipboard's), and
/// a reference to it is inserted at `at`. Returns the block reference.
pub(crate) fn paste_block(s: &mut Session, at: Vec2, scale: f64) -> Result<Handle> {
    let ents = s.clipboard.clone();
    if ents.is_empty() {
        return Err(bad("pasteblock", "the clipboard is empty"));
    }
    let defs = s.clipboard_source.as_ref().map(|c| c.defs.clone());
    let base = s.clipboard_base;
    let matrix = Mat3::translate(at).then_before(Mat3::scale(scale, scale)).then_before(Mat3::translate(-base));
    validate_transform(s, &matrix)?;
    let d = s.doc_mut()?;
    let renames = defs.as_ref().map(|x| merge(d, x)).unwrap_or_default();
    let seed = d.handseed;
    let name = (0..1_000_000u64)
        .map(|i| format!("A$C{:08X}", seed.wrapping_add(i) & 0xFFFF_FFFF))
        .find(|n| d.block(n).is_none())
        .ok_or_else(|| bad("pasteblock", "no free block name"))?;
    let mut b = Block::new(&name);
    b.base = base.to3(0.0);
    for e in &ents {
        let e = adopt(d, e, &renames, defs.as_deref());
        d.ensure_layer(&e.common.layer);
        b.entities.push(e);
    }
    d.blocks.insert(name.clone(), Arc::new(b));
    let h = super::blocks::insert(s, &name, at, scale, 0.0, &serde_json::Map::new())?;
    s.set_selection(vec![h]);
    Ok(h)
}

/// The clipboard as DXF text (base point in `$INSBASE`), for the system clipboard. `None` when
/// it is empty, very large, or this build has no DXF writer.
pub fn system_text(s: &Session) -> Option<String> {
    if s.clipboard.is_empty() || s.clipboard.len() > MAX_SYSTEM_OBJECTS {
        return None;
    }
    let hooks = super::file::io()?;
    let mut d = Drawing::new_imperial();
    let renames = match &s.clipboard_source {
        Some(c) => {
            d.header = c.defs.header.clone();
            merge(&mut d, &c.defs)
        }
        None => CopiedDefs::default(),
    };
    d.header.set("INSBASE", HVal::Point(s.clipboard_base.to3(0.0)));
    for e in &s.clipboard {
        let e = adopt(&mut d, e, &renames, s.clipboard_source.as_ref().map(|c| &*c.defs));
        d.ensure_layer(&e.common.layer);
        d.model.push(e);
    }
    let bytes = (hooks.write)(&d, "clipboard.dxf").ok()?;
    String::from_utf8(bytes).ok()
}

/// Make DXF text (from the system clipboard) the clipboard: its model space objects with what
/// they reference, the base point from `$INSBASE`. `false` (clipboard unchanged) when the text
/// isn't a DXF drawing with objects.
pub fn load_system_text(s: &mut Session, text: &str) -> bool {
    let mut lines = text.lines().map(str::trim);
    if lines.next() != Some("0") || lines.next() != Some("SECTION") || text.len() > 256 << 20 {
        return false;
    }
    let Some(hooks) = super::file::io() else { return false };
    let Ok(src) = (hooks.read)(text.as_bytes(), "clipboard.dxf") else { return false };
    if src.model.is_empty() || src.model.len() > MAX_SYSTEM_OBJECTS {
        return false;
    }
    let ents: Vec<Entity> = src.model.iter().map(|e| (**e).clone()).collect();
    let base = src.header.point("INSBASE").map(|p| p.xy()).filter(|p| p.is_finite()).unwrap_or(Vec2::ZERO);
    let defs = defs_for(&src, &ents);
    set(s, ents, base, defs, None);
    true
}

/// Spreadsheet cells on the system clipboard (`text`, and `html` when the front end can read it)
/// become the clipboard, as the session's [`rich::PastePrefs`] say: a TABLE keeping the cells'
/// formatting, a block of lines, fills and texts (what any CAD shows the same), or a table of the
/// text alone in the current table style. Its base point is its top left corner, in the current
/// layer and colour. `false` (clipboard unchanged) when the text isn't spreadsheet cells or there
/// is no drawing.
pub fn load_sheet_text(s: &mut Session, text: &str, html: Option<&str>) -> bool {
    if !sheet::is_sheet(text, html) {
        return false;
    }
    let mut rt = rich::from_clipboard(text, html);
    if s.sheet_paste.paste_as == rich::PasteAs::Table {
        rt.spreadsheet_defaults();
    }
    if rt.rows() == 0 || rt.cols() == 0 {
        return false;
    }
    s.sheet_source = Some((text.to_string(), html.map(str::to_string)));
    prepare_sheet(s, rt, html.is_some(), None)
}

/// Rebuild the pending clipboard from a uniquely identified saved range, before
/// placement. The link and the geometry then share the same PASTECLIP undo step.
pub fn load_linked_range(s: &mut Session, path: String, mut source: xlsx::Opened) -> bool {
    if s.sheet_paste.paste_as != rich::PasteAs::Table
        || source.table.truncated
        || !source.missing_results.is_empty()
        || source.table.rows() == 0
        || source.table.cols() == 0
    {
        return false;
    }
    let link = cadcraft_doc::DataLink { path, sheet: Some(source.sheet), range: Some(source.range), start_row: 0, plain: false };
    source.table.spreadsheet_defaults();
    prepare_sheet(s, source.table, true, Some(link))
}

fn prepare_sheet(s: &mut Session, rt: rich::RichTable, has_html: bool, link: Option<cadcraft_doc::DataLink>) -> bool {
    let prefs = s.sheet_paste.clone();
    let Ok(d) = s.doc() else { return false };
    let base_style = super::table::current_style(s);
    let mut common = s.current_common();
    if let Some(rgb) = d.header.get("CECOLOR_RGB").and_then(|v| v.as_i64()) {
        common.color = cadcraft_color::Color::True(cadcraft_color::Rgb::from_u32(rgb as u32));
    }
    let opts = prefs.options(d, &base_style);
    let mut made = rich::to_table(&rt, &opts, &base_style, Vec2::ZERO);
    made.table.data_link = link;
    // The drawing the table is measured in: this one, with the new styles.
    let mut scratch = Drawing::new_metric();
    scratch.header = d.header.clone();
    scratch.text_styles = d.text_styles.clone();
    scratch.text_styles.extend(made.text_styles.iter().cloned());
    scratch.table_styles = vec![made.table_style.clone()];
    cadcraft_render::fit_row_heights(&scratch, &mut made.table);
    let (rows, cols) = (rt.rows(), rt.cols());
    let mode = prefs.paste_as;
    let mut e = Entity::new(Handle(0), EntityKind::Table(made.table.clone()));
    e.common = common.clone();
    let mut defs = defs_for(d, std::slice::from_ref(&e));
    let add_style = |defs: &mut Drawing, made: &rich::Made| {
        for ts in &made.text_styles {
            if !defs.text_styles.iter().any(|x| x.name.eq_ignore_ascii_case(&ts.name)) {
                defs.text_styles.push(ts.clone());
            }
        }
        if !defs.table_styles.iter().any(|x| x.name.eq_ignore_ascii_case(&made.table_style.name)) {
            defs.table_styles.push(made.table_style.clone());
        }
    };
    let ents = match mode {
        rich::PasteAs::Table | rich::PasteAs::Text => {
            if opts.keep_format {
                add_style(&mut defs, &made);
            }
            vec![e]
        }
        rich::PasteAs::Block => {
            let parts = rich::primitives(&scratch, &made.table, &common.layer);
            let name = rich::block_name(&parts);
            let mut b = Block::new(&name);
            b.description = format!("{} ({rows}×{cols})", rich::BLOCK_DESCRIPTION);
            // Handles of their own in the clipboard's definitions (pasting gives new ones): the
            // block's store keeps one object per handle.
            for (i, mut p) in parts.into_iter().enumerate() {
                p.handle = Handle(0x7F00_0000 + i as u64);
                b.entities.push(p);
            }
            for ts in &made.text_styles {
                if !defs.text_styles.iter().any(|x| x.name.eq_ignore_ascii_case(&ts.name)) {
                    defs.text_styles.push(ts.clone());
                }
            }
            defs.ensure_layer(&common.layer);
            defs.blocks.insert(name.clone(), Arc::new(b));
            let mut ins = Entity::new(
                Handle(0),
                EntityKind::Insert(cadcraft_doc::Insert {
                    clip: None,
                    block: name,
                    insert: cadcraft_geom::Vec3::ZERO,
                    scale: cadcraft_geom::Vec3::new(1.0, 1.0, 1.0),
                    rotation: 0.0,
                    attribs: Vec::new(),
                    cols: 1,
                    rows: 1,
                    col_spacing: 0.0,
                    row_spacing: 0.0,
                }),
            );
            ins.common = common;
            vec![ins]
        }
    };
    set(s, ents, Vec2::ZERO, defs, None);
    if let Some(c) = s.clipboard_source.as_mut() {
        c.drawing_units = true;
    }
    let source = rt.source.name();
    s.echo(match mode {
        rich::PasteAs::Table if opts.keep_format => {
            format!("Spreadsheet cells ({source}): table keeping its formatting, {rows} rows × {cols} columns.")
        }
        rich::PasteAs::Table | rich::PasteAs::Text => format!("Spreadsheet cells ({source}): table of the text, {rows} rows × {cols} columns."),
        rich::PasteAs::Block => format!("Spreadsheet cells ({source}): block of lines, fills and texts, {rows} rows × {cols} columns."),
    });
    if rt.truncated {
        let (max_rows, max_cols) = (sheet::MAX_ROWS, sheet::MAX_COLS);
        s.echo(format!("Only the first {max_rows} rows and {max_cols} columns are pasted."));
    }
    if rt.source == rich::Source::Text && !has_html && opts.keep_format {
        s.echo("The clipboard had no formatting (only text): the table uses the current table style.".to_string());
    }
    for n in made.notes.iter().take(8) {
        s.echo(n.clone());
    }
    s.sheet_last = Some(rich::PasteReport { source: rt.source.name().into(), rows, cols, notes: made.notes.clone(), mode });
    true
}

/// Keep spreadsheet cells from the system clipboard for PASTESPEC without making the clipboard
/// (the front end asks how to paste them first). `false` when they aren't spreadsheet cells.
pub fn stash_sheet_text(s: &mut Session, text: &str, html: Option<&str>) -> bool {
    if !sheet::is_sheet(text, html) {
        return false;
    }
    s.sheet_source = Some((text.to_string(), html.map(str::to_string)));
    true
}

/// PASTESPEC: how spreadsheet cells paste (`as`, `scale`), remembered as confirmed; the last
/// spreadsheet cells, if any, become the clipboard again that way for PASTECLIP.
pub(crate) fn run_pastespec(s: &mut Session, p: &serde_json::Value) -> Result<serde_json::Value> {
    let id = "pastespec";
    let mut prefs = s.sheet_paste.clone();
    if let Some(a) = p.get("as") {
        prefs.paste_as = serde_json::from_value(a.clone()).map_err(|_| bad(id, "as must be \"table\", \"block\" or \"text\""))?;
    }
    if let Some(sc) = p.get("scale") {
        prefs.scale = serde_json::from_value(sc.clone())
            .map_err(|_| bad(id, "scale must be {kind: \"tableStyle\"}, {kind: \"textHeight\", height} or {kind: \"paper\", scale}"))?;
        match prefs.scale {
            rich::PasteScale::TextHeight { height } if !(height.is_finite() && height > 0.0 && height < 1e9) => {
                return Err(bad(id, "the text height must be a positive number"));
            }
            rich::PasteScale::Paper { scale } if !(scale.is_finite() && scale > 0.0 && scale < 1e9) => {
                return Err(bad(id, "the drawing scale must be a positive number"));
            }
            _ => {}
        }
    }
    prefs.asked = true;
    s.sheet_paste = prefs.clone();
    let reloaded = match s.sheet_source.clone() {
        Some((text, html)) if s.doc().is_ok() => load_sheet_text(s, &text, html.as_deref()),
        _ => false,
    };
    Ok(json!({ "settings": prefs, "reloaded": reloaded }))
}

/// Upper-case names of the table records and blocks some objects use.
#[derive(Default)]
struct Used {
    layers: HashSet<String>,
    linetypes: HashSet<String>,
    text_styles: HashSet<String>,
    dim_styles: HashSet<String>,
    mleader_styles: HashSet<String>,
    table_styles: HashSet<String>,
    blocks: HashSet<String>,
}

fn up(n: &str) -> String {
    n.to_ascii_uppercase()
}

impl Used {
    /// Note what `e` uses; returns the blocks it references.
    fn note(&mut self, e: &Entity) -> Vec<String> {
        self.layers.insert(up(&e.common.layer));
        self.linetypes.insert(up(&e.common.linetype));
        let mut blocks = Vec::new();
        match &e.kind {
            EntityKind::Text(t) => {
                self.text_styles.insert(up(&t.style));
            }
            EntityKind::MText(t) => {
                self.text_styles.insert(up(&t.style));
            }
            EntityKind::AttDef(a) => {
                self.text_styles.insert(up(&a.text.style));
            }
            EntityKind::Insert(i) => {
                self.text_styles.extend(i.attribs.iter().map(|a| up(&a.text.style)));
                blocks.push(i.block.clone());
            }
            EntityKind::Dimension(dm) => {
                self.dim_styles.insert(up(&dm.style));
                blocks.extend(dm.block.clone());
            }
            EntityKind::Leader(l) => {
                self.dim_styles.insert(up(&l.style));
            }
            EntityKind::Tolerance(t) => {
                self.dim_styles.insert(up(&t.style));
            }
            EntityKind::MLeader(m) => {
                self.mleader_styles.insert(up(&m.style));
                self.text_styles.extend(m.text.iter().map(|t| up(&t.style)));
                if let Some(block) = &m.block {
                    self.text_styles.extend(block.attribs.iter().map(|a| up(&a.text.style)));
                }
                blocks.extend(m.block.as_ref().map(|b| b.block.clone()));
            }
            EntityKind::Table(t) => {
                self.table_styles.insert(up(&t.style));
            }
            _ => {}
        }
        blocks
    }
}

/// `ents` of drawing `src` made at home in `d`: the layers, linetypes, styles and blocks they use
/// added where `d` lacks them (a name `d` has keeps `d`'s definition), fresh handles, renamed
/// generated blocks. LAYOUT Template brings whole layouts in this way.
pub(crate) fn transplant(d: &mut Drawing, src: &Drawing, ents: &[Entity]) -> Vec<Entity> {
    let defs = defs_for(src, ents);
    let renames = merge(d, &defs);
    ents.iter()
        .map(|e| {
            let e = adopt(d, e, &renames, Some(&defs));
            d.ensure_layer(&e.common.layer);
            e
        })
        .collect()
}

/// The definitions `ents` need from `src`: the layers, linetypes, styles and blocks they (and the
/// blocks they reference, nested ones too) use, and `src`'s header.
fn defs_for(src: &Drawing, ents: &[Entity]) -> Drawing {
    let mut used = Used::default();
    let mut frontier: Vec<String> = ents.iter().flat_map(|e| used.note(e)).collect();
    frontier.extend(ents.iter().filter_map(|e| cadcraft_doc::dynblock::reference(src, e.handle).map(|r| r.definition)));
    let mut walked = 0usize;
    while let Some(name) = frontier.pop() {
        if !used.blocks.insert(up(&name)) {
            continue;
        }
        let Some(b) = src.block(&name) else { continue };
        for e in b.entities.iter() {
            walked += 1;
            if walked > MAX_WALK {
                break;
            }
            frontier.extend(used.note(e));
            frontier.extend(cadcraft_doc::dynblock::reference(src, e.handle).map(|r| r.definition));
        }
    }
    // Records referenced by other records.
    for l in src.layers.iter().filter(|l| used.layers.contains(&up(&l.name))) {
        used.linetypes.insert(up(&l.linetype));
    }
    for t in src.linetypes.iter().filter(|t| used.linetypes.contains(&up(&t.name))) {
        used.text_styles.extend(t.pattern.iter().filter_map(|p| p.style.as_deref()).map(up));
    }
    for ds in src.dim_styles.iter().filter(|t| used.dim_styles.contains(&up(&t.name))) {
        used.text_styles.insert(up(&ds.text_style));
    }
    for ms in src.mleader_styles.iter().filter(|t| used.mleader_styles.contains(&up(&t.name))) {
        used.text_styles.insert(up(&ms.text_style));
    }
    for ts in src.table_styles.iter().filter(|t| used.table_styles.contains(&up(&t.name))) {
        used.text_styles.insert(up("Standard"));
        used.text_styles.extend(ts.cell_styles.iter().map(|c| up(&c.text_style)));
    }
    fn pick<T: Clone>(all: &[T], used: &HashSet<String>, name: fn(&T) -> &str) -> Vec<T> {
        all.iter().filter(|t| used.contains(&up(name(t)))).cloned().collect()
    }
    let mut d = Drawing::new_imperial();
    d.header = src.header.clone();
    d.layers = pick(&src.layers, &used.layers, |l| &l.name);
    d.linetypes = pick(&src.linetypes, &used.linetypes, |l| &l.name);
    d.text_styles = pick(&src.text_styles, &used.text_styles, |t| &t.name);
    d.dim_styles = pick(&src.dim_styles, &used.dim_styles, |t| &t.name);
    d.mleader_styles = pick(&src.mleader_styles, &used.mleader_styles, |t| &t.name);
    d.table_styles = pick(&src.table_styles, &used.table_styles, |t| &t.name);
    d.blocks = src.blocks.iter().filter(|(k, _)| used.blocks.contains(&up(k))).map(|(k, b)| (k.clone(), b.clone())).collect();
    d.layouts.clear();
    // Dynamic blocks' parameters and actions (kept data, shared: copied blocks pick theirs out).
    d.foreign = src.foreign.clone();
    // The pixels of the images copied (also inside the blocks).
    let images = ents.iter().chain(d.blocks.values().flat_map(|b| b.entities.iter().map(|e| &**e)));
    for e in images {
        if let EntityKind::Image(i) = &e.kind
            && let Some(b) = src.images.get(&i.path)
        {
            d.images.insert(i.path.clone(), b.clone());
        }
    }
    d
}

/// Add `defs`' table records and blocks that `d` doesn't have. Returns the blocks copied, from
/// their name in `defs` to their name in `d`.
#[derive(Default)]
struct CopiedDefs {
    blocks: BTreeMap<String, String>,
    images: BTreeMap<String, String>,
    text_styles: BTreeMap<String, String>,
    dim_styles: BTreeMap<String, String>,
    mleader_styles: BTreeMap<String, String>,
    table_styles: BTreeMap<String, String>,
    dimscale: f64,
}

/// Reject overflow before definitions, handles or entities are allocated in the destination.
fn validate_transform(s: &Session, m: &Mat3) -> Result<()> {
    let invalid = || bad("pasteclip", "Clipboard transform exceeds finite drawing coordinates");
    if ![m.a, m.b, m.c, m.d, m.e, m.f].iter().all(|v| v.is_finite()) {
        return Err(invalid());
    }
    let source = s.clipboard_source.as_ref().map(|c| c.defs.as_ref()).unwrap_or(s.doc()?);
    for entity in &s.clipboard {
        let b = entity_bounds(source, entity, 0);
        if b.is_empty() {
            continue;
        }
        for point in [b.min, b.max, Vec2::new(b.min.x, b.max.y), Vec2::new(b.max.x, b.min.y)] {
            if !m.apply(point).is_finite() {
                return Err(invalid());
            }
        }
    }
    Ok(())
}

/// Direct annotations scale with their points. Block definitions keep source units;
/// their enclosing INSERT supplies the conversion instead.
fn scale_annotations(d: &mut Drawing, kind: &mut EntityKind, factor: f64) {
    if factor == 1.0 || !factor.is_finite() || factor <= 0.0 {
        return;
    }
    let header = d.header.f64("DIMSCALE", 1.0);
    match kind {
        EntityKind::Dimension(dim) => {
            let style = d.dim_style(&dim.style).cloned().unwrap_or_default().with_overrides(&dim.overrides);
            let scale = style.effective_scale(d.header.f64("DIMSCALE", 1.0)) * factor;
            if scale.is_finite() {
                dim.overrides.insert("scale".into(), json!(scale));
            }
            if let Some(name) = scaled_fixed_font(d, &style.text_style, factor) {
                dim.overrides.insert("textStyle".into(), json!(name));
            }
        }
        EntityKind::Tolerance(t) => {
            t.style = scaled_dim_style(d, &t.style, factor, header);
        }
        EntityKind::Leader(l) => {
            l.style = scaled_dim_style(d, &l.style, factor, header);
        }
        EntityKind::MLeader(m) => {
            m.arrow_size *= factor;
            m.dogleg *= factor;
        }
        _ => {}
    }
}

fn scaled_dim_style(d: &mut Drawing, name: &str, factor: f64, header: f64) -> String {
    let Some(mut style) = d.dim_style(name).cloned() else { return name.to_string() };
    if factor == 1.0 && style.effective_scale(header) == style.effective_scale(d.header.f64("DIMSCALE", 1.0)) {
        return name.to_string();
    }
    let scale = style.effective_scale(header) * factor;
    if !scale.is_finite() {
        return name.to_string();
    }
    style.scale = scale;
    if let Some(name) = scaled_fixed_font(d, &style.text_style, factor) {
        style.text_style = name;
    }
    let names = merge_styles(&mut d.dim_styles, &[style], |s| &s.name, |s, n| s.name = n);
    names.get(&up(name)).cloned().unwrap_or_else(|| name.to_string())
}

fn scaled_fixed_font(d: &mut Drawing, name: &str, factor: f64) -> Option<String> {
    let mut style = d.text_style(name)?.clone();
    if style.height <= 0.0 || !(style.height * factor).is_finite() {
        return None;
    }
    style.height *= factor;
    let names = merge_styles(&mut d.text_styles, &[style], |s| &s.name, |s, n| s.name = n);
    names.get(&up(name)).cloned()
}

fn remap(name: &mut String, names: &BTreeMap<String, String>) {
    if let Some(to) = names.get(&up(name)) {
        *name = to.clone();
    }
}

/// Preserve style semantics on a name collision. A second paste reuses the matching
/// imported style instead of adding a new numbered style every time.
fn merge_styles<T: Clone + PartialEq>(
    ours: &mut Vec<T>,
    theirs: &[T],
    name: fn(&T) -> &str,
    set_name: fn(&mut T, String),
) -> BTreeMap<String, String> {
    let mut names = BTreeMap::new();
    for record in theirs {
        let mut copy = record.clone();
        let original = name(record).to_string();
        // With N occupied names, at most N+1 candidates are needed to find a free one.
        for i in 0..=ours.len() {
            let candidate = if i == 0 { original.clone() } else { format!("{original}$UB{i}") };
            set_name(&mut copy, candidate.clone());
            match ours.iter().find(|other| name(other).eq_ignore_ascii_case(&candidate)) {
                Some(other) => {
                    set_name(&mut copy, name(other).to_string());
                    if *other != copy {
                        continue;
                    }
                }
                None => {
                    ours.push(copy.clone());
                }
            }
            names.insert(up(&original), name(&copy).to_string());
            break;
        }
    }
    names
}

fn merge(d: &mut Drawing, defs: &Drawing) -> CopiedDefs {
    fn add<T: Clone>(ours: &mut Vec<T>, theirs: &[T], name: fn(&T) -> &str) {
        for t in theirs {
            if !ours.iter().any(|o| name(o).eq_ignore_ascii_case(name(t))) {
                ours.push(t.clone());
            }
        }
    }
    add(&mut d.layers, &defs.layers, |l| &l.name);
    let text_styles = merge_styles(&mut d.text_styles, &defs.text_styles, |t| &t.name, |t, n| t.name = n);
    let mut linetypes = defs.linetypes.clone();
    for linetype in &mut linetypes {
        for part in &mut linetype.pattern {
            if let Some(style) = &mut part.style {
                remap(style, &text_styles);
            }
        }
    }
    add(&mut d.linetypes, &linetypes, |l| &l.name);
    let mut dims = defs.dim_styles.clone();
    for style in &mut dims {
        remap(&mut style.text_style, &text_styles);
    }
    let dim_styles = merge_styles(&mut d.dim_styles, &dims, |t| &t.name, |t, n| t.name = n);
    let mut leaders = defs.mleader_styles.clone();
    for style in &mut leaders {
        remap(&mut style.text_style, &text_styles);
    }
    let mleader_styles = merge_styles(&mut d.mleader_styles, &leaders, |t| &t.name, |t, n| t.name = n);
    let mut tables = defs.table_styles.clone();
    for style in &mut tables {
        // Implicit row styles also use Standard: materialise them only when that
        // font needs a collision name, so the imported table keeps its appearance.
        if text_styles.get(&up("Standard")).is_some_and(|to| !to.eq_ignore_ascii_case("Standard")) {
            for name in ["Title", "Header", "Data"] {
                if !style.cell_styles.iter().any(|c| c.name.eq_ignore_ascii_case(name)) {
                    style.cell_styles.push(style.cell_style(name));
                }
            }
        }
        for cell in &mut style.cell_styles {
            remap(&mut cell.text_style, &text_styles);
        }
    }
    let table_styles = merge_styles(&mut d.table_styles, &tables, |t| &t.name, |t, n| t.name = n);
    let mut images = BTreeMap::new();
    for (path, bytes) in &defs.images {
        let same = |p: &str| d.images.get(p).is_none_or(|b| b.as_slice() == bytes.as_slice());
        let to = if same(path) {
            path.clone()
        } else {
            let (stem, ext) = path.rsplit_once('.').unwrap_or((path, ""));
            (2..=1_000_000)
                .map(|n| if ext.is_empty() { format!("{stem}-{n}") } else { format!("{stem}-{n}.{ext}") })
                .find(|p| same(p))
                .unwrap_or_else(|| format!("{}-{path}", d.new_handle().hex()))
        };
        d.images.entry(to.clone()).or_insert_with(|| bytes.clone());
        images.insert(path.clone(), to);
    }
    let renames = CopiedDefs {
        blocks: block_names(d, defs),
        images,
        text_styles,
        dim_styles,
        mleader_styles,
        table_styles,
        dimscale: defs.header.f64("DIMSCALE", 1.0),
    };
    for (from, to) in &renames.blocks {
        let Some(b) = defs.block(from) else { continue };
        let mut nb = (**b).clone();
        nb.name = to.clone();
        nb.entities = Default::default();
        let mut handles = std::collections::HashMap::new();
        for e in b.entities.iter() {
            let n = adopt(d, e, &renames, None);
            handles.insert(e.handle, n.handle);
            d.ensure_layer(&n.common.layer);
            nb.entities.push(n);
        }
        d.blocks.insert(to.clone(), Arc::new(nb));
        cadcraft_doc::dynblock::author::copy(defs, from, d, to, &handles);
    }
    copy_block_references(defs, d, &renames.blocks);
    renames
}

/// The dynamic data of the references inside blocks copied from `src` (`renames`: source name →
/// name in `d`) and of anonymous blocks' links to their dynamic block.
pub(super) fn copy_block_references(src: &Drawing, d: &mut Drawing, renames: &BTreeMap<String, String>) {
    // Run after all definitions exist (including anonymous ones): the data names them.
    for (from, to) in renames {
        if let (Some(b), Some(dst)) = (src.block(from), d.block(to).cloned()) {
            for (old, new) in b.entities.iter().zip(dst.entities.iter()) {
                cadcraft_doc::dynblock::author::copy_reference(src, old.handle, d, new.handle, renames);
            }
        }
        cadcraft_doc::dynblock::author::copy_representation_tag(src, from, d, to, renames);
    }
}

/// Which blocks of `defs` to copy, and under which name: a new name keeps its own, a generated
/// (anonymous `*…`) block whose name is taken gets a fresh generated name, and a named block `d`
/// already has keeps `d`'s definition (not copied).
fn block_names(d: &Drawing, defs: &Drawing) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut taken: BTreeSet<String> = d.blocks.keys().map(|k| up(k)).collect();
    for (name, b) in &defs.blocks {
        let upper = up(name);
        if upper.starts_with("*MODEL_SPACE") || upper.starts_with("*PAPER_SPACE") {
            continue;
        }
        let to = if !taken.contains(&upper) {
            name.clone()
        } else if b.anonymous || name.starts_with('*') {
            let prefix: String = name.chars().take_while(|c| !c.is_ascii_digit()).collect();
            match (1..=1_000_000).map(|i| format!("{prefix}{i}")).find(|n| !taken.contains(&up(n))) {
                Some(n) => n,
                None => continue,
            }
        } else {
            continue;
        };
        taken.insert(up(&to));
        // CAD table names are case-insensitive, including references whose spelling
        // differs from the definition. Keep lookup keys canonical like style maps.
        out.insert(upper, to);
    }
    out
}

/// A copy of a clipboard object for `d`: a fresh handle, block references renamed, and links to
/// objects of the source drawing (associative dimension points, attribute fields reading other
/// objects) dropped.
fn adopt(d: &mut Drawing, e: &Entity, renames: &CopiedDefs, src: Option<&Drawing>) -> Entity {
    let old_handle = e.handle;
    let mut e = e.clone();
    e.handle = d.new_handle();
    match &mut e.kind {
        EntityKind::Text(t) => remap(&mut t.style, &renames.text_styles),
        EntityKind::MText(t) => remap(&mut t.style, &renames.text_styles),
        EntityKind::AttDef(a) => remap(&mut a.text.style, &renames.text_styles),
        EntityKind::Tolerance(t) => {
            remap(&mut t.style, &renames.dim_styles);
            t.style = scaled_dim_style(d, &t.style, 1.0, renames.dimscale);
        }
        EntityKind::Leader(l) => {
            remap(&mut l.style, &renames.dim_styles);
            l.style = scaled_dim_style(d, &l.style, 1.0, renames.dimscale);
        }
        EntityKind::Table(t) => remap(&mut t.style, &renames.table_styles),
        EntityKind::MLeader(m) => {
            remap(&mut m.style, &renames.mleader_styles);
            if let Some(text) = &mut m.text {
                remap(&mut text.style, &renames.text_styles);
            }
            if let Some(block) = &mut m.block {
                remap_insert(block, renames);
            }
        }
        EntityKind::Insert(i) => {
            remap_insert(i, renames);
        }
        EntityKind::Image(i) => {
            if let Some(path) = renames.images.get(&i.path) {
                i.path = path.clone();
                i.name = path.rsplit_once('.').map_or(path.as_str(), |(stem, _)| stem).to_string();
            }
        }
        EntityKind::Dimension(dm) => {
            remap(&mut dm.style, &renames.dim_styles);
            if let Some(serde_json::Value::String(name)) = dm.overrides.get_mut("textStyle") {
                remap(name, &renames.text_styles);
            }
            if renames.dimscale > 0.0 && renames.dimscale.is_finite() {
                let style = d.dim_style(&dm.style).cloned().unwrap_or_default().with_overrides(&dm.overrides);
                let source_scale = style.effective_scale(renames.dimscale);
                if source_scale != style.effective_scale(d.header.f64("DIMSCALE", 1.0)) {
                    dm.overrides.insert("scale".into(), json!(source_scale));
                }
            }
            dm.assoc.clear();
            if let Some(block) = &mut dm.block {
                remap(block, &renames.blocks);
            }
        }
        _ => {}
    }
    if let Some(src) = src {
        cadcraft_doc::dynblock::author::copy_reference(src, old_handle, d, e.handle, &renames.blocks);
    }
    e
}

/// INSERT and block-content MLEADER carry the same block/attribute dependencies.
fn remap_insert(insert: &mut cadcraft_doc::Insert, renames: &CopiedDefs) {
    remap(&mut insert.block, &renames.blocks);
    for attribute in &mut insert.attribs {
        remap(&mut attribute.text.style, &renames.text_styles);
        if attribute.field.as_ref().is_some_and(|field| !field.reads_only_self()) {
            attribute.field = None;
        }
    }
}
