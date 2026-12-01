//! Boxes wide enough for their text. LPC's forms (VD, VC, SS, RTS, PRS) gave each box room for a
//! few digits, so a longer value ("COTMAI", "11700", "Tầng mái", a sample bar's name) was cut off,
//! and a table's boxes were narrower than their column headers, which then ran together.

use egui::{Color32, TextStyle, Ui};

/// `text`'s width in the body font.
pub fn text(ui: &Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.to_owned(), TextStyle::Body.resolve(ui.style()), Color32::WHITE).size().x
}

fn longest<'a>(ui: &Ui, values: impl IntoIterator<Item = &'a str>) -> f32 {
    values.into_iter().map(|v| text(ui, v)).fold(0.0, f32::max)
}

/// A single-line box's width showing the longest of `values` whole: at least `min`, and at least
/// `header`'s width so a table's boxes fill their column under the header.
pub fn edit<'a>(ui: &Ui, header: &str, values: impl IntoIterator<Item = &'a str>, min: f32) -> f32 {
    // TextEdit's margin (4 each side) and room for the caret.
    min.max(text(ui, header)).max(longest(ui, values) + 12.0)
}

/// A combo box's width showing the longest of `items` whole next to its arrow (see [`edit`]).
pub fn combo<'a>(ui: &Ui, header: &str, items: impl IntoIterator<Item = &'a str>, min: f32) -> f32 {
    let s = ui.spacing();
    let chrome = s.icon_width + s.icon_spacing + 2.0 * s.button_padding.x + 2.0;
    min.max(text(ui, header)).max(longest(ui, items) + chrome)
}

/// A single-line box `min` wide, wider when its text needs it.
pub fn line(ui: &mut Ui, value: &mut String, min: f32) -> egui::Response {
    let w = edit(ui, "", [value.as_str()], min);
    ui.add(egui::TextEdit::singleline(value).desired_width(w).min_size(egui::vec2(w, 0.0)))
}
