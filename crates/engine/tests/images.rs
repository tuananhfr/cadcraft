//! IMAGEATTACH (UbotCAD V5.8.1 feedback #40 "copy a picture in from outside"): a PNG or JPEG goes
//! into the drawing as a raster image whose pixels the drawing keeps, through DXF and DWG, copy
//! and paste between drawings, and undo.

use cadcraft_engine::Session;
use cadcraft_engine::cmd::file::base64_encode;
use cadcraft_engine::doc::{Drawing, EntityKind, Handle, Image};
use cadcraft_engine::geom::Vec2;
use serde_json::{Value, json};

/// A `w` × `h` PNG filled with `shade`.
fn png(w: u32, h: u32, shade: u8) -> Vec<u8> {
    let mut p = tiny_skia::Pixmap::new(w, h).unwrap();
    p.fill(tiny_skia::Color::from_rgba8(shade, 100, 50, 255));
    p.encode_png().unwrap()
}

fn handle(v: &Value) -> Handle {
    Handle::parse_hex(v["handle"].as_str().unwrap()).unwrap()
}

fn image(d: &Drawing, h: Handle) -> Image {
    match &d.entity(h).unwrap().kind {
        EntityKind::Image(i) => i.clone(),
        k => panic!("not an image: {k:?}"),
    }
}

#[test]
fn an_attached_picture_keeps_its_pixels_in_the_drawing() {
    let mut s = Session::new();
    let bytes = png(40, 20, 10);
    let r = s.execute("imageattach", &json!({ "data": base64_encode(&bytes), "name": "Chup man hinh.png", "at": [100, 50], "width": 200 })).unwrap();
    assert_eq!(r["path"], "Chup man hinh.png");
    assert_eq!(r["pixels"], json!([40, 20]));
    let d = s.doc().unwrap();
    let i = image(d, handle(&r));
    assert_eq!(i.size, Vec2::new(40.0, 20.0));
    assert!(i.insert.xy().near(Vec2::new(100.0, 50.0), 1e-9));
    assert!((i.u.xy().len() * 40.0 - 200.0).abs() < 1e-9, "200 units wide");
    assert_eq!(d.images.get("Chup man hinh.png").map(|b| b.as_slice()), Some(bytes.as_slice()));
    // The same picture again shares the file; another one with the same name gets its own.
    let again = s.execute("imageattach", &json!({ "data": base64_encode(&bytes), "name": "Chup man hinh.png" })).unwrap();
    assert_eq!(again["path"], "Chup man hinh.png");
    let other = s.execute("imageattach", &json!({ "data": base64_encode(&png(8, 8, 200)), "name": "Chup man hinh.png" })).unwrap();
    assert_eq!(other["path"], "Chup man hinh-2.png");
    assert_eq!(s.doc().unwrap().images.len(), 2);
    // Not a picture.
    assert!(s.execute("imageattach", &json!({ "data": base64_encode(b"GIF89a....") })).is_err());
    // Undo takes the image and its pixels away.
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(s.doc().unwrap().images.len(), 1);
}

#[test]
fn a_pasted_picture_is_placed_and_sized_at_the_prompts() {
    let mut s = Session::new();
    s.start_imageattach_from_bytes("image.png", png(30, 10, 0)).unwrap();
    s.cmdline("10,10").unwrap();
    s.cmdline("@60,0").unwrap();
    let d = s.doc().unwrap();
    let i = d.model.iter().find_map(|e| if let EntityKind::Image(i) = &e.kind { Some(i.clone()) } else { None }).expect("an image");
    assert!(i.insert.xy().near(Vec2::new(10.0, 10.0), 1e-9));
    assert!((i.u.xy().len() * 30.0 - 60.0).abs() < 1e-9);
    assert!(d.images.contains_key(&i.path));
    assert!(s.start_imageattach_from_bytes("notes.png", b"not a picture".to_vec()).is_err());
}

#[test]
fn pixels_survive_dxf_dwg_and_copy_paste_between_drawings() {
    let mut s = Session::new();
    let bytes = png(16, 16, 77);
    let r = s.execute("imageattach", &json!({ "data": base64_encode(&bytes), "name": "logo.png", "at": [0, 0], "width": 16 })).unwrap();
    let h = handle(&r);
    for name in ["x.dxf", "x.dwg"] {
        let file = cadcraft_io::write(s.doc().unwrap(), name).unwrap();
        let back = cadcraft_io::read(&file, name).unwrap();
        let i = back.model.iter().find_map(|e| if let EntityKind::Image(i) = &e.kind { Some(i.clone()) } else { None }).expect(name);
        assert_eq!(i.path, "logo.png", "{name}");
        assert_eq!(back.images.get("logo.png").map(|b| b.as_slice()), Some(bytes.as_slice()), "{name}");
    }
    s.execute("copyclip", &json!({ "handles": [h.hex()] })).unwrap();
    s.new_drawing(true);
    s.execute("pasteclip", &json!({ "at": [50, 50] })).unwrap();
    assert_eq!(s.doc().unwrap().images.get("logo.png").map(|b| b.as_slice()), Some(bytes.as_slice()));
}

#[test]
fn plotted_pages_show_the_picture() {
    let mut s = Session::new();
    // Half transparent: the PDF gets a soft mask too.
    let mut p = tiny_skia::Pixmap::new(6, 4).unwrap();
    p.fill(tiny_skia::Color::from_rgba8(255, 0, 0, 128));
    let bytes = p.encode_png().unwrap();
    s.execute("imageattach", &json!({ "data": base64_encode(&bytes), "at": [0, 0], "width": 60 })).unwrap();
    s.execute("line", &json!({ "points": [[0, 0], [100, 50]] })).unwrap();
    let opts = cadcraft_io::PdfOptions { compress: false, ..Default::default() };
    let pdf = cadcraft_io::pdf(s.doc().unwrap(), &cadcraft_engine::doc::Space::Model, &opts).unwrap();
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/Subtype /Image /Width 6 /Height 4 /ColorSpace /DeviceRGB"), "an image XObject");
    assert!(text.contains("/SMask"), "its transparency");
    assert!(text.contains("/XObject << /Im0"), "in the page's resources");
    assert!(text.contains("cm /Im0 Do Q"), "drawn on the page");
}

#[test]
fn pasting_images_with_the_same_name_keeps_both_pictures() {
    for in_block in [false, true] {
        let mut s = Session::new();
        let source = png(16, 16, 0);
        let destination = png(16, 16, 255);
        let r = s.execute("imageattach", &json!({"data":base64_encode(&source),"name":"logo.png"})).unwrap();
        let mut h = handle(&r);
        if in_block {
            s.execute("block", &json!({"name":"Logo","base":[0,0],"handles":[h.hex()]})).unwrap();
            h = handle(&s.execute("insert", &json!({"name":"Logo","at":[0,0]})).unwrap());
        }
        s.execute("copyclip", &json!({"handles":[h.hex()]})).unwrap();
        s.new_drawing(true);
        s.execute("imageattach", &json!({"data":base64_encode(&destination),"name":"logo.png"})).unwrap();
        s.execute("pasteclip", &json!({"at":[50,50]})).unwrap();
        let d = s.doc().unwrap();
        let pasted = if in_block {
            d.block("Logo").unwrap().entities.iter().find_map(|e| if let EntityKind::Image(i) = &e.kind { Some(i.clone()) } else { None }).unwrap()
        } else {
            image(d, s.selection()[0])
        };
        assert_ne!(pasted.path, "logo.png");
        assert_eq!(d.images[&pasted.path].as_slice(), source);
        assert_eq!(d.images["logo.png"].as_slice(), destination);
        assert_eq!(d.images.len(), 2);
        s.execute("pasteclip", &json!({"at":[100,100]})).unwrap();
        assert_eq!(s.doc().unwrap().images.len(), 2, "the same copied pixels can share their new name");
    }
}
