use super::*;

/// A synthetic SAFE text model, coordinates in mm divided by `per_unit` (1 = mm, 25.4 = inches).
struct Fixture {
    per_unit: f64,
    units: &'static str,
    points: Vec<(u32, f64, f64, f64)>,
    areas: Vec<(u32, Vec<u32>)>,
    slab_assign: Vec<(u32, &'static str, &'static str)>,
    walls: Vec<u32>,
    beams: Vec<(u32, u32, u32)>,
    columns: Vec<(u32, u32, u32)>,
}

impl Fixture {
    fn new(per_unit: f64, units: &'static str) -> Self {
        Fixture { per_unit, units, points: vec![], areas: vec![], slab_assign: vec![], walls: vec![], beams: vec![], columns: vec![] }
    }

    fn point(&mut self, x: f64, y: f64, z: f64) -> u32 {
        let id = self.points.len() as u32 + 1;
        self.points.push((id, x, y, z));
        id
    }

    fn rect(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, prop: &'static str, opening: &'static str) {
        let ids = vec![self.point(x0, y0, 0.0), self.point(x1, y0, 0.0), self.point(x1, y1, 0.0), self.point(x0, y1, 0.0)];
        let id = 100 + self.areas.len() as u32;
        self.areas.push((id, ids));
        self.slab_assign.push((id, prop, opening));
    }

    fn text(&self) -> String {
        let u = |v: f64| v / self.per_unit;
        let mut s = String::from("File C:\\synthetic\\T.$sf was saved on 12/18/26\n \n");
        s += "TABLE:  \"OBJECT GEOMETRY - AREAS 01 - GENERAL\"\n";
        for (id, pts) in &self.areas {
            // Long areas run over rows of four points, as SAFE writes them.
            for chunk in pts.chunks(4) {
                let cells: Vec<String> = chunk.iter().enumerate().map(|(i, p)| format!("Point{}={p}", i + 1)).collect();
                s += &format!("   Area={id}   {}\n", cells.join("   "));
            }
        }
        s += " \nTABLE:  \"OBJECT GEOMETRY - LINES 01 - GENERAL\"\n";
        for (id, i, j) in self.beams.iter().chain(&self.columns) {
            s += &format!("   Line={id}   PointI={i}   PointJ={j}\n");
        }
        s += " \nTABLE:  \"OBJECT GEOMETRY - POINT COORDINATES\"\n";
        for (id, x, y, z) in &self.points {
            s += &format!("   Point={id}   GlobalX={}   GlobalY={}   GlobalZ={}   SpecialPt=No\n", u(*x), u(*y), u(*z));
        }
        s += &format!(
            " \nTABLE:  \"PROGRAM CONTROL\"\n   ProgramName=\"SAFE 2016\"   Version=16.0.2   CurrUnits=\"{}\"   ConcCode=\"Eurocode 2-2004\"\n",
            self.units
        );
        s += " \nTABLE:  \"SLAB PROPERTIES 01 - GENERAL\"\n   Slab=S30   Type=Slab   ThickPlate=Yes\n   Slab=MC30   Type=Drop   ThickPlate=Yes\n";
        s += &format!(
            " \nTABLE:  \"SLAB PROPERTIES 02 - SOLID SLABS\"\n   Slab=S30   Type=Slab   MatProp=B25   Thickness={}\n   Slab=MC30   Type=Drop   MatProp=B25   Thickness={}\n",
            u(300.0),
            u(450.0)
        );
        s += " \nTABLE:  \"SLAB PROPERTY ASSIGNMENTS\"\n";
        for (id, prop, opening) in &self.slab_assign {
            s += &format!("   Area={id}   SlabProp={prop}   OpeningType={opening}\n");
        }
        s += &format!(" \nTABLE:  \"WALL PROPERTIES\"\n   Wall=V200   MatProp=B30   Thickness={}\n", u(200.0));
        s += " \nTABLE:  \"WALL PROPERTY ASSIGNMENTS\"\n";
        for id in &self.walls {
            s += &format!("   Area={id}   WallProp=V200\n");
        }
        s += &format!(
            " \nTABLE:  \"BEAM PROPERTIES 02 - RECTANGULAR BEAM\"\n   Beam=D30   MatProp=B25   Depth={}   WidthTop={}   WidthBot={}\n",
            u(450.0),
            u(300.0),
            u(300.0)
        );
        s += " \nTABLE:  \"BEAM PROPERTY ASSIGNMENTS\"\n";
        for (id, _, _) in &self.beams {
            s += &format!("   Line={id}   BeamProp=D30\n");
        }
        s += &format!(
            " \nTABLE:  \"COLUMN PROPERTIES 02 - RECTANGULAR\"\n   Column=C60   MatProp=B25   SecDim2={}   SecDim3={}\n",
            u(600.0),
            u(600.0)
        );
        s += " \nTABLE:  \"COLUMN PROPERTY ASSIGNMENTS\"\n";
        for (id, _, _) in &self.columns {
            s += &format!("   Line={id}   ColProp=C60\n");
        }
        s += " \nEND TABLE DATA\n";
        s
    }
}

/// A 6400 mm square slab: ten boxes each way.
fn square(per_unit: f64, units: &'static str) -> Fixture {
    let mut f = Fixture::new(per_unit, units);
    f.rect(0.0, 0.0, 6400.0, 6400.0, "S30", "None");
    f
}

/// The square with a 1920 mm drop panel and a 600 mm column in its middle.
fn with_drop(per_unit: f64, units: &'static str) -> Fixture {
    let mut f = square(per_unit, units);
    f.rect(2240.0, 2240.0, 4160.0, 4160.0, "MC30", "None");
    let (top, bottom) = (f.point(3200.0, 3200.0, 0.0), f.point(3200.0, 3200.0, -3000.0));
    f.columns.push((1, top, bottom));
    f
}

fn boxes(d: &Drawing) -> Vec<Insert> {
    d.model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Insert(i) if i.block == BOX_BLOCK => Some(i.clone()),
            _ => None,
        })
        .collect()
}

fn texts(d: &Drawing) -> Vec<String> {
    d.model
        .iter()
        .filter_map(|e| match &e.kind {
            EntityKind::Text(t) => Some(t.value.clone()),
            _ => None,
        })
        .collect()
}

/// A box reference's plan rectangle (its base is the middle of its top edge).
fn rect_of(i: &Insert) -> Rect {
    (i.insert.x - BOX_MM / 2.0, i.insert.y - BOX_MM, i.insert.x + BOX_MM / 2.0, i.insert.y)
}

#[test]
fn a_square_slab_takes_ten_boxes_each_way() {
    let d = read(square(1.0, "N, mm, C").text().as_bytes(), "T.$sf").unwrap();
    let b = boxes(&d);
    assert_eq!(b.len(), 100);
    // Centred: the first box starts half a rib in from the edge, the last ends half a rib short of it.
    let xs: Vec<f64> = b.iter().map(|i| rect_of(i).0).collect();
    let min = xs.iter().copied().fold(f64::MAX, f64::min);
    let max = b.iter().map(|i| rect_of(i).2).fold(f64::MIN, f64::max);
    assert!((min - 60.0).abs() < 1e-6 && (max - 6340.0).abs() < 1e-6, "{min} {max}");
    assert!(d.blocks.contains_key(BOX_BLOCK));
    let t = texts(&d);
    assert!(t.iter().any(|s| s == "Sàn S30 dày 300 mm: 100 hộp"), "{t:?}");
    assert!(t.iter().any(|s| s == "Tổng: 100 hộp"), "{t:?}");
    assert!(t.iter().any(|s| s.starts_with("BẢN NHÁP")), "{t:?}");
    // The plan names the file, never the folder it was in.
    let d = read(square(1.0, "N, mm, C").text().as_bytes(), "C:\\Users\\an\\Du an\\T.$sf").unwrap();
    let t = texts(&d);
    assert!(t.iter().any(|s| s.starts_with("Nguồn: T.$sf (")), "{t:?}");
    assert!(t.iter().all(|s| !s.contains("Users")), "{t:?}");
}

#[test]
fn the_drop_panel_is_solid_and_the_unit_does_not_matter() {
    let mm = read(with_drop(1.0, "N, mm, C").text().as_bytes(), "T.$sf").unwrap();
    // The drop covers four box places each way.
    assert_eq!(boxes(&mm).len(), 84);
    let inches = read(with_drop(25.4, "lb, in, F").text().as_bytes(), "T.f2k").unwrap();
    assert_eq!(boxes(&inches).len(), 84);
    let drop = (2240.0, 2240.0, 4160.0, 4160.0);
    for i in boxes(&mm) {
        let r = rect_of(&i);
        assert!(r.2 <= drop.0 || r.0 >= drop.2 || r.3 <= drop.1 || r.1 >= drop.3, "box {r:?} in the drop panel");
    }
}

#[test]
fn openings_beams_and_walls_keep_their_boxes_off() {
    let mut f = with_drop(1.0, "N, mm, C");
    f.rect(700.0, 4540.0, 1860.0, 5700.0, "None", "Unloaded");
    let (a, b) = (f.point(0.0, 1300.0, 0.0), f.point(6400.0, 1300.0, 0.0));
    f.beams.push((2, a, b));
    let ids = vec![f.point(6400.0, 3200.0, 0.0), f.point(6400.0, 6400.0, 0.0), f.point(6400.0, 6400.0, -3000.0), f.point(6400.0, 3200.0, -3000.0)];
    f.areas.push((900, ids));
    f.walls.push(900);
    let d = read(f.text().as_bytes(), "T.$sf").unwrap();
    let b = boxes(&d);
    assert!(b.len() < 84 && !b.is_empty(), "{}", b.len());
    let solids = [(700.0, 4540.0, 1860.0, 5700.0), (0.0, 1150.0, 6400.0, 1450.0), (6300.0, 3200.0, 6500.0, 6400.0)];
    for i in &b {
        let r = rect_of(i);
        for s in solids {
            assert!(r.2 <= s.0 || r.0 >= s.2 || r.3 <= s.1 || r.1 >= s.3, "box {r:?} on {s:?}");
        }
    }
    let layers: Vec<&str> = d.model.iter().map(|e| e.common.layer.as_str()).collect();
    for l in [L_SLAB, L_DROP, L_HOLE, L_COLUMN, L_WALL, L_BEAM, L_BOX, L_NOTE] {
        assert!(layers.contains(&l), "{l}");
    }
}

#[test]
fn a_safe_model_is_known_by_its_name_or_its_tables() {
    let text = square(1.0, "N, mm, C").text();
    assert!(is_safe_text(text.as_bytes(), "model.txt"));
    assert!(is_safe_text(b"anything", "T2.$sf"));
    assert!(is_safe_text(b"anything", "T2.F2K"));
    assert!(!is_safe_text(b"0\nSECTION\n2\nENTITIES\n0\nENDSEC\n0\nEOF\n", "a.dxf"));
    let etabs = text.replace("ProgramName=\"SAFE 2016\"", "ProgramName=\"ETABS\"");
    assert!(!is_safe_text(etabs.as_bytes(), "model.txt"));
    // Through the reader every drawing goes through.
    let d = crate::read(text.as_bytes(), "T2.$sf").unwrap();
    assert_eq!(boxes(&d).len(), 100);
}

#[test]
fn hostile_safe_files_are_refused_not_crashed_on() {
    let good = square(1.0, "N, mm, C").text();
    for (bad, why) in [
        (String::new(), "empty"),
        ("TABLE:  \"PROGRAM CONTROL\"\n   ProgramName=\"ETABS\"   CurrUnits=\"N, mm, C\"\n".to_string(), "not SAFE"),
        (good.replace("N, mm, C", "N, furlong, C"), "unknown unit"),
        (good.replace("Type=Slab", "Type=Drop"), "no slab"),
        (good.replace("GlobalX=6400", "GlobalX=1e300"), "out of range"),
        (good.replace("GlobalX=6400", "GlobalX=1e9"), "too many boxes"),
        ("TABLE: \"\n=\"=\"=\n Area= Point1=\n".to_string(), "garbage"),
    ] {
        assert!(read(bad.as_bytes(), "T.$sf").is_err(), "{why}");
    }
    // Rows that name missing points or odd values are left out with a note, the rest still read.
    let odd = good.replace("   Area=100   Point1=1", "   Area=100   Point1=999") + "   Area=101   Point1=1   Point2=2   Point3=3\n";
    let d = read(odd.as_bytes(), "T.$sf");
    assert!(d.is_err() || d.is_ok_and(|d| !d.read_notes.is_empty()));
}

#[test]
fn a_quoted_value_keeps_its_spaces_and_a_row_may_continue() {
    let row = fields("Item=\"Client Name\"   Data=\"LPC, Hà Nội\"   N=3");
    assert_eq!(get(&row, "Item"), Some("Client Name"));
    assert_eq!(get(&row, "Data"), Some("LPC, Hà Nội"));
    assert_eq!(get(&row, "N"), Some("3"));
    let t = tables("TABLE:  \"A\"\n   X=1 _\n   Y=2\n").unwrap();
    let rows = t.get("A").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!((get(&rows[0], "X"), get(&rows[0], "Y")), (Some("1"), Some("2")));
}
