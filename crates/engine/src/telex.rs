//! A command name or keyword typed while Vietnamese typing is on (Unikey, EVKey: Telex or VNI).
//!
//! Those programs are not input methods the window can turn off: they watch the keyboard and
//! replace what was typed. With Telex, MIRROR arrives as `MỈROR` (the R after I is the hỏi tone),
//! `Yes` as `Yé`, DDEDIT as `ĐEDIT`; with VNI a digit after a vowel becomes a tone. Master V3
//! V3-IN-09: the command must not be rewritten by the typing program.
//!
//! [`recover`] finds the names the typed word could have been: each Vietnamese letter stands for
//! its plain letter plus one key per mark (tone, and the shape of ă â ê ô ơ ư đ), and those keys
//! are Telex's (`s f r x j w z`, a doubled `a e o d`) or VNI's digits. A name matches when the
//! typed word, with its marks taken off, is that name with exactly that many such keys removed.
//! Nothing is guessed from similarity: only these deterministic rewrites are undone.

/// Words longer than this are not looked at (no command name is this long).
pub const MAX_WORD: usize = 64;

/// The six tones of each vowel (none, sắc, huyền, hỏi, ngã, nặng), and its plain letter and
/// whether its shape took a key.
const VOWELS: &[(&str, char, u8)] = &[
    ("aáàảãạ", 'a', 0),
    ("ăắằẳẵặ", 'a', 1),
    ("âấầẩẫậ", 'a', 1),
    ("eéèẻẽẹ", 'e', 0),
    ("êếềểễệ", 'e', 1),
    ("iíìỉĩị", 'i', 0),
    ("oóòỏõọ", 'o', 0),
    ("ôốồổỗộ", 'o', 1),
    ("ơớờởỡợ", 'o', 1),
    ("uúùủũụ", 'u', 0),
    ("ưứừửữự", 'u', 1),
    ("yýỳỷỹỵ", 'y', 0),
];

/// Keys a typing program turns into marks.
fn is_mark_key(c: char) -> bool {
    matches!(c, 's' | 'f' | 'r' | 'x' | 'j' | 'w' | 'z' | 'a' | 'e' | 'o' | 'd' | '1'..='9')
}

/// What one typed character can stand for: (plain letter, keys its marks took). `None` for a
/// character that is neither ASCII nor a Vietnamese letter.
fn readings(c: char) -> Option<Vec<(char, usize)>> {
    let lower = c.to_lowercase().next().unwrap_or(c);
    if lower.is_ascii() {
        return Some(vec![(lower, 0)]);
    }
    if lower == 'đ' {
        return Some(vec![('d', 1)]);
    }
    for (forms, plain, shape) in VOWELS {
        if let Some(tone) = forms.chars().position(|f| f == lower) {
            let marks = usize::from(*shape) + usize::from(tone > 0);
            let mut out = vec![(*plain, marks)];
            // Telex turns a lone `w` into ư (WBLOCK typed as ƯBLOCK).
            if *plain == 'u' && *shape == 1 {
                out.push(('w', usize::from(tone > 0)));
            }
            return Some(out);
        }
    }
    None
}

/// Whether `name` (lowercase ASCII) is what `typed` was before a typing program changed it.
///
/// Each typed character takes the next name character as its plain letter. Its marks must be
/// paid by removing as many mark keys from the name, anywhere (Telex puts a tone typed at the end
/// of a syllable on its vowel). A doubled mark key (`rr`, `ss`) is how Telex types the letter
/// itself after undoing a mark, so one of the pair may also go for free: MIRROR comes out as
/// `MIRỎ`.
fn matches(typed: &[Vec<(char, usize)>], name: &[char]) -> bool {
    let n = typed.len();
    let m = name.len();
    let most: usize = typed.iter().map(|r| r.iter().map(|(_, k)| *k).max().unwrap_or(0)).sum();
    if m < n || m > 2 * n + most {
        return false;
    }
    let limit = i64::try_from(m).unwrap_or(i64::MAX);
    // (typed used, name used, marks owed minus mark keys removed)
    let mut seen = std::collections::HashSet::new();
    let mut stack = vec![(0usize, 0usize, 0i64)];
    while let Some((i, j, balance)) = stack.pop() {
        if balance.abs() > limit || !seen.insert((i, j, balance)) {
            continue;
        }
        if i == n && j == m {
            if balance == 0 {
                return true;
            }
            continue;
        }
        if let Some(&c) = name.get(j)
            && is_mark_key(c)
        {
            stack.push((i, j + 1, balance - 1));
            if name.get(j + 1) == Some(&c) {
                stack.push((i, j + 1, balance));
            }
        }
        if let (Some(options), Some(&c)) = (typed.get(i), name.get(j)) {
            for &(plain, marks) in options {
                if plain == c {
                    stack.push((i + 1, j + 1, balance + i64::try_from(marks).unwrap_or(0)));
                }
            }
        }
    }
    false
}

/// The names in `candidates` (lowercase ASCII) that `typed` could have been before Vietnamese
/// typing rewrote it; empty when `typed` has no Vietnamese letter or matches none.
pub fn recover<'a>(typed: &str, candidates: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    if typed.is_ascii() || typed.chars().count() > MAX_WORD {
        return Vec::new();
    }
    let Some(read): Option<Vec<Vec<(char, usize)>>> = typed.chars().map(readings).collect() else {
        return Vec::new();
    };
    let mut out: Vec<&str> = Vec::new();
    for name in candidates {
        if name.len() > MAX_WORD || !name.is_ascii() || out.contains(&name) {
            continue;
        }
        let chars: Vec<char> = name.chars().map(|c| c.to_ascii_lowercase()).collect();
        if matches(&read, &chars) {
            out.push(name);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::recover;

    const NAMES: &[&str] = &["mirror", "mi", "line", "ddedit", "erase", "wblock", "move", "offset", "yes", "no", "dd", "3dorbit", "copy"];

    #[test]
    fn telex_rewrites_are_undone() {
        assert_eq!(recover("MỈROR", NAMES.iter().copied()), vec!["mirror"]);
        assert_eq!(recover("MIRỎ", NAMES.iter().copied()), vec!["mirror"]);
        assert_eq!(recover("ĐEDIT", NAMES.iter().copied()), vec!["ddedit"]);
        assert_eq!(recover("ƯBLOCK", NAMES.iter().copied()), vec!["wblock"]);
        assert_eq!(recover("Yé", NAMES.iter().copied()), vec!["yes"]);
        assert_eq!(recover("Đ", NAMES.iter().copied()), vec!["dd"]);
    }

    #[test]
    fn vni_digits_are_undone() {
        // VNI: o6 = ô, a1 = á.
        assert_eq!(recover("MÔVE", ["mo6ve"]), vec!["mo6ve"]);
    }

    #[test]
    fn plain_text_and_strangers_are_left_alone() {
        assert!(recover("MIRROR", NAMES.iter().copied()).is_empty());
        assert!(recover("Ωmega", NAMES.iter().copied()).is_empty());
        assert!(recover("NGƯỜI", NAMES.iter().copied()).is_empty());
        assert!(recover(&"ă".repeat(200), NAMES.iter().copied()).is_empty());
    }
}
