//! The line the panel adds to the user's next message when an underlay is placed: where the
//! picture lies and its scale, so the assistant can draw over it. The model reads it, so it is
//! Vietnamese in every interface language.

use cadcraft_engine::UnderlayDone;

/// The drawing's unit as the line names it, from its INSUNITS.
pub(super) fn unit_name(insunits: i64) -> &'static str {
    match insunits {
        1 => "in",
        2 => "ft",
        4 => "mm",
        5 => "cm",
        6 => "m",
        _ => "đơn vị",
    }
}

/// `value` rounded to `decimals` places, with trailing zeros and a trailing point removed.
fn number(value: f64, decimals: usize) -> String {
    let text = format!("{value:.decimals$}");
    let text = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { text.as_str() };
    if text == "-0" { "0".to_owned() } else { text.to_owned() }
}

/// `Ảnh nền {name}: góc dưới trái (x, y), rộng w × cao h {unit}, 1 px = s {unit}.`, with
/// `, xoay r°` before the period when the picture is turned.
pub fn underlay_line(done: &UnderlayDone, unit: &str) -> String {
    let (x, y) = (number(done.insert.x, 1), number(done.insert.y, 1));
    let (width, height) = (number(done.width, 1), number(done.height, 1));
    let pixel = number(done.units_per_pixel, 3);
    let turned = if done.rotation_deg.abs() >= 0.05 { format!(", xoay {}°", number(done.rotation_deg, 1)) } else { String::new() };
    format!("Ảnh nền {}: góc dưới trái ({x}, {y}), rộng {width} × cao {height} {unit}, 1 px = {pixel} {unit}{turned}.", done.name)
}

#[cfg(test)]
mod tests {
    use cadcraft_engine::UnderlayDone;
    use cadcraft_engine::geom::Vec2;

    use super::*;

    fn plan(rotation_deg: f64) -> UnderlayDone {
        UnderlayDone {
            handle: "2A".into(),
            name: "plan.png".into(),
            insert: Vec2::new(0.0, 0.0),
            width: 12000.0,
            height: 8000.0,
            units_per_pixel: 6.25,
            rotation_deg,
            calibrated: true,
        }
    }

    #[test]
    fn underlay_line_reads_like_the_design() {
        assert_eq!(underlay_line(&plan(0.0), "mm"), "Ảnh nền plan.png: góc dưới trái (0, 0), rộng 12000 × cao 8000 mm, 1 px = 6.25 mm.");
        assert!(underlay_line(&plan(15.0), "mm").ends_with("1 px = 6.25 mm, xoay 15°."));
    }

    #[test]
    fn numbers_drop_trailing_zeros_and_negative_zero() {
        let done = UnderlayDone { insert: Vec2::new(-0.04, 1234.56), units_per_pixel: 0.1, rotation_deg: 0.04, ..plan(0.0) };
        assert_eq!(underlay_line(&done, "m"), "Ảnh nền plan.png: góc dưới trái (0, 1234.6), rộng 12000 × cao 8000 m, 1 px = 0.1 m.");
    }

    #[test]
    fn unit_names() {
        assert_eq!(unit_name(4), "mm");
        assert_eq!(unit_name(6), "m");
        assert_eq!(unit_name(0), "đơn vị");
    }
}
