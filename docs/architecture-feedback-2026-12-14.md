# Architectural feedback — UbotCAD 0.10.64 candidate

Scope: the four AI feedback items and rows 3–11 of the **UBOT CAD** sheet in
the architectural department's feedback workbook. Desktop and web use the same
engine and UI changes. Publication and real-file acceptance are separate checks.

## Changes

- A wall can explicitly keep or remove its fill with `fill: true|false`, including
  `edit` by wall id. The choice survives door recuts, wall rebuilds and later
  batches. Bare and filled walls at a junction keep separate fill areas. The
  batch-wide `wall_fill` option remains an explicit override.
- An opening can be corrected onto another wall with `edit`, its existing id,
  an explicit `wall` id and `at`. Both host components are rebuilt in one undo
  transaction; the previous gap closes. A move without an explicit new host
  still cannot leave its wall.
- `drawing.detect` accepts an explicit read-only `units` override after physical
  dimensions have verified a discrepancy with INSUNITS. It changes detection
  tolerances on a copy, preserving the drawing and its source header.
- `REC` accepts an unambiguous size such as `420x297`, `420X297` or `420×297`
  after the first corner. Absolute points, `@dx,dy`, Dimensions and Rotation keep
  their existing meanings.
- `MVSETUP` creates a scaled model border and limits, or a new paper layout with
  one viewport at the requested scale. Existing model objects are not resized.
- `EXTRIM` trims crossing lines, arcs, circles and 2D polylines on the selected
  side of a line, circle or closed 2D polyline. Non-crossing objects and locked
  layers stay. The command is one undo step. Other boundary/entity types and
  the advanced MVSETUP viewport wizard are outside this implementation.
- XLINE/RAY use the resolved layer's linetype in viewport-backed display lists
  instead of bypassing the stroke renderer. Full crosshairs reach all edges on
  wide, portrait and off-centre canvas positions.
- Web F7 now reaches the grid shortcut: it was incorrectly included in the
  browser-reserved shortcut filter even though the web host already intercepted it.

The paired pi-core change defaults only **new** walls to `fill: false`, preserves
existing fill choices, exposes the opening-host correction and verified detection
units, and guides the agent to inspect the right plan before editing. Text-only
PDF extraction is not treated as coordinate evidence.

## Acceptance register

| Feedback | Evidence / remaining acceptance |
| --- | --- |
| AI: axis-head direction | Use the selected object and its actual transform; the exact failed AI-created head still needs comparison. No blanket transformation of imported blocks. |
| AI: doors ignore a newly indicated location | Explicit rehosting, old-gap healing, retained id and undo are covered by engine regressions. The actual pi-core CAD tools also rehosted the opening successfully on the native 0.10.64 app. |
| AI: inaccurate walls/columns from files | The supplied DWG contains multiple plans and INSUNITS=inch. Its mm geometry matches the architectural PDF dimensions. Live CAD tools on native 0.10.64 detect 38 wall runs in the selected floor with verified mm; INSUNITS remains 1 before and after. This verifies reading/calibration, not an exact reconstruction of every wall or column. |
| AI: unwanted/reappearing hatch | The original failure was reproduced before the fix. Regressions and live CAD tools cover later door edits, re-enable, removal and mixed filled/bare wall junctions. |
| C3: missing Xrefs | The user confirmed the missing reference files are unavailable and authorized synthetic alternatives. Native 0.10.64 passes generated relative paths, nested load, missing-child geometry, missing-parent status and reload; the reloaded frame is rendered and inspected. Browser Xref attachment passes 6 checks, including the file picker, insertion point, scale and rotation. Exact source-file comparison remains unavailable. |
| C4: F7/grid | Baseline browser testing reproduced the reserved-shortcut filter failure at native DPI 100%, 125%, 150% and 200%. Candidate 0.10.64 hides/restores the grid at all four levels. The actual native F7 key also toggles GRIDMODE off/on. |
| C5: dynamic block text | All 13 dynamic-authoring tests pass. A synthetic NX-06 label keeps its bounds through alignment, rotation, mirrored/nonuniform insert scales, repeated parameter changes and DXF/DWG reopen. Browser dynamic authoring also passes 5 checks. Exact workbook fixture comparison remains unavailable. |
| C6: architectural dimension ticks | All four release dimension-style tests pass, including DIMTSZ stroke ticks and filled ArchTick geometry after DXF/DWG reopen. The original failing workbook drawing remains unavailable for exact comparison. |
| C7: pointer offset | Actual toolbar clicks and resulting geometry pass on baseline and candidate at native DPI 100%, 125%, 150% and 200%. CDP-only DPI emulation caused a canvas bitmap mismatch and was discarded as a measurement error. No arbitrary pointer offset was added. |
| C8: MVSETUP/EXTRIM/DIM | Shared commands and JSON/interactive/undo regressions; DIMLINEAR select-object regressions also pass in the initial command run. |
| C9: A3 rectangle | Engine regressions pass. Browser toolbar invocation, origin 1000,2000 and size 420x297 produce a 420-by-297 landscape rectangle in copied DXF at all four DPI levels. |
| C10: XL/DLI | Viewport linetype fix plus renderer regression; DLI's existing object/segment selection is retained and tested. |
| C11: crosshair gaps | Regression covers wide and portrait canvases, including off-centre cursors. Native 0.10.64's off-centre full-crosshair screenshot was inspected: both axes reach the canvas edges. |

## Validation record

Architecture edit: 32 tests pass, including mixed filled/bare wall junctions.
Command feedback: 8 tests pass, including the A3 paper dimensions and orientation;
DIMLINEAR: 3 pass; rectangle/ortho: 4 pass; command registry: 14 pass.
Additional file validation: arch_adopt 22, dynamic_authoring 13, Xref picked-file
10 generated cases pass. The optional external LPC fixture test returns without
running when XREF_LPC_DIR is absent; it is not real-file acceptance. IO attributes
3, drawing fidelity 6 and dimension-style roundtrip 4 pass. Browser DPI/F7/REC:
20/20 pass; Xref attachment: 6/6; dynamic authoring: 5/5. The frontend production
build passes its startup-file check (41 JS/CSS files present and nonempty).

The supplied DWG also opens in WASM through the supported plain file-input path
(the headless test disables the OS linking picker). Copied model DXF contains
190 dimensions and 681 block references among 5,730 records, including attribute
and sequence records; INSUNITS remains 1. Its multi-plan view was inspected and
no JavaScript exception occurs. The file still reports the unavailable frame
Xref and four missing source fonts, rendered with licensed fallback fonts. Exact
source typography cannot be accepted without those fonts. Font notices for the
unchanged pinned font revision are retained in the web distribution.

The first dimension test run exposed a harness counting error: DimGeometry.fills
contains triangles, not individual vertices. Two architectural ticks have four
triangles (twelve vertices); the assertion was corrected without changing the
dimension renderer. The corrected harness passes using the normal release test
configuration; an attempted non-LTO harness did not link the release libraries
and was discarded.

Renderer library: 109 pass, including XLINE/RAY layer linetypes. UI library:
514 pass, one ignored and six failures in existing closing, missing-block dialog,
save-to-file and translation checks. The new full-crosshair and web-F7 checks pass.
The translation failures list existing CUI/inquiry labels, notices and a font
message; none list the commands or messages introduced by this change.

Repository-wide CI is blocked by existing formatting in constraints/tests/dof.rs,
five unattributed pre-existing golden PNGs, and two existing unregistered crates
in the layer gate. Strict scoped Clippy encounters existing netlpc and vddlg
lints; the changed libraries pass with those five lint categories allowed on
the command line only. No unrelated source or gate policy was changed.

Native 0.10.64 was built with licensing and Pi integration, pinned fonts and the
static MSVC runtime. Its live tool, Xref and F7/crosshair checks use an isolated
profile and generated drawings; the supplied DWG was only read. Pi-core passes
Biome and root/web TypeScript checks after rebasing onto the latest main. Full
gateway QA cannot run here because its Docker dependency is unavailable; the
live CAD check calls the real CAD tools through a native control-channel bridge.

No customer DWG, PDF, extracted page or screenshot is committed here. Their
inspection artifacts stay in the local feedback-review directory.
