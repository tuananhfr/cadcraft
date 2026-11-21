//! Text as a reader sees it: legacy Vietnamese (TCVN3, VNI) decoded to Unicode, and the value a
//! dimension shows. Stored text never changes; this is for queries and their answers, and the
//! way back for text written in the user's legacy font.

use std::collections::HashMap;
use std::sync::OnceLock;

use cadcraft_doc::{DimKind, Dimension, Drawing};
use cadcraft_fonts::LegacyVi;
use cadcraft_geom::Vec2;

pub(crate) struct Readable {
    pub text: String,
    /// `"TCVN3"` or `"VNI"` when decoding changed the text.
    pub legacy: Option<&'static str>,
}

/// `raw` decoded by the encoding its style's font (family first) or its first inline MTEXT font
/// switch implies, with `%%U`/`%%O` removed. MTEXT formatting codes are kept.
pub(crate) fn readable(d: &Drawing, raw: &str, style: Option<&str>) -> Readable {
    decoded(d, raw, raw, style)
}

/// An MTEXT's contents as plain text, decoded like [`readable`]: the font switches are read from
/// the codes before they are removed.
pub(crate) fn readable_mtext(d: &Drawing, contents: &str, style: Option<&str>) -> Readable {
    decoded(d, contents, &cadcraft_fonts::plain_mtext(contents), style)
}

/// The legacy Vietnamese encoding the font of text style `name` (family first) implies.
pub(crate) fn legacy_style(d: &Drawing, name: &str) -> Option<LegacyVi> {
    d.text_style(name).and_then(|st| LegacyVi::from_name(&st.family).or_else(|| LegacyVi::from_name(&st.font)))
}

/// Unicode `text` as a TEXT in style `style` stores it so its font draws it: TCVN3 or VNI bytes
/// for a legacy Vietnamese font, as is for any other. A font that does not say which encoding
/// takes the one `like`, a text in it, is in: VNI, Unicode, else TCVN3.
pub(crate) fn writable(d: &Drawing, text: &str, style: &str, like: &str) -> String {
    let encoding = match legacy_style(d, style) {
        None => return text.to_string(),
        Some(LegacyVi::Guess { upper }) => match readable(d, like, Some(style)).legacy {
            Some("VNI") => LegacyVi::Vni,
            None if like.chars().any(|c| u32::from(c) > 0xFF) => return text.to_string(),
            _ => LegacyVi::Tcvn3 { upper },
        },
        Some(encoding) => encoding,
    };
    encode(encoding, text)
}

/// `text` in `encoding`'s bytes, each as the Latin-1 character a drawing stores; a character the
/// encoding has no code for stays as it is. A guessing encoding leaves the text as it is.
pub(crate) fn encode(encoding: LegacyVi, text: &str) -> String {
    match encoding {
        LegacyVi::Tcvn3 { upper } => text.chars().map(|c| LegacyVi::unicode_to_tcvn3(c, upper).unwrap_or(c)).collect(),
        LegacyVi::Vni => {
            let codes = vni_codes();
            let mut out = String::with_capacity(text.len() * 2);
            for c in text.chars() {
                match codes.get(&c) {
                    Some(code) => out.push_str(code),
                    None => out.push(c),
                }
            }
            out
        }
        LegacyVi::Guess { .. } => text.to_string(),
    }
}

/// The VNI code of each Unicode letter VNI draws, read off the decoder: a byte it turns into
/// another letter, else a letter and a mark of the letter's case that it joins into one.
fn vni_codes() -> &'static HashMap<char, String> {
    static CODES: OnceLock<HashMap<char, String>> = OnceLock::new();
    CODES.get_or_init(|| {
        let latin1 = || (0x20_u8..=0xFF).filter(|b| !(0x7F..0xA0).contains(b)).map(char::from);
        let mut codes: HashMap<char, String> = HashMap::new();
        for c in latin1() {
            let s = c.to_string();
            if let Some(d) = one_char(&LegacyVi::Vni.decode(&s)).filter(|d| *d != c) {
                codes.entry(d).or_insert(s);
            }
        }
        // Marks go on letters: a plain one, or one VNI writes as a byte of its own (ơ, ư).
        let letters: Vec<char> = latin1().filter(|c| c.is_ascii_alphabetic() || codes.values().any(|s| s.starts_with(*c))).collect();
        let mut pairs: Vec<(char, String, bool)> = Vec::new();
        for &base in &letters {
            for mark in latin1().filter(|m| !m.is_ascii()) {
                let s: String = [base, mark].into_iter().collect();
                if let Some(d) = one_char(&LegacyVi::Vni.decode(&s)) {
                    // A capital takes the capital mark (the byte − 0x20), as VNI typing does.
                    let same_case = d.is_uppercase() == (u32::from(mark) < 0xE0);
                    pairs.push((d, s, same_case));
                }
            }
        }
        pairs.sort_by_key(|(_, _, same_case)| !*same_case);
        for (d, s, _) in pairs {
            codes.entry(d).or_insert(s);
        }
        codes
    })
}

fn one_char(s: &str) -> Option<char> {
    let mut chars = s.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => Some(c),
        _ => None,
    }
}

fn decoded(d: &Drawing, codes: &str, shown: &str, style: Option<&str>) -> Readable {
    let shown = without_line_codes(shown);
    let encoding = style.and_then(|name| legacy_style(d, name)).or_else(|| inline_font(codes).and_then(LegacyVi::from_name));
    let Some(encoding) = encoding else { return Readable { text: shown, legacy: None } };
    let text = encoding.decode(&shown).into_owned();
    if text == shown {
        return Readable { text, legacy: None };
    }
    let legacy = match encoding {
        LegacyVi::Tcvn3 { .. } => "TCVN3",
        LegacyVi::Vni => "VNI",
        // A guessing font settles on one encoding per string: name the one it took.
        LegacyVi::Guess { upper } => {
            let tcvn3 = LegacyVi::Tcvn3 { upper };
            if tcvn3.decode(&shown) == text { "TCVN3" } else { "VNI" }
        }
    };
    Readable { text, legacy: Some(legacy) }
}

/// The font of the first `\f<family>|…;` or `\F<file>;` switch in MTEXT codes.
fn inline_font(codes: &str) -> Option<&str> {
    let mut rest = codes;
    while let Some(i) = rest.find('\\') {
        let after = rest.get(i + 1..)?;
        match after.chars().next()? {
            'f' | 'F' => {
                let name = after.get(1..)?;
                let end = name.find(['|', ';']).unwrap_or(name.len());
                return name.get(..end).map(str::trim).filter(|n| !n.is_empty());
            }
            // Skipping the escaped character keeps `\\f` (a backslash, then "f") from reading as a switch.
            c => rest = after.get(c.len_utf8()..)?,
        }
    }
    None
}

/// `s` without the `%%U` (underline) and `%%O` (overline) toggles.
fn without_line_codes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("%%") {
        out.push_str(rest.get(..i).unwrap_or_default());
        let after = rest.get(i + 2..).unwrap_or_default();
        if after.starts_with(['u', 'U', 'o', 'O']) {
            rest = after.get(1..).unwrap_or_default();
        } else {
            out.push_str("%%");
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// The text a dimension shows: its override with `<>` replaced by the measurement, or the
/// measurement in its style's format. `None` when the text is suppressed or the value unknown.
pub(crate) fn dimension_text(d: &Drawing, dm: &Dimension) -> Option<String> {
    if !dm.text.is_empty() && dm.text.trim().is_empty() {
        return None;
    }
    let written = if !dm.text.is_empty() && !dm.text.contains("<>") {
        dm.text.clone()
    } else {
        let style = d.dim_style(&dm.style).cloned().unwrap_or_default().with_overrides(&dm.overrides);
        let value = cadcraft_render::format_linear_value(measured(dm)?, &style);
        if dm.text.is_empty() { value } else { dm.text.replace("<>", &value) }
    };
    let plain = cadcraft_fonts::plain_mtext(&written).trim().to_string();
    (!plain.is_empty()).then_some(plain)
}

/// The length a dimension measures. Linear and aligned ones are measured from their definition
/// points, as they are drawn: edits do not keep the stored measurement up to date.
fn measured(dm: &Dimension) -> Option<f64> {
    let (p1, p2) = (dm.p13.xy(), dm.p14.xy());
    let v = match dm.kind {
        DimKind::Linear { rotation } => (p2 - p1).dot(Vec2::from_angle(rotation)).abs(),
        DimKind::Aligned => p1.dist(p2),
        // An angle is not a length.
        DimKind::Angular | DimKind::Angular3P => return None,
        _ => dm.measurement,
    };
    (v.is_finite() && v > 0.0).then_some(v)
}

#[cfg(test)]
mod tests {
    use cadcraft_doc::TextStyle;

    use super::*;

    fn with_style(name: &str, font: &str) -> Drawing {
        let mut d = Drawing::new_metric();
        d.text_styles.push(TextStyle { name: name.into(), font: font.into(), ..TextStyle::default() });
        d
    }

    /// Text as a drawing stores it: each byte as the Latin-1 character.
    fn bytes(b: &[u8]) -> String {
        b.iter().map(|&b| char::from(b)).collect()
    }

    #[test]
    fn tcvn3_style_decodes() {
        let d = with_style("VN", ".VnTime");
        let r = readable(&d, "phßng", Some("VN"));
        assert_eq!(r.text, "phòng");
        assert_eq!(r.legacy, Some("TCVN3"));
    }

    #[test]
    fn vni_style_decodes() {
        let d = with_style("VNI", "VNI-Times");
        let r = readable(&d, &bytes(b"Ma\xefi t\xf4\xf9i \xf1a\xe2u"), Some("VNI"));
        assert_eq!(r.text, "Mại tới đâu");
        assert_eq!(r.legacy, Some("VNI"));
    }

    #[test]
    fn inline_font_switch_decodes() {
        let d = Drawing::new_metric();
        let r = readable(&d, r"{\f.VnArial|b0|i0;phßng}", Some("Standard"));
        assert!(r.text.contains("phòng"), "{}", r.text);
        assert_eq!(r.legacy, Some("TCVN3"));
        let r = readable_mtext(&d, r"{\f.VnArial|b0|i0;phßng}", Some("Standard"));
        assert_eq!(r.text, "phòng");
    }

    #[test]
    fn unicode_text_is_unchanged() {
        let d = Drawing::new_metric();
        let r = readable(&d, "Phòng ngủ", Some("Standard"));
        assert_eq!(r.text, "Phòng ngủ");
        assert_eq!(r.legacy, None);
    }

    #[test]
    fn encoding_round_trips_through_the_decoder() {
        let sample = "Phòng khách, mặt bằng tầng để xây, Đường Ơn";
        for encoding in [LegacyVi::Tcvn3 { upper: false }, LegacyVi::Vni] {
            let stored = encode(encoding, sample);
            assert!(stored.chars().all(|c| u32::from(c) <= 0xFF), "{encoding:?}: {stored:?}");
            assert_eq!(encoding.decode(&stored), sample, "{encoding:?}");
        }
        assert_eq!(encode(LegacyVi::Tcvn3 { upper: false }, "phòng"), "phßng");
        assert_eq!(encode(LegacyVi::Vni, "Mại tới đâu"), bytes(b"Ma\xefi t\xf4\xf9i \xf1a\xe2u"));
        let d = with_style("VN", ".VnTime");
        assert_eq!(writable(&d, "phòng", "Standard", ""), "phòng", "a Unicode style is written as is");
    }

    #[test]
    fn underline_codes_are_stripped() {
        let d = Drawing::new_metric();
        let r = readable(&d, "%%UMẶT BẰNG", Some("Standard"));
        assert_eq!(r.text, "MẶT BẰNG");
        assert_eq!(r.legacy, None);
    }
}
