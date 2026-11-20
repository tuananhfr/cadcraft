//! Redline clouds: a revision cloud the user drew and the note written by it, which the pointing
//! payload sends as the user's request.

use cadcraft_doc::{Drawing, Entity, EntityKind, Handle, entity_bounds};
use cadcraft_geom::{Bounds2, Vec2};

/// `revcloud` draws every arc with |bulge| 0.5; straight segments have 0.
const MIN_CLOUD_BULGE: f64 = 0.2;
const MIN_CLOUD_VERTICES: usize = 4;
const NOTE_MAX_CHARS: usize = 300;
const NOTE_SEPARATOR: &str = " | ";

pub struct Markup {
    pub handle: Handle,
    /// Lower-left and upper-right corners.
    pub bbox: (Vec2, Vec2),
    pub note: String,
}

/// The cloud `handle` names in model space with its note, or `None` when it is not a revision cloud.
pub fn markup_of(doc: &Drawing, handle: Handle) -> Option<Markup> {
    let cloud = doc.model.get(handle)?;
    let EntityKind::LwPolyline(p) = &cloud.kind else { return None };
    if !p.closed || p.vertices.len() < MIN_CLOUD_VERTICES || !p.vertices.iter().all(|v| v.bulge.abs() >= MIN_CLOUD_BULGE) {
        return None;
    }
    let bbox = entity_bounds(doc, cloud, 0);
    if bbox.is_empty() {
        return None;
    }
    // A note is often written beside the cloud rather than inside it.
    let half = Vec2::new(bbox.width() * 0.5, bbox.height() * 0.5);
    let reach = Bounds2::new(bbox.min - half, bbox.max + half);
    let centre = bbox.center();
    let mut texts: Vec<(f64, String)> = doc
        .model
        .iter()
        .filter_map(|e| written_text(e))
        .filter(|(at, text)| !text.is_empty() && reach.contains(*at))
        .map(|(at, text)| ((at - centre).len(), text))
        .collect();
    texts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let joined = texts.into_iter().map(|(_, text)| text).collect::<Vec<_>>().join(NOTE_SEPARATOR);
    Some(Markup { handle, bbox: (bbox.min, bbox.max), note: joined.chars().take(NOTE_MAX_CHARS).collect() })
}

fn written_text(e: &Entity) -> Option<(Vec2, String)> {
    let (at, text) = match &e.kind {
        EntityKind::Text(t) => (t.insert, t.value.clone()),
        EntityKind::MText(t) => (t.insert, cadcraft_fonts::plain_mtext(&t.contents)),
        EntityKind::MLeader(m) => {
            let t = m.text.as_ref()?;
            (t.insert, cadcraft_fonts::plain_mtext(&t.contents))
        }
        _ => return None,
    };
    Some((at.xy(), text.trim().to_string()))
}
