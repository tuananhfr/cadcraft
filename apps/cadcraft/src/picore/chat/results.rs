//! Result files of the chat on disk (PIH V06 B3): `<temp>\UbotCAD-picore\pi-results\<file id>\<name>`, beside the B2
//! downloads ([`super::super::files::TEMP_FOLDER`]). A file over 50 MiB comes down there and stays; a smaller one is
//! written there from its checked bytes when "Mở ngay" needs a path. The folder and file names never come from pi-core
//! as they are: the id must be a plain id, and the name is cut to a safe last part.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The folder of the chat's result files.
pub fn root() -> PathBuf {
    std::env::temp_dir().join(super::super::files::TEMP_FOLDER).join("pi-results")
}

/// The longest id used as a folder name.
const MAX_ID_CHARS: usize = 128;
/// The longest file name kept, with its extension.
const MAX_NAME_CHARS: usize = 120;
/// An extension longer than this is not kept whole when a name is cut.
const MAX_EXTENSION_CHARS: usize = 16;
/// The name of a file whose own name has nothing left.
const FALLBACK_NAME: &str = "ket-qua";
/// Names Windows keeps for devices, whatever the extension.
const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5",
    "LPT6", "LPT7", "LPT8", "LPT9",
];

/// `id` when it can name a folder: 1 to 128 of `A-Z a-z 0-9 _ -`.
pub fn safe_id(id: &str) -> Option<&str> {
    let plain = !id.is_empty() && id.len() <= MAX_ID_CHARS && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    plain.then_some(id)
}

/// A file name that stays in its folder on every system: the last part of `name` (after `/` or `\`), without
/// `: * ? " < > |` or control characters, without trailing dots and spaces, not a Windows device name, not empty, at
/// most 120 characters with its extension kept.
pub fn safe_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let cleaned: String = last.chars().filter(|c| !c.is_control() && !matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|')).collect();
    let mut name = cleaned.trim().trim_end_matches(['.', ' ']).trim_start_matches('.').to_owned();
    if name.is_empty() {
        name = FALLBACK_NAME.to_owned();
    }
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    if RESERVED.iter().any(|reserved| reserved.eq_ignore_ascii_case(stem)) {
        name = format!("_{name}");
    }
    if name.chars().count() > MAX_NAME_CHARS {
        let extension = name.rsplit_once('.').map(|(_, extension)| extension).filter(|e| e.chars().count() <= MAX_EXTENSION_CHARS && !e.is_empty());
        name = match extension {
            Some(extension) => {
                let keep = MAX_NAME_CHARS - 1 - extension.chars().count();
                let stem: String = name.chars().take(keep).collect();
                format!("{}.{extension}", stem.trim_end_matches(['.', ' ']))
            }
            None => name.chars().take(MAX_NAME_CHARS).collect::<String>().trim_end_matches(['.', ' ']).to_owned(),
        };
    }
    name
}

/// Where file `id` named `name` goes under `root`; `None` for an id that cannot name a folder.
pub fn path_of(root: &Path, id: &str, name: &str) -> Option<PathBuf> {
    Some(root.join(safe_id(id)?).join(safe_name(name)))
}

/// A downloaded file as it was checked: its length and when it was last written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    pub len: u64,
    pub modified: Option<SystemTime>,
}

impl Checked {
    pub fn of(path: &Path) -> Option<Checked> {
        let meta = std::fs::metadata(path).ok()?;
        Some(Checked { len: meta.len(), modified: meta.modified().ok() })
    }

    /// The file at `path` is still the one checked: same length, not written since.
    pub fn still(&self, path: &Path) -> bool {
        Checked::of(path).as_ref() == Some(self)
    }
}

/// File `id`'s checked `bytes` at its place under `root`: a copy already there is used when it has the same bytes,
/// else they are written (through a temp file, so a half-written copy is never left under the name).
pub fn local_copy(root: &Path, id: &str, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let path = path_of(root, id, name).ok_or("Mã tệp từ pi-core không hợp lệ.")?;
    let same = std::fs::metadata(&path).is_ok_and(|meta| meta.is_file() && meta.len() == bytes.len() as u64)
        && std::fs::read(&path).is_ok_and(|there| there == bytes);
    if same {
        return Ok(path);
    }
    let folder = path.parent().ok_or("Mã tệp từ pi-core không hợp lệ.")?;
    std::fs::create_dir_all(folder).map_err(|e| format!("Không ghi được tệp vào thư mục tạm ({e})."))?;
    let part = folder.join(format!(".{}.part", std::process::id()));
    let written = std::fs::write(&part, bytes).and_then(|()| std::fs::rename(&part, &path));
    if let Err(error) = written {
        let _ = std::fs::remove_file(&part);
        return Err(format!("Không ghi được tệp vào thư mục tạm ({error})."));
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_ids_name_a_folder() {
        assert_eq!(safe_id("f_1-A9"), Some("f_1-A9"));
        for bad in ["", "..", "a/b", r"a\b", "a.b", "a b", "ä", &"x".repeat(129)] {
            assert_eq!(safe_id(bad), None, "{bad}");
        }
    }

    #[test]
    fn names_are_cut_to_a_safe_last_part() {
        assert_eq!(safe_name(r"..\..\evil.exe"), "evil.exe");
        assert_eq!(safe_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_name("CON.txt"), "_CON.txt");
        assert_eq!(safe_name("lpt9"), "_lpt9");
        assert_eq!(safe_name("a:b?.pdf"), "ab.pdf");
        assert_eq!(safe_name("x<y>|\"*\u{7}.dwg"), "xy.dwg");
        assert_eq!(safe_name("Mặt bằng tầng 1.dwg"), "Mặt bằng tầng 1.dwg");
        assert_eq!(safe_name("bao-cao.pdf. . "), "bao-cao.pdf");
        assert_eq!(safe_name(""), FALLBACK_NAME);
        assert_eq!(safe_name(".."), FALLBACK_NAME);
        assert_eq!(safe_name("a/"), FALLBACK_NAME);
        let long = format!("{}.pdf", "ạ".repeat(296));
        let cut = safe_name(&long);
        assert_eq!(cut.chars().count(), MAX_NAME_CHARS);
        assert!(cut.ends_with(".pdf") && cut.starts_with('ạ'), "{cut}");
        let no_extension = safe_name(&"b".repeat(300));
        assert_eq!(no_extension, "b".repeat(MAX_NAME_CHARS));
        assert_eq!(path_of(Path::new("r"), "f1", r"..\x.pdf"), Some(Path::new("r").join("f1").join("x.pdf")));
        assert_eq!(path_of(Path::new("r"), "..", "x.pdf"), None);
    }

    #[test]
    fn a_local_copy_is_reused_only_while_it_matches() {
        let root = std::env::temp_dir().join(format!("ubotcad-pi-results-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let path = local_copy(&root, "f1", "../bao-cao.pdf", b"%PDF-1").unwrap();
        assert_eq!(path, root.join("f1").join("bao-cao.pdf"));
        assert_eq!(std::fs::read(&path).unwrap(), b"%PDF-1");
        let checked = Checked::of(&path).unwrap();
        assert!(checked.still(&path));
        assert_eq!(local_copy(&root, "f1", "bao-cao.pdf", b"%PDF-1").unwrap(), path, "the same bytes are used again");
        assert!(checked.still(&path), "and not written again");
        std::fs::write(&path, b"%PDF-X").unwrap();
        assert_eq!(local_copy(&root, "f1", "bao-cao.pdf", b"%PDF-1").unwrap(), path);
        assert_eq!(std::fs::read(&path).unwrap(), b"%PDF-1", "a changed copy is written again");
        std::fs::write(&path, b"short").unwrap();
        assert!(!checked.still(&path));
        assert!(local_copy(&root, "../f1", "x.pdf", b"x").is_err());
        let left: Vec<_> = std::fs::read_dir(root.join("f1")).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name()).collect();
        assert_eq!(left, ["bao-cao.pdf"], "no temp file left");
        let _ = std::fs::remove_dir_all(&root);
    }
}
