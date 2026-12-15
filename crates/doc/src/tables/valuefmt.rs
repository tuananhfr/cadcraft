//! How a spreadsheet showed a cell's number (`1.234,50 đ`, `12%`, `-3`), learnt from the text it
//! showed, so a pasted table recalculated in CAD shows its numbers as the spreadsheet did
//! (UbotCAD P0 Embedded Interoperability: formatted display kept apart from the value).

use serde::{Deserialize, Serialize};

/// The longest number text read (hostile input).
const MAX_LEN: usize = 64;

/// A number's look: decimals, separators, percent and the text around it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ValueFormat {
    /// Decimal places shown (0..=10).
    pub decimals: u8,
    /// The thousands separator; `None`: digits not grouped.
    pub group: Option<char>,
    /// The decimal separator.
    pub point: char,
    /// Shown × 100 with a percent sign.
    pub percent: bool,
    /// Text before the number (a currency sign); the minus sign goes before it.
    pub prefix: String,
    /// Text after the number (` đ`, ` m²`), before the percent sign.
    pub suffix: String,
}

impl Default for ValueFormat {
    fn default() -> Self {
        ValueFormat { decimals: 0, group: None, point: '.', percent: false, prefix: String::new(), suffix: String::new() }
    }
}

fn is_space(c: char) -> bool {
    c == ' ' || c == '\u{a0}' || c == '\u{202f}'
}

impl ValueFormat {
    /// The look of `shown` and the number it reads as, when it is a number that this look shows
    /// back exactly. `raw` (the spreadsheet's own value, when it gave one) settles whether `1,234`
    /// is a thousand or one and a fraction.
    pub fn infer(shown: &str, raw: Option<f64>) -> Option<(ValueFormat, f64)> {
        let all = Self::readings(shown);
        let fits = |f: &ValueFormat| raw.is_none_or(|r| f.format(r) == shown.trim());
        all.iter().find(|(f, _)| fits(f)).or_else(|| all.first()).cloned()
    }

    /// `text` typed into a cell with this look: the number it means, or `None` when it isn't one
    /// (`1.500` is fifteen hundred where `,` is the decimal point).
    pub fn parse(&self, text: &str) -> Option<f64> {
        let all = Self::readings(text);
        all.iter().find(|(f, _)| f.point == self.point && (f.group.is_none() || f.group == self.group)).or_else(|| all.first()).map(|(_, v)| *v)
    }

    /// Every way `shown` reads as a number shown back exactly.
    fn readings(shown: &str) -> Vec<(ValueFormat, f64)> {
        let mut out = Vec::new();
        let t = shown.trim();
        if t.is_empty() || t.len() > MAX_LEN || t.contains(char::is_control) {
            return out;
        }
        let (Some(first), Some(last)) = (t.find(|c: char| c.is_ascii_digit()), t.rfind(|c: char| c.is_ascii_digit())) else { return out };
        let (Some(head), Some(body), Some(tail)) = (t.get(..first), t.get(first..=last), t.get(last + 1..)) else { return out };
        let (negative, prefix) = match head.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => match head.strip_suffix('-') {
                Some(rest) => (true, rest),
                None => (false, head),
            },
        };
        // A currency sign or space before the number; words (`T1`, `Tuần 1`) are text.
        if prefix.chars().any(|c| c.is_alphanumeric() || c == '-' || c == '+' || c == '.' || c == ',') {
            return out;
        }
        let (percent, suffix) = match tail.strip_suffix('%') {
            Some(rest) => (true, rest),
            None => (false, tail),
        };
        if suffix.chars().any(|c| c.is_ascii_digit() || c == '%' || c == '.' || c == ',' || c == '-')
            || suffix.starts_with(|c: char| c.is_alphanumeric())
        {
            return out;
        }
        let seps: Vec<char> = body.chars().filter(|c| !c.is_ascii_digit()).collect();
        if seps.iter().any(|c| !(*c == '.' || *c == ',' || is_space(*c))) {
            return out;
        }
        let candidates: Vec<(Option<char>, char)> = match (seps.first(), seps.last()) {
            (None, _) => vec![(None, '.')],
            (Some(&a), Some(&b)) if a != b => vec![(Some(a), b)],
            (Some(&a), _) if is_space(a) => vec![(Some(a), '.')],
            (Some(&a), _) if seps.len() > 1 => vec![(Some(a), if a == '.' { ',' } else { '.' })],
            // One `.` or `,`: a decimal point or a thousands separator; both are tried, thousands
            // first when three digits follow (`1.500`, `1,500`), as amounts are shown more often.
            (Some(&a), _) => {
                let other = (Some(a), if a == '.' { ',' } else { '.' });
                if body.rsplit_once(a).is_some_and(|(_, d)| d.len() == 3) { vec![other, (None, a)] } else { vec![(None, a), other] }
            }
        };
        for (group, point) in candidates {
            let decimals = if body.contains(point) { body.rsplit_once(point).map_or(0, |(_, d)| d.len()) } else { 0 };
            if decimals > 10 {
                continue;
            }
            let digits: String = body.chars().filter_map(|c| if c == point { Some('.') } else { c.is_ascii_digit().then_some(c) }).collect();
            let Ok(mut v) = digits.parse::<f64>() else { continue };
            if negative {
                v = -v;
            }
            if percent {
                v /= 100.0;
            }
            let vf = ValueFormat { decimals: decimals as u8, group, point, percent, prefix: prefix.to_string(), suffix: suffix.to_string() };
            if vf.format(v) == t {
                out.push((vf, v));
            }
        }
        out
    }

    /// Whether this look says nothing a plain number doesn't (`8`, Excel's General): such cells
    /// show calculated results with the cell style's format instead.
    pub fn is_plain(&self) -> bool {
        self.decimals == 0 && self.group.is_none() && !self.percent && self.prefix.is_empty() && self.suffix.is_empty()
    }

    /// `v` shown with this look.
    pub fn format(&self, v: f64) -> String {
        if !v.is_finite() {
            return "#NUM".into();
        }
        let v = if self.percent { v * 100.0 } else { v };
        let d = usize::from(self.decimals.min(10));
        let s = format!("{:.*}", d, v.abs());
        let (int, frac) = s.split_once('.').unwrap_or((&s, ""));
        let negative = v < 0.0 && s.chars().any(|c| c.is_ascii_digit() && c != '0');
        let mut out = String::with_capacity(s.len() + 8);
        if negative {
            out.push('-');
        }
        out.push_str(&self.prefix);
        let n = int.len();
        for (i, ch) in int.chars().enumerate() {
            if i > 0
                && (n - i) % 3 == 0
                && let Some(g) = self.group
            {
                out.push(g);
            }
            out.push(ch);
        }
        if !frac.is_empty() {
            out.push(self.point);
            out.push_str(frac);
        }
        out.push_str(&self.suffix);
        if self.percent {
            out.push('%');
        }
        out
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn round(shown: &str, raw: Option<f64>) -> (ValueFormat, f64) {
        let (f, v) = ValueFormat::infer(shown, raw).unwrap();
        assert_eq!(f.format(v), shown);
        (f, v)
    }

    #[test]
    fn learns_the_spreadsheets_look() {
        assert_eq!(round("8", None).1, 8.0);
        let (f, v) = round("1.234,50", None);
        assert_eq!((f.group, f.point, f.decimals, v), (Some('.'), ',', 2, 1234.5));
        assert_eq!(f.format(1500.0), "1.500,00");
        let (f, v) = round("1,234,567.5", None);
        assert_eq!((f.group, f.point, v), (Some(','), '.', 1234567.5));
        let (f, v) = round("12,5%", None);
        assert!(f.percent);
        assert!((v - 0.125).abs() < 1e-12);
        assert_eq!(f.format(0.5), "50,0%");
        let (f, v) = round("-1.500 đ", None);
        assert_eq!((v, f.suffix.as_str()), (-1500.0, " đ"));
        assert_eq!(f.format(2_000_000.0), "2.000.000 đ");
        let (f, _) = round("$3.20", None);
        assert_eq!(f.format(-4.0), "-$4.00");
        assert_eq!(round("1 234", None).1, 1234.0);
    }

    #[test]
    fn the_raw_value_settles_a_lone_separator() {
        assert_eq!(round("1,234", Some(1234.0)).1, 1234.0);
        assert_eq!(round("1,234", Some(1.234)).1, 1.234);
        assert_eq!(round("1.234", Some(1234.0)).1, 1234.0);
        assert_eq!(round("0,5", None).1, 0.5);
    }

    #[test]
    fn text_is_not_a_number() {
        for s in [
            "",
            "Hạng mục",
            "T1",
            "1-2",
            "15/12/2026",
            "1.2.3,4,5",
            "1e5",
            "A1",
            "--3",
            "3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4",
        ] {
            assert!(ValueFormat::infer(s, None).is_none(), "{s}");
        }
    }

    #[test]
    fn parses_typed_numbers() {
        let (f, _) = round("1.234,50", None);
        assert_eq!(f.parse("2.000,25"), Some(2000.25));
        assert_eq!(f.parse("7"), Some(7.0));
        assert_eq!(f.parse("abc"), None);
    }
}
