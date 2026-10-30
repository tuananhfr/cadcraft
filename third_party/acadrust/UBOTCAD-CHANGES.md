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
