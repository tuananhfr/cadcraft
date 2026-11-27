//! The groups AutoCAD's `entget` lists that a DXF file leaves out when they hold their default
//! (a text's rotation, a block reference's column count, a polyline vertex's widths…). AutoLISP
//! routines read them with `(cdr (assoc 50 …))` and expect a number, so the entity lists carry
//! them as AutoCAD 2025 does (`docs/master-v2/oracle/ls04`: `entget` of each object type).

use cadcraft_dxf::{Tag, Value};

/// `tags` (after the type) with the default groups AutoCAD lists added where it lists them.
pub fn complete(kind: &str, tags: Vec<Tag>) -> Vec<Tag> {
    let mut t = tags;
    let k = kind.to_ascii_uppercase();
    if !has(&t, 67)
        && let Some(i) = marker(&t, "AcDbEntity")
    {
        t.insert(i + 1, Tag::i(67, 0));
    }
    match k.as_str() {
        "LINE" | "INSERT" | "LWPOLYLINE" => {
            if k == "INSERT" {
                after(&mut t, &[50], &[Tag::i(70, 0), Tag::i(71, 0), Tag::f(44, 0.0), Tag::f(45, 0.0)]);
            }
            if k == "LWPOLYLINE" {
                t = polyline(t);
            }
            extrusion_at_end(&mut t);
        }
        "CIRCLE" | "ARC" => {
            if !has(&t, 210) {
                let at = t.iter().position(|g| g.code == 40).map_or(t.len(), |i| i + 1);
                insert_point(&mut t, at, 210, [0.0, 0.0, 1.0]);
            }
        }
        "POINT" => {
            if !has(&t, 210) {
                let at = point_end(&t, 10).unwrap_or(t.len());
                insert_point(&mut t, at, 210, [0.0, 0.0, 1.0]);
            }
            if !has(&t, 50) {
                let at = point_end(&t, 210).unwrap_or(t.len());
                t.insert(at, Tag::f(50, 0.0));
            }
        }
        "ELLIPSE" => {
            if !has(&t, 210) {
                let at = point_end(&t, 11).unwrap_or(t.len());
                insert_point(&mut t, at, 210, [0.0, 0.0, 1.0]);
            }
        }
        "TEXT" | "ATTRIB" | "ATTDEF" => t = text(&k, t),
        "MTEXT" => {
            after(&mut t, &[41], &[Tag::f(46, 0.0)]);
            if !has(&t, 210) {
                let at = t.iter().position(|g| g.code == 7).map_or(t.len(), |i| i + 1);
                insert_point(&mut t, at, 210, [0.0, 0.0, 1.0]);
            }
            if !has(&t, 11) {
                let angle = t.iter().find(|g| g.code == 50).map_or(0.0, |g| g.f64().to_radians());
                let at = point_end(&t, 210).unwrap_or(t.len());
                insert_point(&mut t, at, 11, [angle.cos(), angle.sin(), 0.0]);
            }
            if !has(&t, 50) {
                let at = point_end(&t, 11).unwrap_or(t.len());
                t.insert(at, Tag::f(50, 0.0));
            }
        }
        _ => {}
    }
    t
}

fn has(t: &[Tag], code: i32) -> bool {
    t.iter().any(|g| g.code == code)
}

fn marker(t: &[Tag], name: &str) -> Option<usize> {
    t.iter().position(|g| g.code == 100 && matches!(&g.value, Value::Str(s) if s == name))
}

/// Where a point group (`code`, `code+10`, `code+20`) ends.
fn point_end(t: &[Tag], code: i32) -> Option<usize> {
    let i = t.iter().position(|g| g.code == code)?;
    let mut j = i + 1;
    while t.get(j).is_some_and(|g| g.code == code + 10 || g.code == code + 20) {
        j += 1;
    }
    Some(j)
}

fn insert_point(t: &mut Vec<Tag>, at: usize, code: i32, p: [f64; 3]) {
    let at = at.min(t.len());
    t.splice(at..at, [Tag::f(code, p[0]), Tag::f(code + 10, p[1]), Tag::f(code + 20, p[2])]);
}

/// Insert the missing ones of `groups`, in order, after the last of `codes` present.
fn after(t: &mut Vec<Tag>, codes: &[i32], groups: &[Tag]) {
    let Some(mut at) = t.iter().rposition(|g| codes.contains(&g.code)).map(|i| i + 1) else { return };
    for g in groups {
        if !has(t, g.code) {
            t.insert(at, g.clone());
            at += 1;
        }
    }
}

/// The extrusion as the last group (before extended data), when the object has none.
fn extrusion_at_end(t: &mut Vec<Tag>) {
    if !has(t, 210) {
        let at = t.iter().position(|g| g.code >= 1000).unwrap_or(t.len());
        insert_point(t, at, 210, [0.0, 0.0, 1.0]);
    }
}

/// A lightweight polyline: elevation and thickness, the constant width when every segment has
/// it, then each vertex with its widths, bulge and id (40, 41, 42, 91).
fn polyline(t: Vec<Tag>) -> Vec<Tag> {
    let Some(first) = t.iter().position(|g| g.code == 10) else { return t };
    let end = t.iter().rposition(|g| matches!(g.code, 10 | 20 | 40 | 41 | 42 | 91)).map_or(first, |i| i + 1);
    let (head, rest) = t.split_at(first);
    let (verts, tail) = rest.split_at(end - first);
    let mut out: Vec<Tag> = head.to_vec();
    let mut vs: Vec<[f64; 5]> = Vec::new();
    for g in verts {
        match g.code {
            10 => vs.push([g.f64(), 0.0, 0.0, 0.0, 0.0]),
            20 => {
                if let Some(v) = vs.last_mut() {
                    v[1] = g.f64();
                }
            }
            40..=42 => {
                if let Some(v) = vs.last_mut() {
                    v[(g.code - 38) as usize] = g.f64();
                }
            }
            _ => {}
        }
    }
    let width = vs.first().map(|v| v[2]);
    let constant = width.filter(|w| vs.iter().all(|v| v[2] == *w && v[3] == *w));
    if let Some(w) = constant
        && !has(&out, 43)
    {
        out.push(Tag::f(43, w));
    }
    if !has(&out, 38) {
        out.push(Tag::f(38, 0.0));
    }
    if !has(&out, 39) {
        out.push(Tag::f(39, 0.0));
    }
    for v in vs {
        out.extend([Tag::f(10, v[0]), Tag::f(20, v[1]), Tag::f(40, v[2]), Tag::f(41, v[3]), Tag::f(42, v[4]), Tag::i(91, 0)]);
    }
    out.extend_from_slice(tail);
    out
}

/// A text, attribute or attribute definition: AcDbText's groups in AutoCAD's order with their
/// defaults (rotation, width factor, oblique angle, style, mirroring, alignment, alignment point,
/// extrusion), then the second subclass's alignment groups.
fn text(kind: &str, t: Vec<Tag>) -> Vec<Tag> {
    let Some(start) = marker(&t, "AcDbText") else { return t };
    let end = t.iter().skip(start + 1).position(|g| g.code == 100 || g.code >= 1000).map_or(t.len(), |i| start + 1 + i);
    let section = &t[start + 1..end];
    let take = |code: i32| section.iter().find(|g| g.code == code).cloned();
    let point = |code: i32| -> Option<Vec<Tag>> {
        let x = take(code)?;
        Some(vec![x, take(code + 10).unwrap_or(Tag::f(code + 10, 0.0)), take(code + 20).unwrap_or(Tag::f(code + 20, 0.0))])
    };
    let mut out: Vec<Tag> = t[..=start].to_vec();
    let order: [(i32, Tag); 8] = [
        (39, Tag::f(39, 0.0)),
        (40, Tag::f(40, 0.0)),
        (1, Tag::s(1, "")),
        (50, Tag::f(50, 0.0)),
        (41, Tag::f(41, 1.0)),
        (51, Tag::f(51, 0.0)),
        (7, Tag::s(7, "Standard")),
        (71, Tag::i(71, 0)),
    ];
    if let Some(p) = point(10) {
        out.extend(p);
    }
    for (code, def) in order {
        match take(code) {
            Some(g) => out.push(g),
            // A thickness of 0 is not listed.
            None if code == 39 => {}
            None => out.push(def),
        }
    }
    out.push(take(72).unwrap_or(Tag::i(72, 0)));
    out.extend(point(11).unwrap_or_else(|| vec![Tag::f(11, 0.0), Tag::f(21, 0.0), Tag::f(31, 0.0)]));
    out.extend(point(210).unwrap_or_else(|| vec![Tag::f(210, 0.0), Tag::f(220, 0.0), Tag::f(230, 1.0)]));
    // Anything else the section held, after the groups above.
    let known = [10, 20, 30, 11, 21, 31, 210, 220, 230, 39, 40, 1, 50, 41, 51, 7, 71, 72];
    out.extend(section.iter().filter(|g| !known.contains(&g.code)).cloned());
    let mut rest: Vec<Tag> = t[end..].to_vec();
    match kind {
        // TEXT: the second AcDbText holds the vertical alignment.
        "TEXT" => {
            match marker(&rest, "AcDbText") {
                Some(i) => {
                    if !rest.iter().skip(i).any(|g| g.code == 73) {
                        rest.insert(i + 1, Tag::i(73, 0));
                    }
                }
                None => {
                    rest.insert(0, Tag::s(100, "AcDbText"));
                    rest.insert(1, Tag::i(73, 0));
                }
            }
        }
        // ATTRIB / ATTDEF: the field length (73) and the vertical alignment (74) after the flags.
        _ => {
            if let Some(i) = rest.iter().position(|g| g.code == 70) {
                for (at, (code, def)) in (i + 1..).zip([(73, Tag::i(73, 0)), (74, Tag::i(74, 0))]) {
                    if !rest.iter().any(|g| g.code == code) {
                        rest.insert(at, def);
                    }
                }
            }
        }
    }
    out.extend(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(t: &[Tag]) -> Vec<i32> {
        t.iter().map(|g| g.code).collect()
    }

    #[test]
    fn a_text_lists_its_defaults_in_autocad_order() {
        let t = vec![
            Tag::s(100, "AcDbEntity"),
            Tag::s(8, "0"),
            Tag::s(100, "AcDbText"),
            Tag::f(10, 0.0),
            Tag::f(20, 2000.0),
            Tag::f(30, 0.0),
            Tag::f(40, 100.0),
            Tag::s(1, "A1"),
            Tag::s(7, "Standard"),
            Tag::s(100, "AcDbText"),
        ];
        let c = complete("TEXT", t);
        assert_eq!(codes(&c), vec![100, 67, 8, 100, 10, 20, 30, 40, 1, 50, 41, 51, 7, 71, 72, 11, 21, 31, 210, 220, 230, 100, 73]);
    }

    #[test]
    fn polyline_vertices_carry_widths_bulge_and_id() {
        let t = vec![Tag::s(100, "AcDbPolyline"), Tag::i(90, 2), Tag::i(70, 0), Tag::f(10, 0.0), Tag::f(20, 0.0), Tag::f(40, 10.0), Tag::f(41, 20.0), Tag::f(10, 1.0), Tag::f(20, 0.0)];
        let c = complete("LWPOLYLINE", t);
        assert_eq!(codes(&c), vec![100, 90, 70, 38, 39, 10, 20, 40, 41, 42, 91, 10, 20, 40, 41, 42, 91, 210, 220, 230]);
        let rect = vec![Tag::i(90, 2), Tag::i(70, 1), Tag::f(10, 0.0), Tag::f(20, 0.0), Tag::f(10, 1.0), Tag::f(20, 0.0)];
        assert_eq!(codes(&complete("LWPOLYLINE", rect))[..5], [90, 70, 43, 38, 39]);
    }

    #[test]
    fn an_attribute_gets_field_length_and_vertical_alignment() {
        let t = vec![Tag::s(100, "AcDbText"), Tag::f(10, 0.0), Tag::f(20, 0.0), Tag::f(30, 0.0), Tag::f(40, 1.0), Tag::s(1, "v"), Tag::s(100, "AcDbAttribute"), Tag::i(280, 0), Tag::s(2, "T"), Tag::i(70, 0), Tag::i(280, 0)];
        let c = complete("ATTRIB", t);
        let tail: Vec<i32> = codes(&c).into_iter().skip_while(|c| *c != 280).collect();
        assert_eq!(tail, vec![280, 2, 70, 73, 74, 280]);
    }
}
