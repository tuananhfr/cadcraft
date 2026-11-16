//! Fields (FIELD): text that shows a property of another object — its area, length, position,
//! a dimension's measurement, another attribute's text — or a formula of such values, and
//! follows the objects as they change (UbotCAD V5.8.1 #30). A field lives on a TEXT or MTEXT
//! ([`crate::Drawing::fields`], by the text's handle) or on a block attribute
//! ([`crate::Attrib::field`], so a copied block keeps it). The engine works the values out again
//! after each command; this module holds the data and the number formatting, which follows
//! AutoCAD's field format codes (`%lu2%pr3%pt2%zs8%ct8[0.001]%ps[+,]`).

use serde::{Deserialize, Serialize};

use crate::Handle;

/// Where a field's n-th value goes in its template (AutoCAD's own notation).
pub const FIELD_INDEX: &str = "%<\\_FldIdx ";
/// The object of a field node that is the block reference holding the attribute: a copy of the
/// block refers to itself, as AutoCAD's fields do.
pub const SELF: Handle = Handle(0);

/// The object property a field node shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FieldProp {
    Area,
    Perimeter,
    Length,
    /// The base point: an insertion point, centre or location.
    Position,
    StartPoint,
    EndPoint,
    Radius,
    Diameter,
    /// A dimension's measured value.
    Measurement,
    /// A text's text.
    TextString,
}

impl FieldProp {
    pub const ALL: [FieldProp; 10] = [
        FieldProp::Area,
        FieldProp::Perimeter,
        FieldProp::Length,
        FieldProp::Position,
        FieldProp::StartPoint,
        FieldProp::EndPoint,
        FieldProp::Radius,
        FieldProp::Diameter,
        FieldProp::Measurement,
        FieldProp::TextString,
    ];

    /// The keyword naming the property (`area`, `startPoint`…).
    pub fn name(self) -> &'static str {
        match self {
            FieldProp::Area => "area",
            FieldProp::Perimeter => "perimeter",
            FieldProp::Length => "length",
            FieldProp::Position => "position",
            FieldProp::StartPoint => "startPoint",
            FieldProp::EndPoint => "endPoint",
            FieldProp::Radius => "radius",
            FieldProp::Diameter => "diameter",
            FieldProp::Measurement => "measurement",
            FieldProp::TextString => "textString",
        }
    }

    /// A property by its name here or in AutoCAD (`InsertionPoint`, `Center`, `Circumference`…).
    pub fn parse(s: &str) -> Option<FieldProp> {
        let s = s.trim().to_ascii_lowercase();
        let s = match s.as_str() {
            "coordinates" | "coordinate" | "point" | "insertion" | "insertionpoint" | "center" | "centre" => "position",
            "circumference" => "perimeter",
            "start" => "startpoint",
            "end" => "endpoint",
            "text" | "contents" => "textstring",
            other => other,
        };
        FieldProp::ALL.into_iter().find(|p| p.name().eq_ignore_ascii_case(s))
    }

    /// Whether the property is a point.
    pub fn is_point(self) -> bool {
        matches!(self, FieldProp::Position | FieldProp::StartPoint | FieldProp::EndPoint)
    }
}

/// How a value is written: AutoCAD's field format (`\f "..."`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NumFormat {
    /// Decimals (`%prN`); `None`: the drawing's LUPREC.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub precision: Option<u8>,
    /// Unit conversion (`%ct8[f]`), e.g. 1e-6 for mm² to m².
    pub factor: f64,
    /// Written before and after the value (`%ps[prefix,suffix]`).
    pub prefix: String,
    pub suffix: String,
    /// The coordinates a point shows (`%ptN`): 1 X, 2 Y, 4 Z.
    pub coords: u8,
    /// Zero suppression (`%zsN`): 4 leading, 8 trailing.
    pub zeros: u8,
    /// Decimal separator (`%dsN`, a character code); `None`: a point.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decimal: Option<char>,
    /// Letter case of a text value (`%tcN`): 0 as it is, 1 UPPERCASE, 2 lowercase, 3 First
    /// capital, 4 Title Case (góp ý 16/11 mục 8).
    #[serde(skip_serializing_if = "is_zero")]
    pub text_case: u8,
}

fn is_zero(n: &u8) -> bool {
    *n == 0
}

/// `t` in letter case `case` (see [`NumFormat::text_case`]).
pub fn apply_text_case(t: &str, case: u8) -> String {
    match case {
        1 => t.to_uppercase(),
        2 => t.to_lowercase(),
        3 => {
            let lower = t.to_lowercase();
            let mut c = lower.chars();
            match c.next() {
                Some(f) => f.to_uppercase().chain(c).collect(),
                None => String::new(),
            }
        }
        4 => {
            let mut out = String::with_capacity(t.len());
            let mut start = true;
            for ch in t.chars() {
                if ch.is_whitespace() {
                    start = true;
                    out.push(ch);
                } else if start {
                    out.extend(ch.to_uppercase());
                    start = false;
                } else {
                    out.extend(ch.to_lowercase());
                }
            }
            out
        }
        _ => t.to_string(),
    }
}

impl Default for NumFormat {
    fn default() -> Self {
        NumFormat { precision: None, factor: 1.0, prefix: String::new(), suffix: String::new(), coords: 3, zeros: 0, decimal: None, text_case: 0 }
    }
}

/// Most decimals a field shows.
pub const MAX_FIELD_PRECISION: u8 = 8;

impl NumFormat {
    /// Read an AutoCAD format string (`%lu2%pr3%pt2…`); codes not handled are ignored.
    pub fn from_acad(f: &str) -> NumFormat {
        let mut out = NumFormat::default();
        let mut rest = f;
        while let Some(at) = rest.find('%') {
            rest = &rest[at + 1..];
            let code: String = rest.chars().take(2).collect();
            if code.len() < 2 {
                break;
            }
            rest = &rest[code.len()..];
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            rest = &rest[digits.len()..];
            let n: Option<u32> = digits.parse().ok();
            let bracket = if rest.starts_with('[') {
                let end = rest.find(']').unwrap_or(rest.len());
                let b = rest[1..end].to_string();
                rest = rest.get(end + 1..).unwrap_or("");
                Some(b)
            } else {
                None
            };
            match (code.as_str(), n) {
                ("pr", Some(p)) => out.precision = Some(p.min(u32::from(MAX_FIELD_PRECISION)) as u8),
                ("pt", Some(p)) => out.coords = (p & 7) as u8,
                ("zs", Some(z)) => out.zeros = (z & 12) as u8,
                ("ds", Some(c)) => out.decimal = char::from_u32(c).filter(|c| !c.is_control()),
                ("tc", Some(c)) => out.text_case = c.min(4) as u8,
                ("ct", Some(8)) => {
                    if let Some(f) = bracket.as_deref().and_then(|b| b.trim().parse::<f64>().ok()).filter(|f| f.is_finite() && *f != 0.0) {
                        out.factor = f;
                    }
                }
                ("ps", _) => {
                    if let Some(b) = bracket {
                        let (p, s) = b.split_once(',').unwrap_or((b.as_str(), ""));
                        out.prefix = p.to_string();
                        out.suffix = s.to_string();
                    }
                }
                _ => {}
            }
        }
        if out.coords == 0 {
            out.coords = 3;
        }
        out
    }

    /// `v` written with this format; `luprec` stands for a missing precision.
    pub fn number(&self, v: f64, luprec: u8) -> String {
        let p = usize::from(self.precision.unwrap_or(luprec).min(MAX_FIELD_PRECISION));
        let f = if self.factor.is_finite() { self.factor } else { 1.0 };
        let mut t = format!("{:.p$}", v * f);
        if t.trim_start_matches('-').chars().all(|c| c == '0' || c == '.') {
            t = t.trim_start_matches('-').to_string();
        }
        if self.zeros & 8 != 0 && t.contains('.') {
            t = t.trim_end_matches('0').trim_end_matches('.').to_string();
        }
        if self.zeros & 4 != 0 {
            if let Some(r) = t.strip_prefix("0.") {
                t = format!(".{r}");
            } else if let Some(r) = t.strip_prefix("-0.") {
                t = format!("-.{r}");
            }
        }
        if let Some(c) = self.decimal {
            t = t.replace('.', &c.to_string());
        }
        t
    }

    /// A value written with this format, prefix and suffix included.
    pub fn show(&self, v: &FieldValue, luprec: u8) -> String {
        let body = match v {
            FieldValue::Number(n) => self.number(*n, luprec),
            FieldValue::Point(p) => {
                let parts: Vec<String> =
                    p.iter().enumerate().filter(|(i, _)| self.coords & (1 << i) != 0).map(|(_, c)| self.number(*c, luprec)).collect();
                parts.join(", ")
            }
            FieldValue::Text(t) => apply_text_case(t, self.text_case),
        };
        format!("{}{}{}", self.prefix, body, self.suffix)
    }

    /// A value as a number in a formula: a point's one coordinate shown, a text read as a number
    /// (`+3.900`, `±0.000`, `3,9`).
    pub fn as_number(&self, v: &FieldValue) -> Option<f64> {
        let f = if self.factor.is_finite() { self.factor } else { 1.0 };
        match v {
            FieldValue::Number(n) => Some(n * f),
            FieldValue::Point(p) => {
                let mut picked = p.iter().enumerate().filter(|(i, _)| self.coords & (1 << i) != 0);
                let one = picked.next()?.1;
                picked.next().is_none().then_some(one * f)
            }
            FieldValue::Text(t) => parse_number(t),
        }
    }
}

/// A number written in a text: `+3.900`, `±0.000`, `-1,25`, `12.5 m`.
pub fn parse_number(t: &str) -> Option<f64> {
    let t = t.trim().trim_start_matches('±').trim_start_matches("%%p").trim_start_matches("%%P");
    let num: String = t.chars().take_while(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | ',')).collect();
    let num = num.replace(',', ".");
    num.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// One value of a field.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FieldNode {
    /// A property of an object ([`SELF`]: the block reference holding the attribute).
    #[serde(rename_all = "camelCase")]
    Prop {
        object: Handle,
        prop: FieldProp,
        #[serde(default)]
        format: NumFormat,
    },
    /// The text of an attribute of a block reference ([`SELF`]: the one holding the field).
    #[serde(rename_all = "camelCase")]
    Attrib {
        insert: Handle,
        tag: String,
        /// Letter case, prefix and suffix of the text shown.
        #[serde(default)]
        format: NumFormat,
    },
    /// A formula: numbers, `+ - * / ^`, parentheses and `%<\_FldIdx n>%` for the value of
    /// `nodes[n]`.
    #[serde(rename_all = "camelCase")]
    Expr {
        expr: String,
        nodes: Vec<FieldNode>,
        #[serde(default)]
        format: NumFormat,
    },
}

/// A field: `template` with `%<\_FldIdx n>%` where the text of `nodes[n]` goes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Field {
    pub template: String,
    pub nodes: Vec<FieldNode>,
    /// The text the field last wrote on its host; when the host's text is something else, it
    /// was edited by hand and the field is dropped (as AutoCAD turns it into plain text). Not
    /// stored in files: reading sets it from the text.
    #[serde(skip)]
    pub shown: String,
}

impl Field {
    /// The field showing one value.
    pub fn single(node: FieldNode) -> Field {
        Field { template: format!("{FIELD_INDEX}0>%"), nodes: vec![node], shown: String::new() }
    }

    /// The field showing one object property.
    pub fn simple(object: Handle, prop: FieldProp, format: NumFormat) -> Field {
        Field { template: format!("{FIELD_INDEX}0>%"), nodes: vec![FieldNode::Prop { object, prop, format }], shown: String::new() }
    }

    /// Whether the field reads only the block reference holding it ([`SELF`]): such a field
    /// still means the same once pasted into another drawing.
    pub fn reads_only_self(&self) -> bool {
        fn only(n: &FieldNode) -> bool {
            match n {
                FieldNode::Prop { object, .. } => *object == SELF,
                FieldNode::Attrib { insert, .. } => *insert == SELF,
                FieldNode::Expr { nodes, .. } => nodes.iter().all(only),
            }
        }
        self.nodes.iter().all(only)
    }

    /// The template with the n-th of `texts` in place of each `%<\_FldIdx n>%` (`####` for a
    /// missing one).
    pub fn fill(template: &str, texts: &[String]) -> String {
        let mut out = String::new();
        let mut rest = template;
        while let Some(at) = rest.find(FIELD_INDEX) {
            out.push_str(&rest[..at]);
            let after = &rest[at + FIELD_INDEX.len()..];
            let Some(end) = after.find(">%") else {
                rest = &rest[at..];
                break;
            };
            match after[..end].trim().parse::<usize>().ok().and_then(|n| texts.get(n)) {
                Some(t) => out.push_str(t),
                None => out.push_str("####"),
            }
            rest = &after[end + 2..];
        }
        out.push_str(rest);
        out
    }
}

/// A value of an object property.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldValue {
    Number(f64),
    Point([f64; 3]),
    Text(String),
}

/// Work out a formula: numbers, `+ - * / ^`, parentheses and `%<\_FldIdx n>%` for `args[n]`;
/// `None` when it can't be read or a value it needs is missing.
pub fn eval_expr(expr: &str, args: &[Option<f64>]) -> Option<f64> {
    let mut p = ExprParser { s: expr.as_bytes(), i: 0, args, depth: 0 };
    let v = p.sum()?;
    p.space();
    (p.i == p.s.len() && v.is_finite()).then_some(v)
}

struct ExprParser<'a> {
    s: &'a [u8],
    i: usize,
    args: &'a [Option<f64>],
    depth: usize,
}

impl ExprParser<'_> {
    fn space(&mut self) {
        while self.s.get(self.i).is_some_and(u8::is_ascii_whitespace) {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: u8) -> bool {
        self.space();
        if self.s.get(self.i) == Some(&c) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn sum(&mut self) -> Option<f64> {
        let mut v = self.product()?;
        loop {
            if self.eat(b'+') {
                v += self.product()?;
            } else if self.eat(b'-') {
                v -= self.product()?;
            } else {
                return Some(v);
            }
        }
    }
    fn product(&mut self) -> Option<f64> {
        let mut v = self.power()?;
        loop {
            if self.eat(b'*') {
                v *= self.power()?;
            } else if self.eat(b'/') {
                v /= self.power()?;
            } else {
                return Some(v);
            }
        }
    }
    fn power(&mut self) -> Option<f64> {
        let b = self.unary()?;
        if self.eat(b'^') { Some(b.powf(self.power()?)) } else { Some(b) }
    }
    fn unary(&mut self) -> Option<f64> {
        self.depth += 1;
        if self.depth > 256 {
            return None;
        }
        let v = if self.eat(b'-') {
            self.unary().map(|v| -v)
        } else if self.eat(b'+') {
            self.unary()
        } else {
            self.atom()
        };
        self.depth -= 1;
        v
    }
    fn atom(&mut self) -> Option<f64> {
        self.space();
        if self.eat(b'(') {
            let v = self.sum()?;
            return self.eat(b')').then_some(v);
        }
        let rest = std::str::from_utf8(self.s.get(self.i..)?).ok()?;
        if let Some(after) = rest.strip_prefix(FIELD_INDEX) {
            let end = after.find(">%")?;
            let n: usize = after[..end].trim().parse().ok()?;
            self.i += FIELD_INDEX.len() + end + 2;
            return *self.args.get(n)?;
        }
        let len = rest.bytes().take_while(|c| c.is_ascii_digit() || *c == b'.').count();
        let mut end = len;
        // An exponent: 1e-006.
        if len > 0 && matches!(rest.as_bytes().get(len), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(rest.as_bytes().get(len + 1), Some(b'+' | b'-')));
            let digits = rest.bytes().skip(len + 1 + sign).take_while(u8::is_ascii_digit).count();
            if digits > 0 {
                end = len + 1 + sign + digits;
            }
        }
        let v: f64 = rest.get(..end)?.parse().ok()?;
        self.i += end;
        Some(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_case_formats() {
        let v = FieldValue::Text("mặt BẰNG rải thép".into());
        let show = |c: u8| NumFormat { text_case: c, ..NumFormat::default() }.show(&v, 4);
        assert_eq!(show(0), "mặt BẰNG rải thép");
        assert_eq!(show(1), "MẶT BẰNG RẢI THÉP");
        assert_eq!(show(2), "mặt bằng rải thép");
        assert_eq!(show(3), "Mặt bằng rải thép");
        assert_eq!(show(4), "Mặt Bằng Rải Thép");
        assert_eq!(NumFormat::from_acad("%tc3").text_case, 3);
        assert_eq!(NumFormat::from_acad("%tc9").text_case, 4);
        // Fields kept before text cases read the same.
        let old: FieldNode = serde_json::from_str(r#"{"kind":"attrib","insert":0,"tag":"A"}"#).unwrap_or(FieldNode::Expr {
            expr: String::new(),
            nodes: Vec::new(),
            format: NumFormat::default(),
        });
        assert!(matches!(old, FieldNode::Attrib { ref format, .. } if format.text_case == 0), "{old:?}");
    }

    #[test]
    fn autocad_formats_are_read_and_applied() {
        let f = NumFormat::from_acad("%lu2%pt2%pr3");
        assert_eq!((f.precision, f.coords), (Some(3), 2));
        assert_eq!(f.show(&FieldValue::Point([-51070.4056, 80429.37961, 0.0]), 4), "80429.380");
        let f = NumFormat::from_acad("%lu2%ct8[0.001]");
        assert_eq!(f.show(&FieldValue::Number(3900.0), 4), "3.9000");
        let f = NumFormat::from_acad("%lu2%pr2%ps[Ai: ,]");
        assert_eq!(f.show(&FieldValue::Number(-0.2), 4), "Ai: -0.20");
        let f = NumFormat::from_acad("%lu2%pr2%zs12%ds44");
        assert_eq!(f.show(&FieldValue::Number(0.5), 4), ",5");
        assert_eq!(f.show(&FieldValue::Number(-0.001), 4), "0");
        let f = NumFormat::from_acad("%lu2%ct8[1e-006]%pr3");
        assert_eq!(f.show(&FieldValue::Number(12_345_678.0), 4), "12.346");
    }

    #[test]
    fn formulas_and_templates() {
        let i = |n: usize| format!("{FIELD_INDEX}{n}>%");
        let e = format!("({}+({}-{}))", i(0), i(1), i(2));
        assert_eq!(eval_expr(&e, &[Some(3.9), Some(1000.0), Some(400.0)]), Some(603.9));
        assert!((eval_expr(&format!("{}-{}/100", i(0), i(1)), &[Some(1.0), Some(120.0)]).unwrap() + 0.2).abs() < 1e-12);
        assert!((eval_expr("2^3*-1e-1", &[]).unwrap() + 0.8).abs() < 1e-12);
        assert_eq!(eval_expr(&e, &[Some(1.0), None, Some(1.0)]), None);
        assert_eq!(eval_expr("(1+", &[]), None);
        assert_eq!(Field::fill(&format!("+{}x{}", i(0), i(1)), &["3.900".into()]), "+3.900x####");
        assert_eq!(parse_number("±0.000"), Some(0.0));
        assert_eq!(parse_number("+3,90 m"), Some(3.9));
        assert_eq!(FieldProp::parse("InsertionPoint"), Some(FieldProp::Position));
        assert_eq!(FieldProp::parse("EndPoint"), Some(FieldProp::EndPoint));
    }
}
