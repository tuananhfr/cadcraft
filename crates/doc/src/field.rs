//! Fields (FIELD): a TEXT or MTEXT that shows a property of another object — its area,
//! perimeter, length or position — and follows it as the object changes (UbotCAD V5.8.1 #30).
//! The drawing keeps them in [`crate::Drawing::fields`] by the text's handle; the engine works
//! the values out again after each command.

use serde::{Deserialize, Serialize};

use crate::Handle;

/// The object property a field shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FieldProp {
    Area,
    Perimeter,
    Length,
    /// The base point as `X, Y`.
    Position,
    X,
    Y,
    Radius,
    Diameter,
}

impl FieldProp {
    pub const ALL: [FieldProp; 8] = [
        FieldProp::Area,
        FieldProp::Perimeter,
        FieldProp::Length,
        FieldProp::Position,
        FieldProp::X,
        FieldProp::Y,
        FieldProp::Radius,
        FieldProp::Diameter,
    ];

    /// The keyword naming the property (`area`, `perimeter`…).
    pub fn name(self) -> &'static str {
        match self {
            FieldProp::Area => "area",
            FieldProp::Perimeter => "perimeter",
            FieldProp::Length => "length",
            FieldProp::Position => "position",
            FieldProp::X => "x",
            FieldProp::Y => "y",
            FieldProp::Radius => "radius",
            FieldProp::Diameter => "diameter",
        }
    }

    pub fn parse(s: &str) -> Option<FieldProp> {
        let s = s.trim().to_ascii_lowercase();
        let s = match s.as_str() {
            "coordinates" | "coordinate" | "point" | "insertion" => "position",
            "circumference" => "perimeter",
            other => other,
        };
        FieldProp::ALL.into_iter().find(|p| p.name() == s)
    }
}

/// A field of a text: `prefix`, the value of `prop` of `object` times `factor` with `precision`
/// decimals, then `suffix`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Field {
    pub object: Handle,
    pub prop: FieldProp,
    #[serde(default = "two")]
    pub precision: u8,
    /// Unit conversion, e.g. 1e-6 for mm² to m².
    #[serde(default = "one")]
    pub factor: f64,
    #[serde(default)]
    pub prefix: String,
    #[serde(default)]
    pub suffix: String,
}

fn two() -> u8 {
    2
}
fn one() -> f64 {
    1.0
}

impl Field {
    /// Most decimals a field shows.
    pub const MAX_PRECISION: u8 = 8;

    pub fn new(object: Handle, prop: FieldProp) -> Field {
        Field { object, prop, precision: 2, factor: 1.0, prefix: String::new(), suffix: String::new() }
    }

    /// The text shown for a value (`None`: the object or its property is gone, shown `####` as
    /// AutoCAD does).
    pub fn display(&self, value: Option<FieldValue>) -> String {
        let p = usize::from(self.precision.min(Self::MAX_PRECISION));
        let f = if self.factor.is_finite() { self.factor } else { 1.0 };
        let num = |v: f64| {
            let t = format!("{:.p$}", v * f);
            // No "-0.00".
            if t.trim_start_matches('-').chars().all(|c| c == '0' || c == '.') { t.trim_start_matches('-').to_string() } else { t }
        };
        let body = match value {
            Some(FieldValue::Number(v)) => num(v),
            Some(FieldValue::Point(x, y)) => format!("{}, {}", num(x), num(y)),
            None => "####".into(),
        };
        format!("{}{}{}", self.prefix, body, self.suffix)
    }
}

/// A field's value before formatting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FieldValue {
    Number(f64),
    Point(f64, f64),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_formats_with_factor_precision_and_affixes() {
        let mut f = Field::new(Handle(1), FieldProp::Area);
        f.factor = 1e-6;
        f.precision = 3;
        f.prefix = "S = ".into();
        f.suffix = " m²".into();
        assert_eq!(f.display(Some(FieldValue::Number(12_345_678.0))), "S = 12.346 m²");
        assert_eq!(f.display(None), "S = #### m²");
        let p = Field { prop: FieldProp::Position, precision: 1, ..Field::new(Handle(1), FieldProp::Position) };
        assert_eq!(p.display(Some(FieldValue::Point(1.26, -0.01))), "1.3, 0.0");
        assert_eq!(FieldProp::parse(" Coordinates "), Some(FieldProp::Position));
    }
}
