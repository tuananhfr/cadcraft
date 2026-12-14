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
| AI: doors ignore a newly indicated location | Explicit rehosting, old-gap healing, retained id and undo are covered by engine regressions. Live app/tool verification is required for the candidate. |
| AI: inaccurate walls/columns from files | The supplied DWG contains multiple plans and INSUNITS=inch. Its mm geometry matches the architectural PDF dimensions; native detection finds no wall runs under the declared units and finds runs under verified mm. Test the new override on this same file without changing its header. |
| AI: unwanted/reappearing hatch | The original failure was reproduced before the fix. Regression coverage includes later door edits, re-enable and mixed filled/bare wall junctions. |
| C3: missing Xrefs | The supplied DWG reports one missing title-frame Xref. The user confirmed the referenced files are unavailable and authorized synthetic alternatives. Verify relative paths, picked-file reload, missing and nested references with generated fixtures; exact source-file comparison remains unavailable. |
| C4: F7/grid | Baseline browser testing reproduced the reserved-shortcut filter failure at native DPI 100%, 125%, 150% and 200%. The filter is corrected; repeat on the candidate. |
| C5: dynamic block text | Preserve existing anonymous/cached block data. A synthetic NX-06 label exercises alignment, rotation, mirrored/nonuniform insert scales and repeated parameter changes through DXF/DWG reopen. Exact workbook fixture comparison remains unavailable. |
| C6: architectural dimension ticks | Existing DIMTSZ/ArchTick geometry and roundtrip regressions apply. The original failing workbook drawing is still needed for exact comparison. |
| C7: pointer offset | Baseline actual toolbar clicks and resulting geometry pass at native DPI 100%, 125%, 150% and 200%. CDP-only DPI emulation caused a canvas bitmap mismatch and was discarded as a measurement error. Repeat native-DPI checks on the candidate; no arbitrary pointer offset was added. |
| C8: MVSETUP/EXTRIM/DIM | Shared commands and JSON/interactive/undo regressions; DIMLINEAR select-object regressions also pass in the initial command run. |
| C9: A3 rectangle | Nonzero-origin size entry, absolute-coordinate distinction and Dimensions regressions pass in the initial command run. |
| C10: XL/DLI | Viewport linetype fix plus renderer regression; DLI's existing object/segment selection is retained and tested. |
| C11: crosshair gaps | Regression covers wide and portrait canvases, including off-centre cursors. Visual verification remains part of the candidate checks. |

## Validation record

Architecture edit: 32 tests pass, including mixed filled/bare wall junctions.
Command feedback: 8 tests pass, including the A3 paper dimensions and orientation;
DIMLINEAR: 3 pass; rectangle/ortho: 4 pass; command registry: 14 pass.
Final candidate and file-fidelity validation is recorded when those checks finish.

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

No customer DWG, PDF, extracted page or screenshot is committed here. Their
inspection artifacts stay in the local feedback-review directory.
