# UbotCAD V6.6 implementation and verification

Date: 2026-11-05. Candidate: **0.10.9**, based on `b1b3654` (0.10.8).
Owner of this integration: Codex. Reviewer and professional UAT owners: pending assignment.
This is a branch/staging report, not a production release or professional acceptance.

## 0.10.10 integration candidate — 2026-11-06

This candidate combines Tuan Anh PHAM's GitLab main `6748a8b` (including the
pi-core integration through `452ae82`) with the V6.6/input follow-up `1aeb9ba`.
The merge was clean. Windows packaging must enable both `picore` and `licensing`;
its default pi-core endpoint remains the upstream company endpoint. Pairing and
live account access are not performed by automated local tests. The earlier test
counts and artifact hashes below describe 0.10.9 only; new validation and checksums
must be recorded for 0.10.10. The remaining professional, device, mouse and soak
acceptance conditions still apply.

Integration validation:3779 tests passed across442 targets,0 failed,11 existing
manual/corpus cases ignored, with both desktop `picore` and `licensing` enabled.
Strict workspace/all-target Clippy, strict web Clippy,11-library WASM checks,
16-package formatting,26 asset attributions and16-crate layering all passed.
These results use `v1010-` logs and `v1010-validation.json` outside the source tree.
They validate the merged build; live user pairing and the remaining UAT are not
replaced by the offline pi-core fake-server and contract tests.

## Inputs and boundaries

The supplied folder `UBcad - Pan zoom - ý kiến của thường 0511` contains the separate
`01_Navigation_Engine_Rendering.docx` specification, an index screenshot and
`UbotCAD_V6_6_FINAL_6_Tap.zip`. All six documents in the archive were read. Original
files in Downloads are read-only; none are incorporated as assets or test fixtures.

The specified runtime has been verified against the repository: Windows uses native
Rust/eframe/egui/wgpu, the browser uses the same CAD UI compiled to WASM with WebGPU
or WebGL2; `?cpu` is the existing CPU canvas path. There is no React/Electron CAD
renderer to optimise. Backend/application shell code is outside the CAD engine.

No Autodesk code, fonts, templates, artwork or generated reference files are added.
No compiled FAS/VLX runtime is advertised. Existing LPC rewrites remain limited to
the functions documented in `lpc-tools.md`.

## Ticket register

`IMPLEMENTED` below means source exists and is included in the candidate; the final
gate results and exact artefact hashes belong in the evidence manifest. Existing
functionality is identified rather than implemented again. `PARTIAL` and `BLOCKED`
must not be promoted to UAT/RELEASED by an automated test.

| Ticket | Source and implementation | Verification or remaining condition | State |
|---|---|---|---|
| A01 Canvas First | `ui-egui/src/docking.rs`, `dock_clamp.rs`: close removes dock nodes; nested split limits now use the actual parent size | `ui-egui/tests/navigation_v66.rs`: released canvas width and wheel hit testing at 1366/1920/3840; `tests/dock_clamp.rs` | IMPLEMENTED |
| A02 Dock Manager | Existing `docking.rs`, `autohide.rs`, `dock_stack.rs`, `wsprofile/apply.rs`: close, collapse, pin, float, four dock sides and screen remapping | 100 dock cycles in `tests/dock_clamp.rs`, existing `docking_workflows`, `ws_integrity`, `ws_screen` | IMPLEMENTED |
| A03 Popup | Existing install hint remains dismissible; new `notifications.rs` keeps bounded status history after transient messages disappear; Help > Notifications supports Close/Esc and explicit Clear | Notification regression; popup and command-focus browser checks. Session notification history is not a cloud log | IMPLEMENTED |
| A04 Workspace | Existing Architecture/Structure and tiled viewports; new Beginner/Expert presets, top drawing tabs and one-line Expert command line | `ws_profile`, `ws_persist`, `vports`; PI ID/server sharing remains conditional on the authorised ProfileStore integration and account policy | PARTIAL |
| A05 UI fonts | Existing `theme.rs`, `density`, `i18n`: interface font remains separate from the drawing font; new labels translated to Vietnamese | Existing DPI/density tests; visual inspection at 100–200%. Three professional user groups still need to review wording/contrast | PARTIAL |
| B01 AP/APPLOAD | Existing `appload.rs`, `opening.rs`, browser `lisp_library.rs`: native picker or explicit browser selection, no server upload | Existing `lisp_files`, browser APPLOAD regression; cancel must keep the drawing | IMPLEMENTED |
| B02 Lifecycle | `engine/src/lisp/mod.rs`: parse before replacing cached source; failed loads restore previous symbols and source, including asynchronous completion | New failed reload regression plus existing reader line/column and APPLOAD history tests | IMPLEMENTED |
| B03 AutoLISP API | Existing `engine/src/lisp/{read,eval,builtins,input}.rs`; `lpc-tools.md` lists LPC scope; no opaque VLX/.NET compatibility claim | Existing API/LPC tests; unprovided source/rules for other specialist tools are still required | PARTIAL |
| B04 Sandbox | Existing trust/file sandbox and memory quotas; step budget now also stops interactive infinite loops, bypasses a restarting error handler and restores drawing changes | New interactive runaway test, existing memory/panic/sandbox tests; approvals remain user-only | IMPLEMENTED |
| B05 Structural tools | Existing VBARUN rewrites TUB12–TUB43/TKTHEP/SLD, `engine/tests/lpc_vbarun.rs` | Engineer-approved input/output pairs are required for specialist acceptance and unprovided tools | BLOCKED |
| C01 Cross-window | Existing system DXF clipboard plus COPYBASE/PASTECLIP/PASTEORIG/PASTEBLOCK; browser permission boundary unchanged | Existing clipboard unit/E2E checks and cross-window regression; 1000-entity workflow | IMPLEMENTED |
| C02 Deep clone | `engine/src/cmd/clipboard.rs`: existing nested/dynamic block copying; colliding text/dimension/mleader/table styles now retain their own semantics under deterministic names | New `v66_workflows` contract; repeated paste reuses imported styles. Existing destination-wins policy for named blocks/layers remains explicit | IMPLEMENTED |
| C03 Units | `clipboard.rs`, `edit.rs`: INSUNITS conversion, same preview/final transform, original WCS conversion, explicit decision for unitless cross-document input | `clipboard_units_v66`: mm→inch, base point, block scale, rotated UCS, source DIMSCALE/text/arrows, overflow rejection, missing units and cancel; dynamic reference values also cover unit conversion and DWG/DXF reopen | IMPLEMENTED |
| C04 Transactions | Existing session transaction/undo boundary; unit validation happens before document mutation | Clipboard regression plus Undo/Redo and DWG/DXF reopen; text editors retain native text paste handling | IMPLEMENTED |
| C05 Web/Desktop | Existing host Clipboard API and native clipboard; no invented AutoCAD OS clipboard binary format | Chrome/Edge and permission refusal tests; unsupported external binary formats remain a stated limitation | PARTIAL |
| D01 Resolver | Existing file/installed font resolver; folder import now works on desktop and browser; report contains sampled object IDs and exact counts; report cache now includes document UID | `font_report_v66`; folder cap 64 fonts, 48MB each, 128MB total, 4096 scanned entries; duplicate basenames rejected before reads | IMPLEMENTED |
| D02 Encoding | Existing Unicode/TCVN3/VNI display decoding in `fonts`; original string/font references are kept | Existing font/MTEXT tests and V6.5 copied DWG regression; professional visual golden comparison is pending | PARTIAL |
| D03 Round trip | Style collision remapping includes nested block text and attributes; references remain original font filenames, not fallback names | `v66_workflows`: copy, DXF/DWG reopen, source and destination font assertions | IMPLEMENTED |
| D04 PDF | Existing PDF/CTB/STB/plot pipeline is independent of UI font selection; missing-font notices are retained in notifications | Synthetic PDF generation contract and existing plotting tests; approved A1/A3/long-sheet visual goldens still needed | PARTIAL |
| D05 Font safety | Existing bounded TTF/SHX readers and user font storage; new shared FolderBudget rejects duplicates/oversize folders before reading bytes; native import does not follow links | Hostile font tests and folder admission regressions. Fonts stay local; no commercial font redistribution | IMPLEMENTED |
| E01 Camera | `engine/src/navigation.rs`, `cmd/view.rs`, `ui-egui/src/canvas.rs`: history per document/layout/tile/MVIEW, one entry per burst/drag, logical viewport snapshots, anchor math, locked MVIEW preserved | 200 wheel/100 pan, large-coordinate/clamp tests, pointer/focus/tab cancellation and legacy zoom regressions | IMPLEMENTED |
| E02 Input | Existing egui frame coalescing plus raw camera wheel/pinch; terminal wheel phases ignored; per-frame camera update does not bump geometry revision | Engine and real UI event regressions; `ui.inspect.perf.rebuildCount` makes rebuilds observable | IMPLEMENTED |
| E03 Renderer | Existing spatial index/mesh/glyph/hatch caches and native worker; camera-only tessellation now waits 150ms for settling, keeps the existing list meanwhile and restores final detail; rollback switch provided | Before/after trace on identical fixtures; real large-DWG/GPU matrix and worker parsing/offscreen rendering require separate design/baseline, not an unsupported claim | PARTIAL |
| E04 Soak | Existing recovery and GPU fault handling; candidate QA includes repeated operations without automatic reload | Required 8–10h Ryzen5/GT730, VRAM/context-loss and professional drawing soak are not replaced by a short headless run | BLOCKED |
| E05 Targets | Captured machine/browser and percentile trace; no unmeasured FPS or presented-latency claims | Initial 60/30 FPS and P95<50ms targets require baseline approval on the specified hardware | BLOCKED |
| F01 Interfaces | Existing `Drawing/DocState`, `ClipSource`, font resolver, LISP Env/Run, navigation Target/History and Workspace/ProfileStore; source ownership follows existing crate layers | Contract regressions and layers/wasm gates. Tech Lead still assigns review ownership | PARTIAL |
| F02 KTS workflow | `engine/tests/v66_workflows.rs`: missing source font, block clipboard, collision policy, repeat paste, DXF/DWG reopen and PDF creation | Synthetic data contract; KTS-approved golden visual comparison remains UAT | PARTIAL |
| F03 KC workflow | Same file: reviewed LISP source, registered command, navigation, one Undo/Redo transaction and DWG reopen; LPC macro regressions remain included | Synthetic runtime contract and existing LPC tests; specialist expected quantities/positions require engineer review | PARTIAL |
| F04 UX workflow | `navigation_v66`, `docking_workflows`, `ws_persist`: close/open, input routing, profile changes and restart persistence; rollback preferences have their own test | Native UI and browser screenshots; user review pending | IMPLEMENTED |
| F05 Matrix | Native/WASM, unit, contract, integration and browser checks recorded with logs, fixture hashes and source revision | Firefox/Safari, multi-monitor device matrix, long soak and professional goldens are explicitly pending | PARTIAL |
| F06 Release | Source/web staging branches, version0.10.9 artefacts, checksum metadata and rollback instructions; stable0.10.8 remains independent | G0 audit/G2 implementation/G3 automated QA; G1 design signoff, G4 UAT, G5 canary/G6 production require owner review | PARTIAL |
| F07 Evidence | This register, executable regressions, trace JSON, screenshots, build metadata and commit/MR | No row is self-promoted to UAT or RELEASED | IMPLEMENTED |

## Navigation acceptance mapping

NAV01 middle drag/cancel → real UI event tests. NAV02 cursor zoom/clamp → engine
and UI anchor tests. NAV03 Extents → existing visible-object bounds plus a
diagnostic for unusually distant geometry; nothing is silently excluded. NAV04
Window/Esc, NAV06 All/limits, NAV07 numeric factors → existing zoom tests.
NAV05 Previous → per-target bounded history (default50, configurable1–100).
NAV08 locked MVIEW → existing viewport tests plus new geometry-isolation test.
NAV09 REFEDIT/Xref → existing view-only drawing boundaries and integration checks.
NAV10 pinch/trackpad → raw pinch input; platform gesture/hardware matrix remains
part of manual QA. A native macOS scroll-device heuristic is retained rather than
pretending browser pixel wheel input reliably identifies a trackpad.

## Algorithms and error contracts

The 2D camera keeps double-precision world coordinates and converts deltas through
the active view scale. Zoom uses the clamped height ratio to keep the cursor anchor,
and computes the new centre as `center + (anchor-center)*(1-ratio)` to reduce loss
of precision at large coordinates. Invalid factors/anchors are ignored without
changing drawing state. Ordinary model navigation keeps the Drawing Arc, undo,
selection and dirty state; navigating an unlocked MVIEW intentionally updates its
persisted camera, while a locked MVIEW moves the paper view without altering scale.

Navigation history is session-only and keyed by document, space, model-tile rect,
MVIEW handle and lock state. Logical MVIEW snapshots do not depend on a later paper
zoom. History is bounded to64 recent cameras and1–100 views per camera. One wheel
burst (250ms idle boundary) or middle drag contributes one starting snapshot.
Changing target, losing focus or losing the pointer ends pan capture.

View-only rebuilds retain the current display list while input changes the camera.
After150ms without movement, the normal full-detail build runs. A drawing edit,
new drawing or invalidated content still rebuilds immediately. This is temporary
navigation detail, not deletion or omission from saved geometry. The existing
native worker remains cancellable; no web worker/parser capability is invented.

### Worker design for G1 review

For the remaining E03 work, propose a dedicated Rust parser worker without egui
or embedded UI fonts. Its request carries a task ID, document UID, generation,
format and owned input bytes; its response carries progress, a bounded drawing
snapshot or a structured error. Only a response matching the current task and
document generation may install a drawing. Cancellation keeps the previous
drawing, selection and save state available; an old worker response is discarded.
The snapshot must preserve the same modelled and opaque data as the current IO
path, checked against the same DWG/DXF round trips before switching the default.

G1 must settle snapshot transport, peak-memory limits, parser cancellation points
and the worker build/host contract. Benchmark opening representative supplied
drawings with input latency, elapsed parse time and peak memory, rather than
approving a worker on the small navigation fixture alone. Keep the current UI
canvas and native render worker; assess separating the drawing layer before any
conditional OffscreenCanvas experiment. This is a review proposal, not a claim
that these worker interfaces are already implemented.

Clipboard conversions are derived from source/destination INSUNITS. For unknown
cross-document units, an interactive call asks for a scale; JSON requires a finite
`unitScale` in `[1e-12,1e12]`. Esc during that decision changes nothing. Known
conversion is echoed interactively and returned in JSON. Destination named blocks
and layers retain their established policy; conflicting style definitions are
cloned under `$UBn` names, and all copied references use the matching style.

## Reproducible baseline and limitations

Observed machine: Intel Core i5-14400,16GB RAM, Intel UHD730 driver32.0.101.7088.
This is not the specified Ryzen5 2600/GT730 acceptance machine. Browser baseline:
Chrome156.0.8078.80, Windows headless, GPU not disabled by the harness, DPR1.

The owned synthetic DXF fixture contains12,000 lines/circles. SHA256:
`2ded6ee5995095d33d5fdd16d2f097198988a30a621dda0da31f62b656839704`.
Baseline source `b1b3654`,200 wheel events and100 pan moves,300 input samples,
77,788 trace events, no uncaught JavaScript exceptions. Input→next-rAF callback
P50/P95/P99=4.7/6.1/6.9ms; main-thread task3.94627s, script3.455373s.
These are diagnostic proxies, **not frame-presented latency or approved FPS**.
Candidate results must use the same fixture/browser and be attached separately.

Evidence lives outside source fixtures under the task's `v66-evidence` directory.
Do not commit user DWGs or screenshots of Autodesk software. Required hardware,
professional expected outputs and8–10h soak remain visible gaps rather than
fabricated benchmark/UAT results.

## Staging rollback and release boundary

`options {"coalesceNavigation":false}` restores immediate tessellation;
`options {"fileTabsAtTop":false}` restores the previous tab placement.
Both persist through restart; `options {"reset":true}` restores defaults.
`viewHistoryLimit` accepts1–100, default50. Drawing data is not changed by these
preferences. Full rollback is a reviewed revert of the candidate source/web commit,
followed by rebuilding/reinstalling its matching artefact; do not reset shared main.

The supplied documents explicitly require branch/staging and Tech Lead/professional
approval before production. The candidate must not replace the stable web or
desktop update feed until those steps are signed off. Signing keys remain with
the user and are not read, copied or used by this task.

The QA/Release volume states: “Không thay file nguồn; thực hiện trên branch/staging;
Tech Lead và người dùng chuyên môn duyệt trước production.”

## Candidate diagnostic evidence

### Installed AutoCAD comparison follow-up

Keyboard-driven black-box checks on the installed AutoCAD 2025 now have Windows
desktop captures under the ignored `plan/autocad/screenshots/` directory. A fresh
synthetic drawing accepted `LINE`, first point `0`, direct distance `10`, then Esc.
`ZOOM` Extents fitted that segment and Previous restored its earlier view. A later
first-point distance `1` also advanced to the next-point prompt, visibly starting
near the preceding segment's endpoint. This supports LASTPOINT-based direct
distance at an initial point prompt; it is not a rule mapping every `0` to UCS origin.

The packaged `d1c4f0203672` candidate rejected the initial `0`. The follow-up source
uses LASTPOINT when a point prompt has no rubber-band base, while retaining the
existing tracking precedence, explicit UCS coordinates, numeric prompts and
selection/raw-prompt handling. Regression tests cover the initial and subsequent
distance entries, zero length, rotated UCS coordinates, numeric radius and Undo.
Validation of this follow-up and its rebuilt artefacts must be recorded separately
from the earlier 0.10.9 checksums and test totals.

The local `d1c4f0203672-local-input-review` GUI was rebuilt with licensing and
visually checked using actual key events and Windows captures: initial `0` advances
to the next-point prompt, distance `10` creates a segment, Esc keeps it, Extents
fits it and Previous restores the earlier view. Reference and candidate pointer
positions and default views differ; this is a command-behaviour comparison, not
pixel-identical geometry or cursor-anchor certification. The follow-up passed357
engine unit tests,54 affected integration tests, strict native engine all-target
and WASM Clippy,16-package formatting,26 asset attributions,16-crate layering and
11-library WASM checks. The full native workspace with desktop licensing then
passed3707 tests across440 targets (11 manual/corpus cases ignored), followed by
strict workspace/all-target Clippy. Follow-up logs use the
`v66-reference-input-` prefix outside the source tree. This follow-up changes the
review branch and local GUI; the earlier MSI/ZIP and web staging hashes above still
identify their earlier source and are not silently promoted to this revision.

Windows desktop capture works via CopyFromScreen. The Computer Use window capture
still times out, and indexed mouse clicks fail because coordinate input geometry
is unavailable. Keyboard actions are verified by before/after captures; mouse
Pan/wheel anchoring and drag selection remain unverified on the installed reference.

The browser regression batch passed49 checks:45 existing update/clipboard/dynamic
block/image/xref/save/APPLOAD/keyboard/same-name checks plus4 new font-folder checks.
The latter checks directory selection, duplicate names before reading bytes, a
redistributable font stored locally, and uncaught exceptions. Notifications retain
both the duplicate-font error and the later successful import. The Expert profile
was selected through its picker and visually inspected with compact ribbon,
expanded canvas and one command line. These checks used a working-tree candidate;
final artefact hashes and final-source checks must be recorded before release.

For a second navigation comparison, both runs cancelled the initial selection after
opening the same12,000-object fixture and used20 zoom-in/20 zoom-out events repeated
five times, followed by100 pan moves. Chrome156, DPR1 and harness GPU settings match.

| Diagnostic | Stable0.10.8 | Working candidate0.10.9 |
|---|---:|---:|
| Input→next-rAF P50 |4.2ms|3.9ms|
| Input→next-rAF P95 |8.5ms|5.7ms|
| Input→next-rAF P99 |11ms|7.1ms|
| Main-thread task time |3.992987s|3.750440s|
| Script time |3.329358s|3.147991s|
| Uncaught JS exceptions |0|0|

Files: `baseline-clean-navigation.json`, `candidate-clean-navigation.json` and their
trace/screenshot companions in `v66-evidence`. Background compilation was running;
these single runs are diagnostic proxies, not a controlled hardware acceptance
study, presented latency, approved FPS or proof of8–10h stability.

## Source quality gates

Windows MSVC workspace tests with `cadcraft/licensing` cover440 test targets.
Final verified aggregate:3705 passed and11 explicitly ignored manual/corpus tests.
The full run recorded3704 passes and one new DIM fixture failure; correcting that
fixture to use the active inherited dimension style and rerunning its entire
seven-test target passed7/7. Production source was unchanged by that fixture fix.
The11 ignored tests cover manual release timing/bulk benchmarks, a fixture writer
and unprovided SHX corpora; they are not counted as passed.

| Gate | Result |
|---|---|
| Rust formatting | PASS,16 workspace packages |
| MSVC Clippy | PASS, workspace/all targets with licensed desktop, `-D warnings` |
| WASM app Clippy | PASS, `cadcraft-web`, `-D warnings` |
| WASM library gate | PASS,11 libraries from this0.10.9 worktree |
| Assets | PASS,26 attributed files |
| Layers | PASS,16 crates |
| Release web build | PASS, embedded fonts from pinned craft-fonts revision |
| Original specification inputs | All3 SHA256 hashes unchanged |

The assets/layers/library-WASM gates were run with an xtask executable rebuilt
from this worktree. Earlier logs from a cached0.10.8 xtask are excluded because
that executable embeds its original `CARGO_MANIFEST_DIR`.

A copied real DWG regression also passed with the current0.10.9 CLI: ST-Duong
retains length8000 on the original reference, the copied reference reopens at9000
with9 grips, the expected crossing selection is retained, and ketcau-2/ketcau-3
retain their TCVN3/VNI reports. The original file hash is unchanged. This is a
functional data regression, not an approved visual golden or structural UAT.

Reproduction uses the shared target directories with `CARGO_PROFILE_TEST_DEBUG=0`
to avoid large Windows PDBs. Evidence logs include `v66-workspace-licensed-final`,
`v66-clipboard-final-rerun`, `v66-native-clippy-final`, `v66-wasm-clippy-current`,
`v66-wasm-gate-correct-root`, `v66-assets-current`, `v66-layers-current` and
`v66-actual-dwg-final` under the task workspace.
