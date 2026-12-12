//! A PDF dropped on the window (or opened with the app) starts PDFIMPORT on the drawing in view
//! (PIH V06: it said "unsupported file type pdf").

use cadcraft_engine::Session;
use cadcraft_engine::cmd::file::{PdfPaths, PdfRun, PdfShape, set_pdf_paths};
use cadcraft_ui_egui::{CadApp, Services};

fn install_reader() {
    set_pdf_paths(|bytes, page| {
        cadcraft_io::pdf_read::read_paths(bytes, page)
            .map(|p| PdfPaths {
                pages: p.pages,
                paths: p
                    .paths
                    .into_iter()
                    .map(|q| PdfShape {
                        circle: q.circle(),
                        arc: q.arc(),
                        points: q.points,
                        bulges: q.bulges,
                        closed: q.closed,
                        color: q.style.color,
                        width: q.style.width,
                        dash: q.style.dash,
                        layer: q.style.layer,
                    })
                    .collect(),
                texts: p
                    .texts
                    .into_iter()
                    .map(|t| PdfRun { value: t.value, at: t.at, height: t.height, rotation: t.rotation, color: t.color, layer: t.layer })
                    .collect(),
                skipped_text: p.skipped_text,
                skipped_images: p.skipped_images,
            })
            .map_err(|e| e.to_string())
    });
}

/// A one-page PDF with a line, written out by hand.
fn pdf() -> Vec<u8> {
    let content = "0 0 m 72 0 l S";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 595 842] >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for o in offsets {
        out.extend(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
    out
}

fn file(name: &str, bytes: &[u8]) -> String {
    let dir = std::env::temp_dir().join(format!("cadcraft-pdf-drop-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path.to_string_lossy().into_owned()
}

fn running(app: &CadApp) -> Option<&'static str> {
    app.session.running.as_ref().map(|r| r.machine.name())
}

#[test]
fn a_dropped_pdf_starts_pdfimport_on_the_drawing_in_view() {
    install_reader();
    let mut session = Session::empty();
    session.new_drawing(true);
    let mut app = CadApp::new(session, Services::default());
    app.open_path(&file("Mặt bằng tầng 1.PDF", &pdf()));
    assert_eq!(running(&app), Some("PDFIMPORT"), "status: {:?}", app.status);
    assert_eq!(app.session.docs.len(), 1, "the PDF is not opened as a drawing of its own");
}

#[test]
fn a_dropped_file_named_pdf_that_is_not_one_says_so() {
    install_reader();
    let mut session = Session::empty();
    session.new_drawing(true);
    let mut app = CadApp::new(session, Services::default());
    app.open_path(&file("hong.pdf", b"not a pdf at all"));
    assert_eq!(running(&app), None);
    let said = app.status.as_ref().map(|(s, _)| s.clone()).unwrap_or_default();
    assert!(said.contains("not a PDF"), "{said}");
    assert!(!said.contains("unsupported"), "{said}");
}
