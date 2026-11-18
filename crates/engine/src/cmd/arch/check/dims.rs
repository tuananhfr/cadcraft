//! DIM_MISMATCH: every model-space dimension in scope whose text override names a length other
//! than the one it measures.

use cadcraft_doc::{DimKind, Drawing, EntityKind};

use super::super::covers;
use super::{Report, Rule, num, quote};

/// How far, in drawing units, the written value may be from the measured one.
const TOLERANCE: f64 = 1.0;

pub(super) fn mismatches(doc: &Drawing, report: &mut Report) {
    for e in doc.model.iter() {
        let EntityKind::Dimension(dm) = &e.kind else { continue };
        let b = covers(doc, e);
        if !report.meets(&b) {
            continue;
        }
        report.examine(e.handle, &b);
        // An angle is not a length, and "<>" writes the measurement itself.
        if matches!(dm.kind, DimKind::Angular | DimKind::Angular3P) || dm.text.trim().is_empty() || dm.text.contains("<>") {
            continue;
        }
        let written = cadcraft_fonts::plain_mtext(&dm.text);
        let values = numbers(&written);
        if values.is_empty() {
            continue;
        }
        let style = doc.dim_style(&dm.style).cloned().unwrap_or_default().with_overrides(&dm.overrides);
        let measured = cadcraft_render::dimension_geometry(dm, &style, 1.0).measurement * style.linear_factor;
        if !measured.is_finite() || values.iter().any(|v| (v - measured).abs() <= TOLERANCE) {
            continue;
        }
        report.add(Rule::DimMismatch, b.center(), &[e.handle], || {
            format!("the dimension reads \"{}\" but measures {}; clear its text override or move its points", quote(&written), num(measured))
        });
    }
}

/// The values the numbers in a text may stand for. A separator is read both as a decimal point
/// and as a thousands mark ("4.000" is 4 or 4000), so only a value matching neither is wrong.
fn numbers(text: &str) -> Vec<f64> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(|c: char| c.is_ascii_digit()) {
        let tail = rest.get(start..).unwrap_or_default();
        let len = tail.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ',')).unwrap_or(tail.len());
        let run = tail.get(..len).unwrap_or_default().trim_end_matches(['.', ',']);
        let plain: String = run.chars().filter(char::is_ascii_digit).collect();
        out.extend(plain.parse::<f64>().ok());
        if let Some(last) = run.rfind(['.', ',']) {
            let (whole, fraction) = run.split_at(last);
            let whole: String = whole.chars().filter(char::is_ascii_digit).collect();
            let fraction: String = fraction.chars().filter(char::is_ascii_digit).collect();
            out.extend(format!("{whole}.{fraction}").parse::<f64>().ok());
        }
        rest = tail.get(len.max(1)..).unwrap_or_default();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::numbers;

    #[test]
    fn separators_read_both_ways() {
        assert_eq!(numbers("5000"), [5000.0]);
        assert_eq!(numbers("4.000"), [4000.0, 4.0]);
        assert_eq!(numbers("L = 1.234,5 mm"), [12345.0, 1234.5]);
        assert_eq!(numbers("2x1500"), [2.0, 1500.0]);
        assert!(numbers("TYP.").is_empty());
    }
}
