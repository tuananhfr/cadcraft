//! Which layers hold walls in a drawing the AI did not draw: customers name them in English or
//! Vietnamese, with or without accents (`A-WALL`, `LPC Tuong`, `MODEL TƯỜNG GẠCH`).

use std::collections::BTreeSet;

use cadcraft_doc::Drawing;

use super::super::tag::read_tag;
use super::super::wall;

/// Folded words that make a layer a wall layer.
const WALL_WORDS: [&str; 2] = ["WALL", "TUONG"];

/// Folded words of the layers that sit next to walls without being walls: fills, areas, labels.
const NOT_WALL_WORDS: [&str; 5] = ["HATCH", "PATT", "AREA", "TEXT", "DIM"];

/// The wall layers: `given` as the drawing spells them, else the layers whose name says wall and
/// those of the walls `arch.apply` drew; sorted by name.
pub(crate) fn wall_layers(d: &Drawing, given: Option<&[String]>) -> Vec<String> {
    let names: BTreeSet<String> = match given {
        Some(names) => names.iter().map(|n| d.layer(n).map_or_else(|| n.clone(), |l| l.name.clone())).collect(),
        None => {
            let named = d.layers.iter().map(|l| &l.name).filter(|n| is_wall_name(n)).cloned();
            let tagged = d.model.iter().filter(|e| read_tag(&e.common).is_some_and(|(k, _)| k == wall::KIND)).map(|e| e.common.layer.clone());
            named.chain(tagged).collect()
        }
    };
    names.into_iter().collect()
}

pub(crate) fn is_wall_name(name: &str) -> bool {
    let f = fold(name);
    WALL_WORDS.iter().any(|w| f.contains(w)) && !NOT_WALL_WORDS.iter().any(|w| f.contains(w))
}

/// Base letters of the Vietnamese letters with marks, lower case.
const MARKED: [(char, &str); 7] =
    [('A', "àáảãạăằắẳẵặâầấẩẫậ"), ('E', "èéẻẽẹêềếểễệ"), ('I', "ìíỉĩị"), ('O', "òóỏõọôồốổỗộơờớởỡợ"), ('U', "ùúủũụưừứửữự"), ('Y', "ỳýỷỹỵ"), ('D', "đ")];

/// `s` in upper case without Vietnamese marks (`Tường` → `TUONG`), for tests on names.
pub(crate) fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        // Combining marks of decomposed text.
        if ('\u{300}'..='\u{36f}').contains(&c) {
            continue;
        }
        match MARKED.iter().find(|(_, marked)| marked.contains(c)) {
            Some((base, _)) => out.push(*base),
            None => out.extend(c.to_uppercase()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_takes_off_case_and_marks() {
        assert_eq!(fold("MODEL TƯỜNG GẠCH"), "MODEL TUONG GACH");
        assert_eq!(fold("Đường trục"), "DUONG TRUC");
        assert_eq!(fold("Tu\u{301}o\u{31b}\u{300}ng"), "TUONG");
    }
}
