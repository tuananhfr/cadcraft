//! The order and limits of APPLOAD's browser library ([`crate::lisp_library`]), kept free of
//! browser types so it is tested natively.

/// Most files the library keeps (as the desktop History).
pub const MAX_FILES: usize = cadcraft_ui_egui::appload::RECENT_LISP;
/// Largest LISP source kept as a copy where the browser cannot link to the file.
#[cfg(target_arch = "wasm32")]
pub const MAX_COPY_BYTES: usize = 4 << 20;

/// What the library keeps about one file, besides its link or copy.
#[derive(Clone, Debug, PartialEq)]
pub struct Meta {
    pub name: String,
    pub startup: bool,
    /// When the copy was saved (ms), for a file kept as a copy.
    pub copy_saved_at: Option<f64>,
}

/// The key a file is kept under: its name, case-insensitively.
pub fn key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// A file was loaded through Browse: it moves to the front, keeps its Startup Suite tick, and
/// the oldest files beyond [`MAX_FILES`] are dropped (returned, to be deleted from storage).
pub fn loaded(list: &mut Vec<Meta>, name: &str, copy_saved_at: Option<f64>) -> Vec<Meta> {
    let startup = list.iter().find(|m| key(&m.name) == key(name)).is_some_and(|m| m.startup);
    list.retain(|m| key(&m.name) != key(name));
    list.insert(0, Meta { name: name.to_string(), startup, copy_saved_at });
    if list.len() > MAX_FILES { list.split_off(MAX_FILES) } else { Vec::new() }
}

/// The files of a LISP folder the dialog lists: .lsp and .dcl, sorted by name.
pub fn folder_files(mut names: Vec<String>) -> Vec<String> {
    names.retain(|n| {
        let n = n.to_ascii_lowercase();
        n.ends_with(".lsp") || n.ends_with(".dcl")
    });
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[Meta]) -> Vec<&str> {
        list.iter().map(|m| m.name.as_str()).collect()
    }

    #[test]
    fn a_loaded_file_moves_to_the_front_and_keeps_its_startup_tick() {
        let mut list = Vec::new();
        loaded(&mut list, "a.lsp", None);
        loaded(&mut list, "b.lsp", Some(1.0));
        list[1].startup = true;
        loaded(&mut list, "A.LSP", None);
        assert_eq!(names(&list), ["A.LSP", "b.lsp"]);
        assert!(list[0].startup);
        assert_eq!(list[1].copy_saved_at, Some(1.0));
    }

    #[test]
    fn the_oldest_files_beyond_the_limit_are_dropped() {
        let mut list = Vec::new();
        for i in 0..MAX_FILES {
            assert!(loaded(&mut list, &format!("{i}.lsp"), None).is_empty());
        }
        let dropped = loaded(&mut list, "new.lsp", None);
        assert_eq!(names(&dropped), ["0.lsp"]);
        assert_eq!(list.len(), MAX_FILES);
    }

    #[test]
    fn a_folder_lists_its_lisp_and_dcl_files() {
        let files = folder_files(vec!["b.LSP".into(), "readme.txt".into(), "a.dcl".into(), "c.fas".into()]);
        assert_eq!(files, ["a.dcl", "b.LSP"]);
    }
}
