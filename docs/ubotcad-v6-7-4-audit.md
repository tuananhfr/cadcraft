# UbotCAD V6.7.4 data preservation update

Date: 2026-11-06. Source baseline: `9141c7b6078a571068585704cb46e57d6c26046d`
(UbotCAD 0.10.10). Branch: `codex/ubotcad-v6.7.4-data-safety`.
V6.7.4 identifies the supplied requirements, not a new packaged application version.

## Scope and inputs

Read all six V6.7.4 implementation volumes, the V6.7.3 audit, the standalone v3
specification, both readmes/runbooks, the test registry and release/fixture JSON.
Reviewed all four supplied screenshots; they show document handoffs, not CAD defect
reproductions. The supplied registry contains **45** rows, although the handoff
screenshot says 43. Retain every supplied test ID.

Local evidence is outside the source tree at
`C:/project/ubotcad-update-20261106`. The input manifest records SHA256 hashes of
all eight original supplied files. The two ZIP archives and the outer LPC RAR
were extracted there. The nested font archives were listed and kept separate;
no font was installed or bundled. No user drawing, font, screenshot or reference
output is committed as a test fixture or distributable asset.

The existing CAD runtime is native Rust/egui/wgpu and Rust/WASM. The proposed
HTTP APIs in standalone v3 are design contracts; they are not assumed to exist.
The previous V6.6 audit remains evidence for its own revision and gates only.

## Verified defects and patch

Two synthetic regression cases failed on the unchanged source before the fix:

| ID | Trigger and root cause | Result of patch |
|---|---|---|
| CAD674-CLIP-01 | Source INSERT refers to `*u1`, definition is `*U1`, destination already has an unrelated `*U1`. Clipboard block maps used case-sensitive keys, while drawing block lookup is case-insensitive. | Canonical block-map keys and case-insensitive definition lookup keep the reference pointing at the imported block. Applies to INSERT and dimension block references. |
| CAD674-CLIP-02 | Source block-content MLEADER refers to a generated block whose name exists in the destination. The definition was copied under a fresh name but the MLEADER content reference was never remapped. | MLEADER block content uses the same block/attribute remapping as INSERT. Attribute text-style dependencies are collected as well. |

Both failures used a source line of length 12 and an unrelated destination block
with length 99. Previously the pasted reference selected the length-99 block.
The fix preserves both definitions and selects the length-12 geometry.

Changed production module: `crates/engine/src/cmd/clipboard.rs` (`Used::note`,
`merge`, `block_names`, `adopt`, `remap_insert`). The command schema, drawing
format and user preference format are unchanged. No migration is required.

Regression: `crates/engine/tests/clipboard_v674.rs`. Each case checks pasted block
geometry, unchanged destination geometry, DXF and DWG save/reopen, complete
drawing restoration by one Undo, and correct Redo. These are synthetic data
contracts, not professional acceptance of all CLIP402/CLIP405/CLIP406 conditions.

Before: **0 passed / 2 failed** (`v674-before.log`).
After: **2 passed / 0 failed** (`v674-after.log`).
Final validation: **3,781 passed / 0 failed / 11 manual-corpus cases ignored**
across **443 targets**, native workspace with both `licensing` and `picore`.
Strict workspace/all-target Clippy and web Clippy passed (`-D warnings`).
Formatting passed for 16 packages, asset attribution for 26 files, layering for
16 crates, and WASM checks for all 11 safe libraries. Logs and source hashes are
in the local `validation-receipt.json`; the older 3,779-test baseline is separate.

The full parallel workspace runs exposed a pre-existing test isolation failure
in `fonts/src/lib.rs`: legacy-font tests compare two layouts while other tests
change process-wide preferences or register fonts, resetting fallback caches.
Guarding only the legacy readers was insufficient: the second run still failed
because the hostile-font and static-font registration tests did not hold the
same lock. Those two mutators and the legacy/CJK comparison readers now all use
the existing `ttf::test_lock()`. Changes are in test bodies in `fonts/src/lib.rs`
and `fonts/src/craft_fonts.rs`; production font behavior is unchanged.
Keep both failure logs (`workspace-initial-font-race.log`,
`workspace-second-font-race.log`). The earlier five successful 32-thread runs
were insufficient evidence on their own; final acceptance uses a new complete
workspace run and checks the final font-test binary separately.
The final full workspace run passed. The final workspace font-test binary also
passed ten further 69-case runs, alternating default and 64-thread execution
(`font-parallel-final.log`).

## Source map for acceptance work

| Requirement group | Existing code located | Remaining verification |
|---|---|---|
| UX101–UX107 | `ui-egui/src/{docking,dock_clamp}.rs`, `wsprofile/apply.rs` | Device/DPI/monitor, focus, crash restore and professional UI checks |
| EXT201–EXT206 | `ui-egui/src/appload.rs`, `engine/src/lisp/mod.rs` | Real LPC LISP input/output and compatibility reports; no LISP source was supplied here |
| CMD301–CMD310 | `engine/src/cmd/file/pgp.rs`, `engine/src/cmd/mod.rs` | Exact acceptance cases, conflict policy and command-specific integration |
| CLIP401–CLIP407 | `engine/src/cmd/clipboard.rs` | This patch covers two concrete remapping failures; full graph, collision policy and OS permission matrix remain |
| FONT401–FONT404 | `engine/src/cmd/fonts.rs`, `fonts/src/substitution.rs` | Licensed font mapping and engineer-approved Vietnamese render/PDF goldens |
| DWG405 | `io/src/lib.rs`, `dwg/src/lib.rs` | Layout/Xref/CTB/STB semantic roundtrip with independent oracle |
| NAV501–NAV505 | `engine/src/navigation.rs`, `ui-egui/src/canvas/navigation.rs` | Real device and viewport acceptance, approved outlier policy |
| PERF501–PERF505 | `render/src/lib.rs`, `ui-egui/src/canvas.rs` | Raw traces on specified hardware, GPU-loss testing and 8–10 hour soak |

Paths in this table are relative to `crates/`. They identify implementation
locations, not proof that every listed acceptance condition passes. The local
`test-registry.json` preserves the 45 supplied IDs with that distinction.

## LPC library inventory

The outer RAR contains eight DWG files and two nested font RARs. The existing
0.10.10 CLI successfully parsed all eight extracted drawings with
`drawing.inspect`. SHA256 before and after each inspection matches. Evidence:
`input-manifest.json`, `library-manifest.json`, `dwg-inspection.json` and raw
`dwg-inspection/` output in the local evidence folder.

The existing CLI binary's SHA256 and version are recorded; its exact source
commit is not embedded. Therefore this inventory is **PARSED_NOT_VERIFIED**,
not patch validation or an independent semantic oracle. No inference about
standards compliance is made from filenames. Font redistribution rights,
approved LPC standards profile and independent drawing/PDF expected results
remain unknown. Inspection did not save or rewrite any supplied DWG.

A subsequent roundtrip smoke wrote eight **new** DWG files under the local
`roundtrip/` directory and reopened them. All eight source hashes remained
unchanged. Seven summary comparisons were exactly equal. The hatch-library
summary differs only in layer linetype spelling (`CONTINUOUS` → `Continuous`);
CAD table lookup is case-insensitive. Raw differences remain in
`roundtrip-summary.json`. Entity counts/types and the compared block/style/layout
summaries showed no other differences. This same-engine summary check does not
compare every entity property, foreign object or rendered/printed result and
must not be treated as full semantic acceptance.

## Remaining priority work and release state

| Priority | Work | Required input or next action |
|---|---|---|
| P1 candidate | Different named blocks currently retain destination definitions | Reproduce affected real workflow; define approved reuse/rename/reject policy, then add scoped regression. This patch fixes generated-block reference failures and does not change the named-block policy. |
| P0/P1 candidate | DWG, proxy/dynamic objects, layouts/Xref and plot fidelity | Semantic before/after inventory and independent golden oracle; parsing alone does not establish lossless roundtrip |
| P1 candidate | LPC LISP compatibility and specialist quantities | Supply actual scripts and engineer-reviewed expected geometry/quantities |
| P1 candidate | Font, hatch, DIM and plot standards | Approved versioned LPC profile, licensed font choices, PDF references |
| Acceptance | Hardware performance and endurance | Specified Ryzen/GT730 device, repeatable baseline and soak traces |
| Release | Independent review, UAT, canary and rollback rehearsal | Tech Lead/QA and KTS/KS sign-off; no production approval has been recorded |

Severity entries above are candidates pending reproduction, not proven failures.
G0 is partial; G1 design approval, full G3 goldens/performance, G4 UAT and G5
release approval remain pending. This branch is a review candidate, not an
accepted release. No production merge, deployment, installer build or upload
is part of this update.

Rollback: revert this source patch and its synthetic regressions on the review
branch; no file format or stored preferences migration needs reversal. This
source rollback is not a substitute for the required operational rollback drill.
