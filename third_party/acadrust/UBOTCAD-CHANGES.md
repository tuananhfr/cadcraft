# Changes to acadrust in UbotCAD

This directory is [acadrust](https://github.com/hakanaktt/acadrust) 0.6.8 as published on crates.io
(upstream commit `afffe4697b09f31f24080cc7a2a44928caeb3640`), licensed under the Mozilla Public
License 2.0 (`LICENSE`). The modified files stay under the MPL-2.0. Left out of the crates.io
package: `tests/`, `examples/`, `.github/`, the dev-dependencies and the release profiles.

UbotCAD (the UbotBuild build of CADCraft) uses it in `crates/dwg` to convert DWG to and from DXF.

## Modifications

2026-10-30 · DXF that AutoCAD 2025 opens. A drawing with dynamic blocks or a layer index, converted
from DWG to DXF by acadrust 0.6.8 (or saved back to DWG through it), made AutoCAD refuse the whole
file. Four objects were written differently from AutoCAD's own DXF; each one alone was enough:

| Object | acadrust 0.6.8 wrote | Now (as AutoCAD writes it) | File |
|---|---|---|---|
| `ACDB_DYNAMICBLOCKPROXYNODE` | `100 AcDbDynamicBlockProxyNode` after the `AcDbEvalExpr` part | no marker after `AcDbEvalExpr` | `src/io/dxf/writer/section_writer.rs` |
| `BLOCKLOOKUPPARAMETER` | `100 AcDbBlockLookupParameter`, then 94, 303, 304 | `100 AcDbBlockLookUpParameter`, then 303, 304, 94 | `src/io/dxf/writer/section_writer.rs` |
| `BLOCKLOOKUPGRIP` | `100 AcDbBlockLookupGrip` (the class name) | `100 AcDbBlockLookUpGrip` | `src/io/dxf/writer/section_writer.rs` |
| `LAYER_INDEX` | `90 0` before the first entry | entries only: `8`, `360`, `90` each | `src/io/dxf/writer/section_writer.rs` |

The DXF reader (`src/io/dxf/reader/section_reader.rs`) reads both forms: the "LookUp" markers map to
the sections it looks up (`dynamic_dxf_subclass`), and a layer index's first 90 is a header only
when no entry precedes it, so the first entry keeps its count in AutoCAD's files.

How it was found: each of the four was removed in turn from DXF files written by acadrust 0.6.4
from real drawings, and AutoCAD 2025 (`accoreconsole`) opened a file only when all were fixed
(UbotBuild `scripts/interop/fix_acadrust_dxf.py`, `docs/interop/run-2026-10-30.md`). 0.6.8 had
already fixed the two others found then (`BLOCKALIGNMENTGRIP` orientation as 140/141/142, no
`70 -9999` in `BLOCKVISIBILITYPARAMETER`). Regression tests: CADCraft
`crates/dwg/tests/dynamic_block_dxf.rs`.

2026-10-30 · DWG that AutoCAD 2025 opens. DWG files saved by UbotCAD from real drawings (through its
R2000 DXF) were refused by AutoCAD (`ErrorStatus=53`) or showed Vietnamese names as `\U+XXXX`:

| Fault | Fix | File |
|---|---|---|
| A null handle in extended data (`1005 0`, which AutoCAD writes in the `ACAUTHENVIRON` data of block records) was dropped by the DXF writer, leaving the application with no values | written as `1005 0`; a handle to an omitted object is written null instead of dropped | `src/io/dxf/writer/section_writer.rs` |
| The DWG writer wrote an application with no extended data as size 0, which is the end-of-data marker, so the rest of the object was read from the wrong place | applications with no data are not written | `src/io/dwg/dwg_stream_writers/object_writer/common.rs` |
| The DXF readers kept a `\U+XXXX` escape as text when the declared code page holds the character (0.6.8, issues #191/#209/#213/#216), and in UTF-8 DXF; AutoCAD 2025 decodes it in both (`\U+00E0` in an ANSI_1252 R2000 DXF and in an R2018 DXF reads as `à`) | every escape in DXF text is decoded; the DWG readers are unchanged | `src/io/dxf/reader/text_reader.rs`, `src/io/dxf/reader/binary_reader.rs` |

How it was found: objects, then table records, then blocks were removed from UbotCAD's DXF of a
drawing in halves until the DWG written from it opened in AutoCAD; the two blocks left were the only
ones whose record had `ACAUTHENVIRON` data. Regression tests: CADCraft
`crates/dwg/tests/xdata_null_handle.rs`, `crates/dwg/tests/cif_escapes.rs`.

2026-10-30 · Render presets and data links in DWG. Two drawings saved as DWG by UbotCAD were still
refused by AutoCAD (`ErrorStatus=53`), one over its mental ray render preset, the other over its
data links:

| Fault | Fix | File |
|---|---|---|
| The class version of render presets (the first 90 of `AcDbRenderSettings`) was shifted by file version: read one lower from R2013+ DWG and DXF, written one higher. AutoCAD 2025 stores the same value (2 for its mental ray and RapidRT presets) in DXF 2000 to 2018 and in DWG 2007 to 2018, so a preset read from the R2000 DXF of UbotCAD's DWG bridge was written as 3 into R2018 DWG | the class version is read and written as stored, in every version | `src/io/dwg/dwg_stream_readers/object_reader/class_object.rs`, `src/io/dwg/dwg_stream_writers/object_writer/class_object.rs`, `src/io/dxf/reader/section_reader.rs`, `src/io/dxf/writer/section_writer.rs` |
| `DATALINK` was read and written with a string after each linked object, and without its data map. AutoCAD's DXF has `94` count, a `330` per linked object, the `360` hard owner, then the `305 CUSTOMDATA` map (count, then a key and an AcValue each); its DWG has the same, with bit 8 of the option set when the map follows (10 in DWG for the 2 of the DXF). Reading a link to tables ran off its record, and an Excel link lost its connection string, source date and update options | `DataLinkCustomData` holds the handle only; `DataLink::data_map` holds the map (`TableCustomData`, read and written with the table value code); the option bit is set and cleared in DWG only | `src/objects/class_object.rs` and the four files above |

How it was found: object types were removed from UbotCAD's DXF in halves until the DWG written from
it opened in AutoCAD, leaving `MENTALRAYRENDERSETTINGS` for one drawing and `DATALINK` for the other.
The preset's record was then identical bit for bit to AutoCAD's but for the class version; AutoCAD
2025 exported the drawing at each DXF and DWG version to show what it stores. The data link's layout
was decoded from AutoCAD's DWG records against the DXF AutoCAD exports for them; all three links of
that drawing are now written bit for bit as in AutoCAD's DWG. Regression tests: CADCraft
`crates/dwg/tests/render_settings_version.rs`, `crates/dwg/tests/datalink.rs`.

2026-10-31 · Clockwise hatch arc edges from DWG. A boundary arc that runs clockwise came out of a DWG as
its complement: a 0.004° arc of a large circle as almost the whole circle, and a 73° arc as 287°.
The hatch drew over a different region, and the drawing's extents grew by its size.

| Fault | Fix | File |
|---|---|---|
| DWG stores a clockwise arc edge's angles as DXF does, 360° minus each (AutoCAD 2025 writes the same numbers to both). The model holds the true angles (the DXF reader and writer convert, and explode and hatch sampling expect them), but the DWG reader took the stored ones as true and the DWG writer wrote the true ones | the DWG reader and writer convert as the DXF reader and writer do | `src/io/dwg/dwg_document_builder.rs`, `src/io/dwg/dwg_stream_writers/object_writer/entities.rs` |

Still inconsistent upstream, not used by UbotCAD: `src/io/dxf/writer/r12.rs` and
`src/entities/modification/transform.rs` treat a clockwise edge's angles as the stored (mirrored) ones.

How it was found: a customer drawing's extents in UbotCAD went far past AutoCAD's (ZOOM Extents); the
hatches doing it had arcs with bulges of −3 and −57 075 after reading, and the DXF AutoCAD exported
for the same hatch had 270.0016°/270.0056° where acadrust's had 89.998°/89.994°. After the fix the
drawing's extents match AutoCAD's to the unit (UbotBuild interop G02).

## 2026-10-31 (2): table style text styles in DXF

- `src/io/dxf/writer/section_writer.rs` (`write_table_cell_style`): a TABLESTYLE read from DWG names each cell type's text
  style by handle only; the DXF writer wrote the default `Standard` name instead. It now writes the name of the text style
  the handle refers to (G02: `ketcau-2` / `ketcau-1`, text styles of fixed height 250 / 500).

## 2026-11-11: formula and field cells of R2007 and older tables

- `src/io/dwg/dwg_stream_readers/object_reader/entities.rs` (`read_table_cell_data`): in the pre-R2010 cell layout a text
  cell's handle is its FIELD (DXF `344`), where a formula cell (`\AcExpr (I3*H3/1000*K3)`) keeps its value. The reader kept
  it only as `value_handle`, so the DXF writer wrote no `344` and the cell came out empty (an LPC steel schedule lost its
  numbering and every weight column). It is now also the cell content's `field_handle`.
- `src/io/dwg/dwg_stream_writers/object_writer/entities.rs` (`write_table_cell_data`): the legacy cell handle falls back to
  the content's `field_handle` as it does to its block, so a field cell read from DXF keeps its field in the DWG.
  Regression test: CADCraft `crates/dwg/tests/table_field_cells.rs`.
