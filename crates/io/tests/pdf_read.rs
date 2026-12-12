use cadcraft_doc::{Common, Drawing, EntityKind, LwPolyline, Space};
use cadcraft_geom::{PolyVertex, Vec2};
use cadcraft_io::PdfOptions;
use cadcraft_io::pdf_read::{PdfPage, read_paths};
use lopdf::{Document, Object, Stream, dictionary};

/// A one-page 595×842 PDF with `content` and the given XObjects in its resources.
fn one_page(content: &str, xobjects: Vec<(&str, Stream)>) -> Vec<u8> {
    page_with(content, dictionary! {}, |doc| {
        let mut xo = lopdf::Dictionary::new();
        for (name, stream) in xobjects {
            let id = doc.add_object(stream);
            xo.set(name, Object::Reference(id));
        }
        dictionary! { "XObject" => xo }
    })
}

/// A one-page PDF (its page tree's MediaBox 595×842) with `content`, `keys` set on the page, and
/// the resources `resources` makes.
fn page_with(content: &str, keys: lopdf::Dictionary, resources: impl FnOnce(&mut Document) -> lopdf::Dictionary) -> Vec<u8> {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let resources = resources(&mut doc);
    let content_id = doc.add_object(Stream::new(dictionary! {}, content.as_bytes().to_vec()));
    let mut page = dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "Contents" => content_id,
        "Resources" => resources,
    };
    for (k, v) in keys.into_iter() {
        page.set(k, v);
    }
    let page_id = doc.add_object(page);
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

/// Resources with Helvetica as `/F1`: 'A' is 600 thousandths wide, other codes take the default.
fn helvetica(doc: &mut Document) -> lopdf::Dictionary {
    let id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
        "FirstChar" => 65,
        "LastChar" => 65,
        "Widths" => vec![600.into()],
    });
    dictionary! { "Font" => dictionary! { "F1" => id } }
}

/// Resources with a two-byte `/F1` whose `ToUnicode` maps 1 to "ạ" and 2–3 to "A"–"B"; none
/// when `to_unicode` is false.
fn cid_font(doc: &mut Document, to_unicode: bool) -> lopdf::Dictionary {
    let cmap = "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
                1 begincodespacerange <0000> <FFFF> endcodespacerange\n\
                1 beginbfchar <0001> <1EA1> endbfchar\n\
                1 beginbfrange <0002> <0003> <0041> endbfrange\n\
                endcmap CMapName currentdict /CMap defineresource pop end end";
    let descendant = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => "Arial", "DW" => 500 });
    let mut font = dictionary! {
        "Type" => "Font",
        "Subtype" => "Type0",
        "BaseFont" => "Arial",
        "Encoding" => "Identity-H",
        "DescendantFonts" => vec![descendant.into()],
    };
    if to_unicode {
        let id = doc.add_object(Stream::new(dictionary! {}, cmap.as_bytes().to_vec()));
        font.set("ToUnicode", id);
    }
    let id = doc.add_object(font);
    dictionary! { "Font" => dictionary! { "F1" => id } }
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
fn text_with_no_font_and_images_are_counted_not_read() {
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

#[test]
fn the_crop_box_is_the_page_and_what_is_off_it_is_cut() {
    let keys = dictionary! { "CropBox" => vec![100.into(), 100.into(), 300.into(), 400.into()] };
    let page = read_paths(&page_with("100 150 m 200 150 l S 0 150 m 400 150 l S 10 10 m 50 10 l S", keys, |_| dictionary! {}), 1).unwrap();
    assert!(close(page.size_pt, (200.0, 300.0)), "size {:?}", page.size_pt);
    assert_eq!(page.paths.len(), 2, "{:?}", page.paths);
    assert_points(&page.paths[0].points, &[(0.0, 50.0), (100.0, 50.0)]);
    assert_points(&page.paths[1].points, &[(0.0, 50.0), (200.0, 50.0)]);
}

#[test]
fn a_rotated_page_is_read_as_it_is_shown() {
    // Turned 90° clockwise, the page's lower-left corner shows at the top left.
    let page = read_paths(&page_with("0 0 m 10 0 l S", dictionary! { "Rotate" => 90 }, |_| dictionary! {}), 1).unwrap();
    assert!(close(page.size_pt, (842.0, 595.0)), "size {:?}", page.size_pt);
    assert_points(&page.paths[0].points, &[(0.0, 595.0), (0.0, 585.0)]);
    let page = read_paths(&page_with("0 0 m 10 0 l S", dictionary! { "Rotate" => 180 }, |_| dictionary! {}), 1).unwrap();
    assert_points(&page.paths[0].points, &[(595.0, 842.0), (585.0, 842.0)]);
    let page = read_paths(&page_with("0 0 m 10 0 l S", dictionary! { "Rotate" => -90 }, |_| dictionary! {}), 1).unwrap();
    assert!(close(page.size_pt, (842.0, 595.0)), "size {:?}", page.size_pt);
    assert_points(&page.paths[0].points, &[(842.0, 0.0), (842.0, 10.0)]);
}

#[test]
fn user_unit_scales_the_page() {
    let page = read_paths(&page_with("0 0 m 10 0 l S", dictionary! { "UserUnit" => 2 }, |_| dictionary! {}), 1).unwrap();
    assert!(close(page.size_pt, (1190.0, 1684.0)), "size {:?}", page.size_pt);
    assert_points(&page.paths[0].points, &[(0.0, 0.0), (20.0, 0.0)]);
}

#[test]
fn text_is_read_where_it_stands() {
    let page = read_paths(&page_with("BT /F1 12 Tf 10 20 Td (AA) Tj (A) Tj ET", dictionary! {}, helvetica), 1).unwrap();
    assert_eq!(page.skipped_text, 0);
    assert_eq!(page.texts.len(), 2, "{:?}", page.texts);
    assert_eq!(page.texts[0].value, "AA");
    assert!(close(page.texts[0].at, (10.0, 20.0)), "{:?}", page.texts[0]);
    assert!((page.texts[0].height - 12.0).abs() < 1e-9);
    assert!(page.texts[0].rotation.abs() < 1e-9);
    // The second run starts where the first ends: two 'A's of 600/1000 em at 12 pt.
    assert!(close(page.texts[1].at, (24.4, 20.0)), "{:?}", page.texts[1]);
}

#[test]
fn turned_and_scaled_text_keeps_its_angle_and_height() {
    let page = read_paths(&page_with("q 2 0 0 2 0 0 cm BT /F1 10 Tf 0 1 -1 0 50 50 Tm (Hi) Tj ET Q", dictionary! {}, helvetica), 1).unwrap();
    let t = &page.texts[0];
    assert_eq!(t.value, "Hi");
    assert!(close(t.at, (100.0, 100.0)), "{t:?}");
    assert!((t.height - 20.0).abs() < 1e-9, "{t:?}");
    assert!((t.rotation - std::f64::consts::FRAC_PI_2).abs() < 1e-9, "{t:?}");
}

#[test]
fn a_tj_array_is_one_run_and_lines_move_by_the_leading() {
    let page = read_paths(&page_with("BT /F1 10 Tf 14 TL 0 100 Td [(A) -200 (V)] TJ T* (W) Tj (x) ' ET", dictionary! {}, helvetica), 1).unwrap();
    let got: Vec<_> = page.texts.iter().map(|t| (t.value.as_str(), t.at.y)).collect();
    assert_eq!(got, vec![("AV", 100.0), ("W", 86.0), ("x", 72.0)]);
}

#[test]
fn win_ansi_text_reads_as_unicode() {
    let page = read_paths(&page_with("BT /F1 10 Tf (caf\\351 \\200) Tj ET", dictionary! {}, helvetica), 1).unwrap();
    assert_eq!(page.texts[0].value, "café €");
}

#[test]
fn a_two_byte_font_reads_through_its_to_unicode() {
    let page = read_paths(&page_with("BT /F1 10 Tf <000100020003> Tj ET", dictionary! {}, |d| cid_font(d, true)), 1).unwrap();
    assert_eq!(page.skipped_text, 0);
    assert_eq!(page.texts[0].value, "ạAB");
    let page = read_paths(&page_with("BT /F1 10 Tf <000100020003> Tj ET", dictionary! {}, |d| cid_font(d, false)), 1).unwrap();
    assert!(page.texts.is_empty(), "{:?}", page.texts);
    assert_eq!(page.skipped_text, 1);
}

#[test]
fn text_off_the_page_is_not_read() {
    let page = read_paths(&page_with("BT /F1 10 Tf 700 20 Td (A) Tj ET", dictionary! {}, helvetica), 1).unwrap();
    assert!(page.texts.is_empty(), "{:?}", page.texts);
}

#[test]
fn a_clip_cuts_until_it_is_restored() {
    let page = read("q 0 0 50 50 re W n 0 25 m 100 25 l S Q 0 30 m 100 30 l S");
    assert_eq!(page.paths.len(), 2, "{:?}", page.paths);
    assert_points(&page.paths[0].points, &[(0.0, 25.0), (50.0, 25.0)]);
    assert_points(&page.paths[1].points, &[(0.0, 30.0), (100.0, 30.0)]);
    // A closed shape crossing the clip leaves its pieces inside, open.
    let page = read("0 0 50 50 re W n 25 25 50 10 re S");
    assert!(page.paths.iter().all(|p| !p.closed), "{:?}", page.paths);
    assert!(page.paths.iter().flat_map(|p| &p.points).all(|p| p.x <= 50.0 + 1e-9), "{:?}", page.paths);
    // Clips that do not meet leave nothing.
    let page = read("0 0 10 10 re W n 20 20 10 10 re W n 0 5 m 100 5 l S");
    assert!(page.paths.is_empty(), "{:?}", page.paths);
}

#[test]
fn a_form_is_cut_to_its_bounding_box() {
    let bytes = one_page("/F1 Do", vec![("F1", form("0 50 m 200 50 l S"))]);
    let page = read_paths(&bytes, 1).unwrap();
    assert_points(&page.paths[0].points, &[(0.0, 50.0), (100.0, 50.0)]);
}

#[test]
fn a_page_with_only_text_has_text_and_no_paths() {
    let page = read_paths(&page_with("BT /F1 10 Tf 10 10 Td (Only words) Tj ET", dictionary! {}, helvetica), 1).unwrap();
    assert!(page.paths.is_empty());
    assert_eq!(page.texts.len(), 1);
}

/// A circle of radius `r` about (`x`, `y`) as four Bézier curves, counter-clockwise from its
/// right-hand point, as CAD programs write one.
fn circle_curves(x: f64, y: f64, r: f64) -> String {
    let k = 0.552_284_749_8 * r;
    format!(
        "{} {y} m {} {} {} {} {x} {} c {} {} {} {} {} {y} c {} {} {} {} {x} {} c {} {} {} {} {} {y} c",
        x + r,
        x + r,
        y + k,
        x + k,
        y + r,
        y + r,
        x - k,
        y + r,
        x - r,
        y + k,
        x - r,
        x - r,
        y - k,
        x - k,
        y - r,
        y - r,
        x + k,
        y - r,
        x + r,
        y - k,
        x + r
    )
}

#[test]
fn a_circle_of_curves_reads_as_a_circle() {
    let page = read(&format!("{} S", circle_curves(350.0, 500.0, 50.0)));
    assert_eq!(page.paths.len(), 1, "{:?}", page.paths);
    let path = &page.paths[0];
    assert!(path.closed);
    assert_eq!(path.points.len(), 4, "one point per curve: {:?}", path.points);
    let (c, r) = path.circle().expect("a circle");
    assert!(close(c, (350.0, 500.0)), "{c:?}");
    assert!((r - 50.0).abs() < 1e-6, "{r}");
    assert!(path.arc().is_none());
}

#[test]
fn a_quarter_curve_reads_as_an_arc_either_way_round() {
    let k = 0.552_284_749_8 * 10.0;
    let page = read(&format!("10 0 m 10 {k} {k} 10 0 10 c S"));
    let (c, r, a, b) = page.paths[0].arc().expect("an arc");
    assert!(close(c, (0.0, 0.0)) && (r - 10.0).abs() < 1e-6, "{c:?} {r}");
    assert!(a.abs() < 1e-9 && (b - std::f64::consts::FRAC_PI_2).abs() < 1e-9, "{a} {b}");
    assert!(page.paths[0].bulges[0] > 0.0);
    // Drawn clockwise, the same arc: its angles still go counter-clockwise.
    let page = read(&format!("0 10 m {k} 10 10 {k} 10 0 c S"));
    let (_, _, a, b) = page.paths[0].arc().expect("an arc");
    assert!(a.abs() < 1e-9 && (b - std::f64::consts::FRAC_PI_2).abs() < 1e-9, "{a} {b}");
    assert!(page.paths[0].bulges[0] < 0.0);
}

#[test]
fn a_stretched_circle_and_other_curves_are_flattened() {
    // Squashed by the transformation: an ellipse, not a circle.
    let page = read(&format!("2 0 0 1 0 0 cm {} S", circle_curves(100.0, 100.0, 50.0)));
    let path = &page.paths[0];
    assert!(path.circle().is_none());
    assert!(path.points.len() > 8 && path.bulges.iter().all(|b| *b == 0.0), "{path:?}");
    // A curve that is not an arc of a circle.
    let page = read("0 0 m 30 40 60 -40 100 0 c S");
    assert!(page.paths[0].arc().is_none() && page.paths[0].bulges.iter().all(|b| *b == 0.0));
}

#[test]
fn a_rounded_rectangle_keeps_its_corners_as_arcs() {
    let k = 0.552_284_749_8 * 5.0;
    let page = read(&format!(
        "5 0 m 95 0 l {} 0 100 {} 100 5 c 100 45 l 100 {} {} 50 95 50 c 5 50 l {} 50 0 {} 0 45 c 0 5 l 0 {} {} 0 5 0 c S",
        95.0 + k,
        5.0 - k,
        45.0 + k,
        95.0 + k,
        5.0 - k,
        45.0 + k,
        5.0 - k,
        5.0 - k
    ));
    let path = &page.paths[0];
    assert!(path.closed);
    assert_eq!(path.bulges.iter().filter(|b| **b != 0.0).count(), 4, "{path:?}");
    assert!(path.circle().is_none() && path.arc().is_none());
}

#[test]
fn a_clipped_circle_is_cut_into_chords() {
    let page = read(&format!("0 0 100 50 re W n {} S", circle_curves(50.0, 50.0, 20.0)));
    assert!(!page.paths.is_empty());
    for p in &page.paths {
        assert!(p.bulges.iter().all(|b| *b == 0.0), "{p:?}");
        assert!(p.points.iter().all(|q| q.y <= 50.0 + 1e-9), "{p:?}");
        assert!(p.points.len() > 4, "{p:?}");
    }
}

#[test]
fn width_colour_and_dash_are_kept() {
    let page = read("2 w 1 0 0 RG 100 100 m 300 100 l S 0.25 w 0 0 1 RG [3 2] 0 d 100 200 m 300 200 l S");
    let (a, b) = (&page.paths[0].style, &page.paths[1].style);
    assert_eq!((a.color, a.width, a.dash.is_empty()), ([255, 0, 0], 2.0, true));
    assert_eq!((b.color, b.width, b.dash.clone()), ([0, 0, 255], 0.25, vec![3.0, 2.0]));
    // Width and dash scale with the transformation they are painted under; q/Q restores them.
    let page = read("q 2 0 0 2 0 0 cm 1 w [3 2] 0 d 0 0 m 10 0 l S Q 0 5 m 10 5 l S");
    assert_eq!((page.paths[0].style.width, page.paths[0].style.dash.clone()), (2.0, vec![6.0, 4.0]));
    assert_eq!((page.paths[1].style.width, page.paths[1].style.dash.is_empty()), (1.0, true));
}

#[test]
fn colour_spaces_read_as_rgb() {
    // A fill only: the fill colour, no width.
    let page = read("0 1 0 rg 0 0 10 10 re f");
    assert_eq!((page.paths[0].style.color, page.paths[0].style.width), ([0, 255, 0], 0.0));
    let page = read("0.5 G 0 0 m 1 0 l S 0 1 1 0 K 0 2 m 1 2 l S /DeviceRGB CS 0 0 1 SC 0 3 m 1 3 l S /Separation CS 1 SCN 0 4 m 1 4 l S");
    let colors: Vec<[u8; 3]> = page.paths.iter().map(|p| p.style.color).collect();
    assert_eq!(colors, vec![[128, 128, 128], [255, 0, 0], [0, 0, 255], [0, 0, 0]]);
    // An ICC-based space of three components is RGB.
    let bytes = page_with("/CS0 CS 1 1 0 SC 0 0 m 1 0 l S", dictionary! {}, |doc| {
        let icc = doc.add_object(Stream::new(dictionary! { "N" => 3 }, Vec::new()));
        dictionary! { "ColorSpace" => dictionary! { "CS0" => vec![Object::Name(b"ICCBased".to_vec()), icc.into()] } }
    });
    assert_eq!(read_paths(&bytes, 1).unwrap().paths[0].style.color, [255, 255, 0]);
}

#[test]
fn text_keeps_its_fill_colour() {
    let page = read_paths(&page_with("1 0 0 rg BT /F1 10 Tf 10 10 Td (A) Tj ET", dictionary! {}, helvetica), 1).unwrap();
    assert_eq!(page.texts[0].color, [255, 0, 0]);
}

#[test]
fn pdf_layers_are_read() {
    let bytes = page_with(
        "/OC /L1 BDC 0 0 m 10 0 l S BT /F1 10 Tf 10 10 Td (A) Tj ET /Span BMC 0 1 m 10 1 l S EMC EMC 0 2 m 10 2 l S /OC /L2 BDC /X1 Do EMC",
        dictionary! {},
        |doc| {
            // "Tường" as UTF-16 with its byte order mark.
            let mut name = vec![0xFE, 0xFF];
            name.extend("Tường".encode_utf16().flat_map(u16::to_be_bytes));
            let wall = doc.add_object(dictionary! { "Type" => "OCG", "Name" => Object::String(name, lopdf::StringFormat::Hexadecimal) });
            let doors = doc.add_object(dictionary! { "Type" => "OCG", "Name" => Object::string_literal("A-DOOR") });
            let member = doc.add_object(dictionary! { "Type" => "OCMD", "OCGs" => vec![doors.into()] });
            let mut fonts = helvetica(doc);
            let x1 = doc.add_object(form("0 3 m 10 3 l S"));
            fonts.set("Properties", dictionary! { "L1" => wall, "L2" => member });
            fonts.set("XObject", dictionary! { "X1" => x1 });
            fonts
        },
    );
    let page = read_paths(&bytes, 1).unwrap();
    let layers: Vec<Option<&str>> = page.paths.iter().map(|p| p.style.layer.as_deref()).collect();
    assert_eq!(layers, vec![Some("Tường"), Some("Tường"), None, Some("A-DOOR")]);
    assert_eq!(page.texts[0].layer.as_deref(), Some("Tường"));
}

#[test]
fn a_form_in_a_layer_draws_in_it() {
    let bytes = page_with("/X1 Do 0 9 m 10 9 l S", dictionary! {}, |doc| {
        let group = doc.add_object(dictionary! { "Type" => "OCG", "Name" => Object::string_literal("E-LIGHT") });
        let mut stream = form("0 3 m 10 3 l S");
        stream.dict.set("OC", group);
        let x1 = doc.add_object(stream);
        dictionary! { "XObject" => dictionary! { "X1" => x1 } }
    });
    let page = read_paths(&bytes, 1).unwrap();
    assert_eq!(page.paths[0].style.layer.as_deref(), Some("E-LIGHT"));
    assert_eq!(page.paths[1].style.layer, None);
}
