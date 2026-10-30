//! AutoCAD plot style table files (`.ctb`, `.stb`): a `PIAFILEVERSION_2.0,CTBVER1,compress` /
//! `STBVER1` line, `pmzlibcodec`, three 32-bit sizes and a zlib stream holding `key=value`
//! lines and `name{ … }` blocks. Only the settings our [`PlotStyle`] has are read: colour,
//! greyscale, screening, linetype, lineweight, end, join and fill style.

use cadcraft_color::Rgb;

use super::{CTB_STYLES, EndStyle, FillStyle, JoinStyle, MAX_NAMED_STYLES, MAX_TABLE_FILE, PlotStyle, PlotStyleKind, PlotStyleTable};

/// What every AutoCAD plot style table file starts with.
pub(super) const MAGIC: &[u8] = b"PIAFILEVERSION";
/// The codec name before the sizes and the compressed text.
const CODEC: &[u8] = b"pmzlibcodec";
/// Deepest block nesting read (the files use two levels).
const MAX_DEPTH: usize = 8;

/// The colour value that keeps the object's colour (also -1).
const OBJECT_COLOR: i64 = -1_006_632_961;
/// The linetype index that keeps the object's linetype.
const OBJECT_LINETYPE: i64 = 31;

/// A parsed `key=value` or `key{ … }` entry.
enum Node {
    Value(String),
    Block(Vec<(String, Node)>),
}

fn parse_block<'a>(lines: &mut impl Iterator<Item = &'a str>, depth: usize) -> Vec<(String, Node)> {
    let mut out = Vec::new();
    while let Some(line) = lines.next() {
        let line = line.trim();
        if line == "}" {
            break;
        }
        if let Some(key) = line.strip_suffix('{') {
            let child = if depth < MAX_DEPTH { parse_block(lines, depth + 1) } else { Vec::new() };
            out.push((key.trim().to_string(), Node::Block(child)));
        } else if let Some((key, value)) = line.split_once('=') {
            // Strings open with a quote that is never closed.
            out.push((key.trim().to_string(), Node::Value(value.strip_prefix('"').unwrap_or(value).to_string())));
        }
    }
    out
}

fn value<'a>(entries: &'a [(String, Node)], key: &str) -> Option<&'a str> {
    entries.iter().find_map(|(k, n)| match n {
        Node::Value(v) if k == key => Some(v.as_str()),
        _ => None,
    })
}

fn block<'a>(entries: &'a [(String, Node)], key: &str) -> &'a [(String, Node)] {
    entries
        .iter()
        .find_map(|(k, n)| match n {
            Node::Block(b) if k == key => Some(b.as_slice()),
            _ => None,
        })
        .unwrap_or(&[])
}

fn int(entries: &[(String, Node)], key: &str) -> Option<i64> {
    value(entries, key)?.trim().parse().ok()
}

/// The text inside the file's zlib stream.
fn inflate(bytes: &[u8]) -> Result<String, String> {
    let at = bytes.windows(CODEC.len()).position(|w| w == CODEC).ok_or("not an AutoCAD plot style table (no pmzlibcodec)")?;
    // Three 32-bit values (a checksum and two sizes) come before the stream.
    let stream = bytes.get(at + CODEC.len() + 12..).ok_or("the plot style table file is cut short")?;
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(stream, MAX_TABLE_FILE)
        .map_err(|e| format!("the plot style table file is damaged ({:?})", e.status))?;
    String::from_utf8(raw).or_else(|e| Ok(e.into_bytes().iter().map(|&b| char::from(b)).collect()))
}

/// An AutoCAD colour value: `None` keeps the object's colour.
fn color(v: i64) -> Option<Rgb> {
    if v == -1 || v == OBJECT_COLOR {
        return None;
    }
    let v = v as u32;
    let rgb = |v: u32| Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
    match v >> 24 {
        // 0xC3: an index colour in the low byte (0xFF: by object).
        0xC3 => match (v & 0xFF) as u8 {
            0 | 0xFF => None,
            aci => Some(cadcraft_color::aci_rgb(aci)),
        },
        _ => Some(rgb(v)),
    }
}

/// The linetype a plot style's linetype index stands for, where we have a matching one.
fn linetype(index: i64) -> Option<String> {
    let name = match index {
        0 => "Continuous",
        1 | 4..=10 | 17 | 18 => "DASHED",
        2 | 16 | 22 => "DOT",
        3 | 14 | 19 | 25 => "DASHDOT",
        13 | 20 | 27 => "DIVIDE",
        _ => return None,
    };
    Some(name.to_string())
}

fn style(entries: &[(String, Node)], lineweights: &[f64]) -> PlotStyle {
    let name = value(entries, "name").unwrap_or_default().trim().chars().take(255).collect::<String>();
    let mut s = PlotStyle::object(&name);
    s.description = value(entries, "description").unwrap_or_default().chars().take(1024).collect();
    s.color = int(entries, "color").and_then(color);
    // Colour policy bit 2: print in greyscale.
    s.grayscale = int(entries, "color_policy").is_some_and(|p| p & 2 != 0);
    s.screening = int(entries, "screen").map_or(100, |v| v.clamp(0, 100) as u8);
    s.linetype = int(entries, "linetype").filter(|i| *i != OBJECT_LINETYPE).and_then(linetype);
    // Index into the file's lineweight table; 0 keeps the object's lineweight.
    s.lineweight = int(entries, "lineweight")
        .filter(|i| *i > 0)
        .and_then(|i| lineweights.get(usize::try_from(i).ok()?))
        .filter(|mm| mm.is_finite())
        .map(|mm| (mm * 100.0).round().clamp(0.0, 211.0) as u16);
    s.end = match int(entries, "end_style") {
        Some(0) => EndStyle::Butt,
        Some(1) => EndStyle::Square,
        Some(2) => EndStyle::Round,
        Some(3) => EndStyle::Diamond,
        _ => EndStyle::Object,
    };
    s.join = match int(entries, "join_style") {
        Some(0) => JoinStyle::Miter,
        Some(1) => JoinStyle::Bevel,
        Some(2) => JoinStyle::Round,
        Some(3) => JoinStyle::Diamond,
        _ => JoinStyle::Object,
    };
    s.fill = match int(entries, "fill_style") {
        Some(64) => FillStyle::Solid,
        Some(65) => FillStyle::Checkerboard,
        Some(66) => FillStyle::Crosshatch,
        Some(67) => FillStyle::Diamonds,
        Some(68) => FillStyle::HorizontalBars,
        Some(69) => FillStyle::SlantLeft,
        Some(70) => FillStyle::SlantRight,
        Some(71) => FillStyle::SquareDots,
        Some(72) => FillStyle::VerticalBars,
        _ => FillStyle::Object,
    };
    s
}

/// Read an AutoCAD `.ctb` or `.stb` file named `name`.
pub(super) fn read(name: &str, bytes: &[u8]) -> Result<PlotStyleTable, String> {
    if bytes.len() > MAX_TABLE_FILE {
        return Err("the plot style table file is too large".into());
    }
    let text = inflate(bytes)?;
    let top = parse_block(&mut text.lines(), 0);
    let lineweights: Vec<f64> = {
        let mut v: Vec<(usize, f64)> = block(&top, "custom_lineweight_table")
            .iter()
            .filter_map(|(k, n)| Some((k.parse().ok()?, if let Node::Value(v) = n { v.trim().parse().ok()? } else { return None })))
            .collect();
        v.sort_by_key(|(i, _)| *i);
        v.into_iter().take(256).map(|(_, mm)| mm).collect()
    };
    let color_dependent = value(&top, "aci_table_available").is_some_and(|v| v.trim().eq_ignore_ascii_case("TRUE"));
    let mut styles: Vec<(usize, PlotStyle)> = block(&top, "plot_style")
        .iter()
        .take(MAX_NAMED_STYLES.max(CTB_STYLES))
        .filter_map(|(k, n)| match n {
            Node::Block(b) => Some((k.parse().unwrap_or(usize::MAX), style(b, &lineweights))),
            Node::Value(_) => None,
        })
        .collect();
    styles.sort_by_key(|(i, _)| *i);
    let styles: Vec<PlotStyle> = styles.into_iter().map(|(_, s)| s).collect();
    if styles.is_empty() {
        return Err("the plot style table has no plot styles".into());
    }
    let description: String = value(&top, "description").unwrap_or_default().chars().take(1024).collect();
    let table = if color_dependent {
        PlotStyleTable::color_dependent(name, &description, |aci| styles.get(usize::from(aci) - 1).cloned())
    } else {
        PlotStyleTable { name: name.into(), description, kind: PlotStyleKind::Named, styles }
    };
    Ok(table.sanitized())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An AutoCAD-style file around `text`.
    pub(crate) fn file(text: &str, kind: &str) -> Vec<u8> {
        let mut out = format!("PIAFILEVERSION_2.0,{kind},compress\r\npmzlibcodec").into_bytes();
        let packed = miniz_oxide::deflate::compress_to_vec_zlib(text.as_bytes(), 6);
        for v in [0u32, text.len() as u32, packed.len() as u32] {
            out.extend(v.to_le_bytes());
        }
        out.extend(packed);
        out
    }

    const CTB: &str = "description=\"Office pens
aci_table_available=TRUE
scale_factor=1.0
plot_style{
 0{
  name=\"Color_1
  color=-1023475712
  color_policy=1
  screen=100
  linetype=31
  lineweight=8
  end_style=2
  join_style=5
  fill_style=73
 }
 1{
  name=\"Color_2
  color=-1006632961
  color_policy=3
  screen=50
  linetype=1
  lineweight=0
  end_style=4
  join_style=0
  fill_style=64
 }
}
custom_lineweight_table{
 0=0.0
 1=0.05
 2=0.09
 3=0.1
 4=0.13
 5=0.15
 6=0.18
 7=0.2
 8=0.25
}
";

    #[test]
    fn a_ctb_file_reads_colours_lineweights_and_styles() {
        let t = read("office.ctb", &file(CTB, "CTBVER1")).unwrap();
        assert_eq!(t.kind, PlotStyleKind::ColorDependent);
        assert_eq!(t.description, "Office pens");
        assert_eq!(t.styles.len(), CTB_STYLES);
        let red = t.by_color(1).unwrap();
        assert_eq!(red.color, Some(Rgb(255, 0, 0)), "0xC2rrggbb is a true colour");
        assert_eq!(red.lineweight, Some(25));
        assert_eq!(red.end, EndStyle::Round);
        assert_eq!(red.join, JoinStyle::Object);
        assert!(red.linetype.is_none() && !red.grayscale);
        let two = t.by_color(2).unwrap();
        assert_eq!(two.color, None, "-1006632961 keeps the object colour");
        assert!(two.grayscale);
        assert_eq!(two.screening, 50);
        assert_eq!(two.linetype.as_deref(), Some("DASHED"));
        assert_eq!(two.lineweight, None, "index 0 keeps the object lineweight");
        assert_eq!((two.join, two.fill), (JoinStyle::Miter, FillStyle::Solid));
        assert_eq!(t.by_color(3).unwrap().color, None, "colours the file leaves out keep the object's");
    }

    #[test]
    fn an_stb_file_reads_named_styles() {
        let text = "description=\"
aci_table_available=FALSE
plot_style{
 0{
  name=\"Normal
  color=-1006632961
  lineweight=0
 }
 1{
  name=\"Thick black
  color=-1040187392
  lineweight=2
 }
}
custom_lineweight_table{
 0=0.0
 1=0.05
 2=0.5
}
";
        let t = read("plans.stb", &file(text, "STBVER1")).unwrap();
        assert_eq!(t.kind, PlotStyleKind::Named);
        let thick = t.by_name("thick black").unwrap();
        assert_eq!(thick.color, Some(Rgb(0, 0, 0)));
        assert_eq!(thick.lineweight, Some(50));
        assert!(t.by_name("Normal").is_some());
    }

    #[test]
    fn damaged_files_are_refused_without_panicking() {
        assert!(read("x.ctb", b"PIAFILEVERSION_2.0,CTBVER1,compress\r\n").is_err());
        assert!(read("x.ctb", b"PIAFILEVERSION_2.0,CTBVER1,compress\r\npmzlibcodec\0\0\0\0\0\0\0\0\0\0\0\0garbage").is_err());
        let mut cut = file(CTB, "CTBVER1");
        cut.truncate(cut.len() / 2);
        assert!(read("x.ctb", &cut).is_err());
        assert!(read("x.ctb", &file("plot_style{\n", "CTBVER1")).is_err(), "no styles");
        let deep = "a{\n".repeat(10_000);
        assert!(read("x.ctb", &file(&deep, "CTBVER1")).is_err());
    }
}
