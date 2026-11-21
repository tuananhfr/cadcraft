use cadcraft_doc::{Common, Drawing, EntityKind, LwPolyline, Space};
use cadcraft_geom::{PolyVertex, Vec2};
use cadcraft_io::PdfOptions;
use cadcraft_io::pdf_read::{PdfPage, read_paths};
use lopdf::{Document, Object, Stream, dictionary};

/// A one-page 595×842 PDF with `content` and the given XObjects in its resources.
fn one_page(content: &str, xobjects: Vec<(&str, Stream)>) -> Vec<u8> {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let mut xo = lopdf::Dictionary::new();
    for (name, stream) in xobjects {
        let id = doc.add_object(stream);
        xo.set(name, Object::Reference(id));
    }
    let content_id = doc.add_object(Stream::new(dictionary! {}, content.as_bytes().to_vec()));
    let page_id = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "Contents" => content_id,
        "Resources" => dictionary! { "XObject" => xo },
    });
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => vec![page_id.into()],
            "Count" => 1,
            "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        }),
    );
    let catalog_id = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog_id);
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn form(content: &str) -> Stream {
    Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Form",
            "BBox" => vec![0.into(), 0.into(), 100.into(), 100.into()],
        },
        content.as_bytes().to_vec(),
    )
}

fn read(content: &str) -> PdfPage {
    read_paths(&one_page(content, vec![]), 1).unwrap()
}

fn close(a: Vec2, b: (f64, f64)) -> bool {
    (a.x - b.0).abs() < 1e-6 && (a.y - b.1).abs() < 1e-6
}

fn assert_points(got: &[Vec2], want: &[(f64, f64)]) {
    assert_eq!(got.len(), want.len(), "points {got:?}");
    for (g, w) in got.iter().zip(want) {
        assert!(close(*g, *w), "points {got:?}, want {want:?}");
    }
}

#[test]
fn reads_a_line() {
    let page = read("0 0 m 72 0 l S");
    assert_eq!(page.pages, 1);
    assert!(close(page.size_pt, (595.0, 842.0)), "size {:?}", page.size_pt);
    assert_eq!(page.paths.len(), 1);
    assert!(!page.paths[0].closed);
    assert_points(&page.paths[0].points, &[(0.0, 0.0), (72.0, 0.0)]);
}

#[test]
fn re_is_a_closed_rectangle() {
    let page = read("5 5 20 10 re S");
    assert_eq!(page.paths.len(), 1);
    assert!(page.paths[0].closed);
    assert_points(&page.paths[0].points, &[(5.0, 5.0), (25.0, 5.0), (25.0, 15.0), (5.0, 15.0)]);
}

#[test]
fn a_curve_is_flattened() {
    let page = read("10 10 m 10 110 110 110 110 10 c S");
    assert_eq!(page.paths.len(), 1);
    let pts = &page.paths[0].points;
    assert!((3..=33).contains(&pts.len()), "{} points", pts.len());
    assert!(close(pts[0], (10.0, 10.0)), "{pts:?}");
    assert!(close(*pts.last().unwrap(), (110.0, 10.0)), "{pts:?}");
}

#[test]
fn cm_and_form_xobjects_are_applied() {
    let bytes = one_page("q 2 0 0 2 0 0 cm /F1 Do Q", vec![("F1", form("0 0 m 10 0 l S"))]);
    let page = read_paths(&bytes, 1).unwrap();
    assert_eq!(page.paths.len(), 1);
    assert_points(&page.paths[0].points, &[(0.0, 0.0), (20.0, 0.0)]);
}

#[test]
fn text_and_images_are_counted_not_read() {
    let image = Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => 1,
            "Height" => 1,
            "ColorSpace" => "DeviceGray",
            "BitsPerComponent" => 8,
        },
        vec![0],
    );
    let bytes = one_page("BT /F1 12 Tf 10 10 Td (A) Tj ET q 10 0 0 10 0 0 cm /Im1 Do Q", vec![("Im1", image)]);
    let page = read_paths(&bytes, 1).unwrap();
    assert!(page.paths.is_empty(), "{:?}", page.paths);
    assert_eq!(page.skipped_text, 1);
    assert_eq!(page.skipped_images, 1);
}

#[test]
fn a_ubotcad_pdf_reads_back() {
    let mut d = Drawing::new_metric();
    let vertices = [(0.0, 0.0), (50.0, 0.0), (50.0, 20.0), (0.0, 20.0)].into_iter().map(|(x, y)| PolyVertex::new(Vec2::new(x, y))).collect();
    let rect = EntityKind::LwPolyline(LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false });
    d.add(&Space::Model, Common::default(), rect).unwrap();
    let bytes = cadcraft_io::pdf::pdf(&d, &Space::Model, &PdfOptions { compress: true, ..PdfOptions::default() }).unwrap();
    let page = read_paths(&bytes, 1).unwrap();
    let found = page.paths.iter().any(|p| {
        if !p.closed || p.points.len() != 4 {
            return false;
        }
        let (mut min, mut max) = (p.points[0], p.points[0]);
        for q in &p.points {
            min = Vec2::new(min.x.min(q.x), min.y.min(q.y));
            max = Vec2::new(max.x.max(q.x), max.y.max(q.y));
        }
        let ratio = (max.x - min.x) / (max.y - min.y);
        (ratio - 2.5).abs() <= 0.025
    });
    assert!(found, "no closed 50×20 rectangle among {:?}", page.paths.iter().map(|p| (p.closed, p.points.len())).collect::<Vec<_>>());
}

#[test]
fn page_beyond_the_last_is_refused() {
    let err = read_paths(&one_page("0 0 m 72 0 l S", vec![]), 2).unwrap_err().to_string();
    assert!(err.contains("no page 2"), "{err}");
}

#[test]
fn not_a_pdf_is_refused() {
    let err = read_paths(b"hello", 1).unwrap_err().to_string();
    assert!(err.contains("not a PDF"), "{err}");
}
