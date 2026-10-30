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
