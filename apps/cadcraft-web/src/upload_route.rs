//! Upload routing stays independent of browser APIs so workspace files cannot become drawings.

use cadcraft_engine::cmd::file::base64_encode;
use cadcraft_ui_egui::CadApp;
use cadcraft_ui_egui::wsprofile::store::MAX_SET_BYTES;
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Purpose {
    Drawing,
    Workspace,
    /// An AutoLISP file for Load Application; it still goes through the review prompt.
    Lisp,
    /// The file for xref `name` of drawing `doc` (its uid), loaded into it rather than opened.
    Xref {
        doc: u64,
        name: String,
    },
    /// A plot style table (.ctb, .stb or ours) for the Plot Style Manager.
    PlotStyle,
    /// A template or drawing whose layouts LAYOUT Template copies in (not opened).
    LayoutTemplate,
    /// A PNG or JPEG picture IMAGEATTACH places (picked or pasted).
    Image,
    /// A `.lin` file for the Linetype Manager: its linetypes to choose from.
    Linetype,
    /// A `.pat` file for the Hatch dialog: its patterns join the pattern list.
    Pattern,
}

pub fn accept(purpose: &Purpose) -> &'static str {
    match purpose {
        Purpose::Drawing => ".dxf,.dwg",
        Purpose::Workspace => ".json",
        Purpose::Lisp => ".lsp",
        Purpose::Xref { .. } => ".dwg,.dxf",
        Purpose::PlotStyle => ".ctb,.stb,.json",
        Purpose::LayoutTemplate => ".dwt,.dwg,.dxf",
        Purpose::Image => ".png,.jpg,.jpeg",
        Purpose::Linetype => ".lin",
        Purpose::Pattern => ".pat",
    }
}

pub fn size_error(purpose: &Purpose, name: &str, len: u64) -> Option<String> {
    match purpose {
        Purpose::Drawing | Purpose::Lisp | Purpose::Xref { .. } | Purpose::LayoutTemplate => CadApp::open_size_error(name, len),
        Purpose::Workspace => (len > MAX_SET_BYTES as u64)
            .then(|| cadcraft_ui_egui::tf!("Workspace import: {name} is larger than {limit} bytes", name = name, limit = MAX_SET_BYTES)),
        Purpose::PlotStyle => (len > cadcraft_engine::doc::MAX_TABLE_FILE as u64)
            .then(|| cadcraft_ui_egui::tf!("{name}: the plot style table file is too large", name = name)),
        Purpose::Image => cadcraft_ui_egui::image_attach::size_error(name, len),
        Purpose::Linetype | Purpose::Pattern => (len > MAX_SUPPORT_BYTES)
            .then(|| cadcraft_ui_egui::tf!("{name}: the file is larger than {limit} MB", name = name, limit = MAX_SUPPORT_BYTES >> 20)),
    }
}

/// The largest `.lin` or `.pat` file read (the engine's limit for support files).
const MAX_SUPPORT_BYTES: u64 = 8 << 20;

pub fn route(purpose: &Purpose, name: &str, bytes: &[u8]) -> Result<(String, Value), String> {
    if let Some(error) = size_error(purpose, name, bytes.len() as u64) {
        return Err(error);
    }
    match purpose {
        Purpose::Drawing => Ok(("open".into(), json!({ "name": name, "data": base64_encode(bytes) }))),
        // The picker's filter is only a hint: "All files" must not turn Load Application into OPEN.
        Purpose::Lisp if !cadcraft_ui_egui::is_lisp_file(name) && !cadcraft_ui_egui::is_dcl_file(name) => {
            Err(cadcraft_ui_egui::tf!("APPLOAD: {name} is not an AutoLISP (.lsp) file", name = name).to_string())
        }
        Purpose::Lisp => Ok(("appload".into(), json!({ "name": name }))),
        // The bytes go to `CadApp::attach_xref_file` as they are: no base64 copy of a large DWG.
        Purpose::Xref { doc, name: xref } => Ok(("xref.file".into(), json!({ "doc": doc, "xref": xref, "file": name }))),
        Purpose::LayoutTemplate => Ok(("layout.import".into(), json!({ "name": name, "data": base64_encode(bytes) }))),
        Purpose::PlotStyle => Ok(("stylesmanager".into(), json!({ "action": "load", "name": name, "data": base64_encode(bytes) }))),
        // The bytes go to `CadApp::attach_image_bytes` as they are.
        Purpose::Image => Ok(("imageattach".into(), json!({ "name": name }))),
        Purpose::Linetype | Purpose::Pattern => {
            let (ext, id) = if *purpose == Purpose::Pattern { ("pat", "hatch.patterns") } else { ("lin", "linetype") };
            if !std::path::Path::new(name).extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
                return Err(cadcraft_ui_egui::tf!("{name} is not a .{ext} file", name = name, ext = ext).to_string());
            }
            Ok((id.into(), json!({ "name": name, "text": String::from_utf8_lossy(bytes) })))
        }
        Purpose::Workspace => {
            let text = std::str::from_utf8(bytes).map_err(|_| cadcraft_ui_egui::tl!("Workspace import: the file is not UTF-8 text").to_string())?;
            Ok(("preview".into(), json!({ "text": text })))
        }
    }
}

/// A distinct logical filename keeps browser file handles attached to the right drawing.
/// Numbered names are also visible in the tabs when files from different folders share a name.
pub fn distinct_drawing_name<'a>(name: &str, used: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let used: std::collections::HashSet<String> = used.into_iter().map(|s| s.trim().to_lowercase()).collect();
    if !used.contains(&name.trim().to_lowercase()) {
        return Some(name.to_string());
    }
    let (stem, extension) = name.rsplit_once('.').map_or((name, String::new()), |(stem, ext)| (stem, format!(".{ext}")));
    for n in 2..=used.len().saturating_add(2) {
        let candidate = format!("{stem} ({n}){extension}");
        if !used.contains(&candidate.trim().to_lowercase()) {
            return Some(candidate);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_free_browser_drawing_name_is_kept() {
        assert_eq!(super::distinct_drawing_name("plan.dwg", ["other.dwg"]), Some("plan.dwg".into()));
    }

    #[test]
    fn files_with_the_same_name_get_distinct_save_keys_and_tabs() {
        assert_eq!(super::distinct_drawing_name("plan.dxf", ["PLAN.DXF", "plan (2).dxf"]), Some("plan (3).dxf".into()));
        assert_eq!(super::distinct_drawing_name("untitled", ["Untitled"]), Some("untitled (2)".into()));
    }

    use super::*;
    use cadcraft_engine::cmd::file::base64_decode;

    #[test]
    fn web_upload_opens_the_preview() {
        let text = r#"{"schema_version":"1.0.0","name":"Workspace"}"#;
        let (id, params) = route(&Purpose::Workspace, "Workspace.json", text.as_bytes()).unwrap();
        assert_eq!(accept(&Purpose::Workspace), ".json");
        assert_eq!(id, "preview");
        assert_eq!(params, json!({ "text": text }));
        assert!(params.get("path").is_none());
        assert!(params.get("data").is_none());
    }

    #[test]
    fn drawing_upload_is_not_a_workspace() {
        assert_eq!(accept(&Purpose::Drawing), ".dxf,.dwg");
        for name in ["plan.dxf", "plan.dwg", "Workspace.json"] {
            let bytes = b"AC1032\0\xff";
            let (id, params) = route(&Purpose::Drawing, name, bytes).unwrap();
            assert_eq!(id, "open");
            assert_eq!(params["name"], name);
            assert_eq!(base64_decode(params["data"].as_str().unwrap()).unwrap(), bytes);
            assert!(params.get("text").is_none());
        }
    }

    #[test]
    fn workspace_upload_rejects_binary_and_oversize() {
        assert!(route(&Purpose::Workspace, "workspace.json", b"\xff\xfe").is_err());
        assert!(route(&Purpose::Workspace, "workspace.json", &vec![b' '; MAX_SET_BYTES + 1]).is_err());
        assert!(route(&Purpose::Workspace, "workspace.json", &vec![b' '; MAX_SET_BYTES]).is_ok());
        assert!(size_error(&Purpose::Workspace, "workspace.json", u64::MAX).is_some());
    }

    #[test]
    fn lisp_upload_loads_only_lsp_files() {
        assert_eq!(accept(&Purpose::Lisp), ".lsp");
        let (id, params) = route(&Purpose::Lisp, "UBB_PLOT.LSP", b"(princ)").unwrap();
        assert_eq!(id, "appload");
        assert_eq!(params, json!({ "name": "UBB_PLOT.LSP" }));
        for name in ["plan.dxf", "plan.dwg", "notes.txt"] {
            assert!(route(&Purpose::Lisp, name, b"(princ)").is_err(), "{name} is not loaded as LISP");
        }
        assert!(size_error(&Purpose::Lisp, "big.lsp", u64::MAX).is_some());
    }

    #[test]
    fn image_upload_is_placed_not_opened() {
        assert_eq!(accept(&Purpose::Image), ".png,.jpg,.jpeg");
        let (id, params) = route(&Purpose::Image, "image.png", b"\x89PNG").unwrap();
        assert_eq!(id, "imageattach");
        assert_eq!(params, json!({ "name": "image.png" }));
        assert!(size_error(&Purpose::Image, "big.png", 33 << 20).is_some());
    }

    #[test]
    fn plot_style_upload_loads_the_table_and_never_opens_a_drawing() {
        assert_eq!(accept(&Purpose::PlotStyle), ".ctb,.stb,.json");
        let bytes = b"PIAFILEVERSION_2.0,CTBVER1,compress\r\npmzlibcodec\0\xff";
        let (id, params) = route(&Purpose::PlotStyle, "Office.ctb", bytes).unwrap();
        assert_eq!(id, "stylesmanager");
        assert_eq!(params["action"], "load");
        assert_eq!(params["name"], "Office.ctb");
        assert_eq!(base64_decode(params["data"].as_str().unwrap()).unwrap(), bytes);
        assert!(size_error(&Purpose::PlotStyle, "big.ctb", u64::MAX).is_some());
    }

    #[test]
    fn layout_template_upload_imports_layouts_and_never_opens_the_file() {
        assert_eq!(accept(&Purpose::LayoutTemplate), ".dwt,.dwg,.dxf");
        let (id, params) = route(&Purpose::LayoutTemplate, "Sheets.dwt", b"AC1032").unwrap();
        assert_eq!(id, "layout.import");
        assert_eq!(params["name"], "Sheets.dwt");
        assert_eq!(base64_decode(params["data"].as_str().unwrap()).unwrap(), b"AC1032");
        assert!(size_error(&Purpose::LayoutTemplate, "big.dwt", u64::MAX).is_some());
    }

    #[test]
    fn linetype_and_pattern_files_load_their_definitions_and_never_open_a_drawing() {
        assert_eq!(accept(&Purpose::Linetype), ".lin");
        assert_eq!(accept(&Purpose::Pattern), ".pat");
        let (id, params) = route(
            &Purpose::Linetype,
            "LPC.LIN",
            b"*X,x
A,1,-1
",
        )
        .unwrap();
        assert_eq!(
            (id.as_str(), params["text"].as_str()),
            (
                "linetype",
                Some(
                    "*X,x
A,1,-1
"
                )
            )
        );
        let (id, params) = route(
            &Purpose::Pattern,
            "lpc.pat",
            b"*P
0,0,0,0,1
",
        )
        .unwrap();
        assert_eq!(
            (id.as_str(), params["text"].as_str()),
            (
                "hatch.patterns",
                Some(
                    "*P
0,0,0,0,1
"
                )
            )
        );
        assert!(route(&Purpose::Linetype, "plan.dwg", b"AC1032").is_err(), "the picker's All files can't open a drawing here");
        assert!(route(&Purpose::Pattern, "x.lin", b"").is_err());
        assert!(size_error(&Purpose::Pattern, "big.pat", u64::MAX).is_some());
    }

    #[test]
    fn xref_upload_is_loaded_into_its_drawing_not_opened() {
        let purpose = Purpose::Xref { doc: 7, name: "Khung ten A3".into() };
        assert_eq!(accept(&purpose), ".dwg,.dxf");
        let (id, params) = route(&purpose, "frame.dwg", b"AC1032\0\xff").unwrap();
        assert_eq!(id, "xref.file");
        assert_eq!(params, json!({ "doc": 7, "xref": "Khung ten A3", "file": "frame.dwg" }));
        assert!(params.get("data").is_none());
        assert!(size_error(&purpose, "frame.dwg", u64::MAX).is_some(), "the drawing size limits apply");
    }
}
