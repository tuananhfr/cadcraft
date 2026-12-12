//! PDFIMPORT turns the vector paths of a PDF page into lines and polylines on layer `PDF-IMPORT`,
//! placed and scaled, then calibrated as an underlay is.

use cadcraft_engine::cmd::file::{PdfPaths, PdfRun, PdfShape, base64_encode, set_pdf_paths};
use cadcraft_engine::doc::{Entity, EntityKind};
use cadcraft_engine::geom::Vec2;
use cadcraft_engine::remote::{REFUSAL, refusal};
use cadcraft_engine::{PDF_IMPORT_LAYER, Session};
use serde_json::{Value, json};

/// The apps install the PDF reader (io is a lower layer); the tests do the same.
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

/// A one-page 595×842 PDF with an uncompressed content stream and a classic xref table.
fn pdf(content: &str) -> Vec<u8> {
    pdf_with(content, "")
}

/// Helvetica as `/F1`, written in the page's resources.
const HELVETICA: &str = "/Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >>";

/// [`pdf`] with `resources` written in the page's resource dictionary.
fn pdf_with(content: &str, resources: &str) -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 595 842] >>".to_string(),
        format!("<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << {resources} >> >>"),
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

fn metric() -> Session {
    install_reader();
    let mut s = Session::empty();
    s.new_drawing(true);
    s
}

fn import(s: &mut Session, content: &str, extra: Value) -> cadcraft_engine::Result<Value> {
    let mut p = json!({ "data": base64_encode(&pdf(content)) });
    p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    s.execute("pdfimport", &p)
}

fn on_layer(s: &Session) -> Vec<Entity> {
    s.doc().unwrap().model.iter().filter(|e| e.common.layer == PDF_IMPORT_LAYER).map(|e| Entity::clone(e)).collect()
}

fn the_line(s: &Session) -> (Vec2, Vec2) {
    let lines: Vec<_> =
        on_layer(s).into_iter().filter_map(|e| if let EntityKind::Line(l) = e.kind { Some((l.a.xy(), l.b.xy())) } else { None }).collect();
    assert_eq!(lines.len(), 1, "{lines:?}");
    lines[0]
}

const LINE_72PT: &str = "0 0 m 72 0 l S";

#[test]
fn pdfimport_makes_lines_on_its_layer() {
    let mut s = metric();
    let r = import(&mut s, "0 0 m 72 0 l S 0 0 100 50 re S", json!({})).unwrap();
    assert_eq!(PDF_IMPORT_LAYER, "PDF-IMPORT");
    assert_eq!(r["handles"].as_array().unwrap().len(), 2, "{r}");
    assert_eq!(r["paths"], 2, "{r}");
    assert_eq!(r["page"], 1, "{r}");
    assert_eq!(r["pages"], 1, "{r}");
    let entities = on_layer(&s);
    assert_eq!(entities.len(), 2);
    assert_eq!(entities.iter().filter(|e| matches!(e.kind, EntityKind::Line(_))).count(), 1);
    assert_eq!(entities.iter().filter(|e| matches!(&e.kind, EntityKind::LwPolyline(p) if p.closed)).count(), 1);
    assert_eq!(s.doc().unwrap().layer(PDF_IMPORT_LAYER).unwrap().color, cadcraft_color::Color::Index(7));
}

#[test]
fn pdfimport_scale_is_units_per_pdf_millimetre() {
    let mut s = metric();
    import(&mut s, LINE_72PT, json!({ "scale": 100 })).unwrap();
    let (a, b) = the_line(&s);
    assert!((a.dist(b) - 2540.0).abs() < 1e-6, "{a:?} {b:?}");
}

#[test]
fn pdfimport_at_moves_the_page_origin() {
    let mut s = metric();
    import(&mut s, LINE_72PT, json!({ "at": [1000, 500] })).unwrap();
    let (a, _) = the_line(&s);
    assert!(a.near(Vec2::new(1000.0, 500.0), 1e-9), "{a:?}");
}

#[test]
fn pdfimport_of_a_page_whose_text_cannot_be_read_says_so() {
    let mut s = metric();
    let e = import(&mut s, "BT /F1 12 Tf (A) Tj ET", json!({})).unwrap_err().to_string();
    assert!(e.contains("font that can't be read back"), "{e}");
    assert_eq!(s.doc().unwrap().model.iter().count(), 0, "nothing drawn");
}

#[test]
fn pdfimport_of_a_blank_page_says_it_is_blank() {
    let mut s = metric();
    let e = import(&mut s, "q Q", json!({})).unwrap_err().to_string();
    assert!(e.contains("blank"), "{e}");
}

#[test]
fn pdfimport_of_a_scanned_page_says_it_is_scanned() {
    let mut s = metric();
    let e = import(&mut s, "BI /W 1 /H 1 /CS /G /BPC 8 ID A EI", json!({})).unwrap_err().to_string();
    assert!(e.contains("a scanned PDF"), "{e}");
}

#[test]
fn pdfimport_makes_text_where_the_page_shows_it() {
    let mut s = metric();
    let p = json!({ "data": base64_encode(&pdf_with("BT /F1 72 Tf 72 144 Td (Room 1) Tj ET 0 0 m 72 0 l S", HELVETICA)), "scale": 10 });
    let r = s.execute("pdfimport", &p).unwrap();
    assert_eq!(r["paths"], 1, "{r}");
    assert_eq!(r["texts"], 1, "{r}");
    let texts: Vec<_> = on_layer(&s).into_iter().filter_map(|e| if let EntityKind::Text(t) = e.kind { Some(t) } else { None }).collect();
    assert_eq!(texts.len(), 1);
    let t = &texts[0];
    assert_eq!(t.value, "Room 1");
    // 72 pt is 25.4 mm, at ten drawing units per PDF millimetre.
    assert!((t.height - 254.0).abs() < 1e-6, "{t:?}");
    assert!(t.insert.xy().near(Vec2::new(254.0, 508.0), 1e-6), "{t:?}");
    assert!(t.rotation.abs() < 1e-9, "{t:?}");
}

#[test]
fn pdfimport_of_a_page_with_only_text_imports_the_text() {
    let mut s = metric();
    let p = json!({ "data": base64_encode(&pdf_with("BT /F1 10 Tf 10 10 Td (Notes) Tj ET", HELVETICA)) });
    let r = s.execute("pdfimport", &p).unwrap();
    assert_eq!(r["paths"], 0, "{r}");
    assert_eq!(r["texts"], 1, "{r}");
}

#[test]
fn pdfimport_is_one_undo_step() {
    let mut s = metric();
    import(&mut s, "0 0 m 72 0 l S 0 0 100 50 re S", json!({})).unwrap();
    s.execute("u", &json!({})).unwrap();
    assert!(on_layer(&s).is_empty());
}

#[test]
fn pdfimport_is_refused_from_pi_core() {
    assert_eq!(refusal("pdfimport", &json!({ "data": "x" })).as_deref(), Some(REFUSAL));
}

#[test]
fn pdfimport_interactive_places_then_calibrates() {
    let mut s = metric();
    s.start_pdfimport_from_bytes("plan.pdf", pdf(LINE_72PT)).unwrap();
    s.cmdline("0,0").unwrap();
    s.cmdline("0,0").unwrap();
    s.cmdline("25.4,0").unwrap();
    s.cmdline("1000").unwrap();
    assert!(s.running.is_none());
    let (a, b) = the_line(&s);
    assert!((a.dist(b) - 1000.0).abs() < 1e-6, "{a:?} {b:?}");
}

/// A circle of radius `r` about (`x`, `y`) as four Bézier curves, as CAD programs write one.
fn circle_curves(x: f64, y: f64, r: f64) -> String {
    let k = 0.552_284_749_8 * r;
    let (l, rt, b, t) = (x - r, x + r, y - r, y + r);
    format!(
        "{rt} {y} m {rt} {} {} {t} {x} {t} c {} {t} {l} {} {l} {y} c {l} {} {} {b} {x} {b} c {} {b} {rt} {} {rt} {y} c",
        y + k,
        x + k,
        x - k,
        y + k,
        y - k,
        x - k,
        x + k,
        y - k
    )
}

#[test]
fn pdfimport_makes_circles_and_arcs() {
    let mut s = metric();
    let k = 0.552_284_749_8 * 36.0;
    let content = format!("{} S 0 0 m 0 0 m 36 0 m 36 {k} {k} 36 0 36 c S", circle_curves(350.0, 500.0, 50.0));
    let r = import(&mut s, &content, json!({})).unwrap();
    assert_eq!((r["circles"].as_u64(), r["arcs"].as_u64()), (Some(1), Some(1)), "{r}");
    let mm = 25.4 / 72.0;
    let entities = on_layer(&s);
    let circle = entities.iter().find_map(|e| if let EntityKind::Circle(c) = &e.kind { Some(c.clone()) } else { None }).expect("a circle");
    assert!((circle.radius - 50.0 * mm).abs() < 1e-6, "{circle:?}");
    assert!((circle.center.xy() - Vec2::new(350.0 * mm, 500.0 * mm)).len() < 1e-6, "{circle:?}");
    let arc = entities.iter().find_map(|e| if let EntityKind::Arc(a) = &e.kind { Some(a.clone()) } else { None }).expect("an arc");
    assert!((arc.radius - 36.0 * mm).abs() < 1e-6 && arc.start.abs() < 1e-9 && (arc.end - std::f64::consts::FRAC_PI_2).abs() < 1e-9, "{arc:?}");
}

#[test]
fn pdfimport_keeps_a_rounded_corner_as_a_bulge() {
    let mut s = metric();
    let k = 0.552_284_749_8 * 10.0;
    import(&mut s, &format!("0 0 m 50 0 l {} 0 60 {} 60 10 c 60 40 l S", 50.0 + k, 10.0 - k), json!({})).unwrap();
    let poly = on_layer(&s).into_iter().find_map(|e| if let EntityKind::LwPolyline(p) = e.kind { Some(p) } else { None }).expect("a polyline");
    let bulges: Vec<f64> = poly.vertices.iter().map(|v| v.bulge).collect();
    assert_eq!(bulges.len(), 4, "{poly:?}");
    assert!(bulges[0] == 0.0 && (bulges[1] - (std::f64::consts::FRAC_PI_8).tan()).abs() < 1e-9 && bulges[2] == 0.0, "{bulges:?}");
}

#[test]
fn pdfimport_keeps_colour_lineweight_and_dashes() {
    use cadcraft_engine::doc::Lineweight;
    let mut s = metric();
    // The fixture of PIH V06's acceptance: a red line 2 pt wide, a blue one 0.25 pt with dashes.
    import(&mut s, "2 w 1 0 0 RG 100 100 m 300 100 l S 0.25 w 0 0 1 RG [3 2] 0 d 100 200 m 300 200 l S [] 0 d 0 G 0 0 m 1 0 l S", json!({})).unwrap();
    let lines: Vec<Entity> = on_layer(&s);
    assert_eq!(lines.len(), 3);
    let (red, blue, black) = (&lines[0].common, &lines[1].common, &lines[2].common);
    assert_eq!((red.color, red.lineweight), (cadcraft_color::Color::Index(1), Lineweight::Mm100(70)), "{red:?}");
    assert_eq!((blue.color, blue.lineweight), (cadcraft_color::Color::Index(5), Lineweight::Mm100(9)), "{blue:?}");
    assert_eq!(blue.linetype, "PDF-DASH-1.06-0.71");
    let lt = s.doc().unwrap().linetype("PDF-DASH-1.06-0.71").expect("the linetype").clone();
    let mm = 25.4 / 72.0;
    assert!((lt.pattern[0].length - 3.0 * mm).abs() < 1e-9 && (lt.pattern[1].length + 2.0 * mm).abs() < 1e-9, "{lt:?}");
    assert_eq!(black.color, cadcraft_color::Color::ByLayer);
    assert_ne!(black.linetype, "PDF-DASH-1.06-0.71");
    // An off colour keeps its RGB.
    let mut s = metric();
    import(&mut s, "0.2 0.4 0.6 RG 0 0 m 1 0 l S", json!({})).unwrap();
    assert_eq!(on_layer(&s)[0].common.color, cadcraft_color::Color::True(cadcraft_color::Rgb(51, 102, 153)));
}

#[test]
fn pdfimport_puts_what_a_pdf_layer_holds_on_that_layer() {
    let mut s = metric();
    let resources = format!("{HELVETICA} /Properties << /L1 << /Type /OCG /Name (A-WALL) >> /L2 << /Type /OCG /Name (bad:name) >> >>");
    let content = "/OC /L1 BDC 0 0 m 10 0 l S BT /F1 10 Tf 10 10 Td (A) Tj ET EMC /OC /L2 BDC 0 5 m 10 5 l S EMC 0 9 m 10 9 l S";
    let p = json!({ "data": base64_encode(&pdf_with(content, &resources)) });
    s.execute("pdfimport", &p).unwrap();
    let doc = s.doc().unwrap();
    let layers: Vec<(&str, &str)> = doc.model.iter().map(|e| (e.common.layer.as_str(), e.kind.type_name())).collect();
    assert_eq!(layers, vec![("A-WALL", "Line"), ("bad_name", "Line"), (PDF_IMPORT_LAYER, "Line"), ("A-WALL", "Text")], "{layers:?}");
    assert_eq!(doc.layer("A-WALL").unwrap().color, cadcraft_color::Color::Index(7));
}
