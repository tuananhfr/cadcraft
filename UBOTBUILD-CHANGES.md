# UbotBuild changes

The company `main` branch is UbotCAD, the UbotBuild build of [CADCraft](https://github.com/storytold/cadcraft), based on CADCraft by the ArtCraft team, licensed MIT OR Apache-2.0 (see `LICENSE-MIT`, `LICENSE-APACHE`, `NOTICE`). Changes from upstream (Apache-2.0 §4b):

- 0.10.10 integration candidate (2026-11-06): combines Tuan Anh PHAM's company-main pi-core work through `6748a8b` with the V6.6 branch through `1aeb9ba`. Windows builds enable both `picore` and `licensing`; the V6.6 changes and first-point direct-distance fix remain included. This local build does not mark the outstanding professional/device/soak acceptance complete; see `docs/ubotcad-v6-6-audit.md`.

- Desktop company handover: account and pi-mock keep tag v0.4.2 but fetch from `lpcteam/erpcons-account` on GitLab using the developer's SSH configuration. `packaging/windows/build-desktop.ps1` builds licensed x64 MSI/ZIP locally; separate prepare/publish scripts create checksums and optionally upload to the company GitLab. See `docs/desktop-company-handover.md`. No website or automatic CI publication changes.

- Windows x64 update checks: Help and About provide Check for Updates, with a background startup/four-hour check, numeric version comparison and a company-hosted MSI download. Checks never block drafting or install software in the background. `prepare-desktop-update.ps1` generates the public feed from a validated licensed package; see `docs/desktop-updates.md`.

- Removed the ArtCraft logos and marks (`docs/brand/` and its `ATTRIBUTION.md` rows) and every link to the ArtCraft Discord and getartcraft.com, as the ArtCraft brand terms require for modified versions: About dialog, the macOS app-menu Discord item and its `ui.discord` handler, README logo, badges, community and Crafting Apps sections, and the Linux/Windows packaging links (now https://ubotbuild.com/).
- About now reads "UbotCAD — dựa trên CADCraft của nhóm ArtCraft." ("UbotCAD — based on CADCraft by the ArtCraft team.") and links ubotbuild.com.
- Vietnamese text:
  - the stroke font draws the 134 Vietnamese marked letters (its letters plus the tone marks, breve, circumflex, horn and the bar of Đ);
  - a text style keeps the TrueType family of its `ACAD` xdata (`TextStyle::family`), and text typed for a legacy 8-bit Vietnamese font (TCVN3 `.Vn*`, VNI `VNI-*`, or a `vn*`/`vh*` file) is shown in Unicode when neither the font file nor the family is installed (`cadcraft_fonts::LegacyVi`). This is display only, so the saved text is unchanged;
  - the web build embeds Noto Sans Regular from our craft-fonts fork as its first interface font, since egui's own faces have no Vietnamese. Desktops keep using an installed system font. Build the web app with `CRAFT_FONTS_DIR` set to a checkout of [lpcteam/craft-fonts@b7dfde9](https://gitlab.com/lpcteam/craft-fonts/-/tree/b7dfde98c6d9d5db761c405732f9ef6d58bec192); without it the interface falls back to egui's faces.
- Dropped the translations of the removed strings from every catalog.
- DWG opens and saves in the web build too. Upstream builds the DWG bridge (`crates/dwg`, acadrust) for the desktop only, though it works from bytes in memory and acadrust builds for wasm32; the web build now includes it (about 1 MB more brotli-compressed wasm). To fit large DWGs in wasm32's 4 GB:
  - a picked or dropped file is read directly (`cmd::file::read_data`) instead of through OPEN's base64 `data`;
  - the DWG→DXF text is collected in 8 MB pieces and joined after acadrust's document is freed;
  - the DXF tag list is sized once from a count of the tags (not the lines, so blank lines or junk after EOF reserve nothing), and the DXF text is freed before the drawing is built from the tags.

  An 86 MB DWG (17,000 entities, 3,055 layers) now opens in the browser in about 70 s at a 3.3 GB peak; before these changes it crashed the tab. A DWG over 90 MB is refused with a message to use the desktop app: by the file picker before reading (`MAX_OPEN_DWG_BYTES`), and by the reader on the web whatever the path (`cadcraft_dwg::Limits::WEB`).
- Fonts (Tools ▸ Fonts..., the `fonts` command), on the desktop and the web:
  - the dialog lists the fonts the open drawing's text styles ask for, which of them this computer lacks, and lets the user pick what to draw instead; a drawing that opens with missing fonts in use says so on the command line. The replacement table (keyed by font file name), FONTALT and FONTFALLBACK are user settings saved in the profile; they only decide what is drawn and never change the drawing;
  - the user can add font files (`cadcraft_fonts::ttf::add_user_font`, found by file name or by family): the desktop copies them to `<settings dir>/fonts`, the web keeps them in localStorage (3 MB per font, 4 MB in all; a larger one works for that visit only). Fonts never leave the computer. The web build also lists installed fonts where the browser has `queryLocalFonts` (Chromium);

- V2.1 workspace client (acceptance and release gate pending; see `docs/workspace/acceptance.md`):
  - nine presets, layered profiles/policy, versioned local persistence, first-run picker, clone/save/reset/import/export, migration and layout undo; four-edge/floating toolbars, ribbon/context tabs, Quick Access, favorites, Customize, shortcuts and aliases;
  - command-line docking, status-item persistence, interface scale and screen remap; dockable Font/LISP panels and auto-hide. Floating controls stay inside the main window; discipline presets await CAD Manager review;
  - offline/conflict sync is exercised through MemoryRemote only. OpenAPI/schema, security notes and migration documentation are present; real HTTP, tenant authorization, signed publication, LPC and business registries remain outstanding. Performance numbers, browser reload/quota/DPI captures and human sign-off are pending.
- SHX drawing fonts (user-supplied files; no SHX assets bundled):
  - shape/unifont readers and drawing-codepage glyph lookup, including legacy `%%c`/`%%d`/`%%p` symbol slots; added files feed the existing font selection/rendering path;
  - bigfont is unsupported; six known files are rejected as truncated. Output has not been black-box compared with AutoCAD, and Vietnamese precomposed letters are not decomposed under cp1258.
- Desktop builds are UbotCAD (names, settings directory, icon and a new UpgradeCode); `ubotcad-desktop.yml` builds unsigned Windows installers and releases them on `ubotcad-v*` tags. The app and web pages call themselves UbotCAD in every UI language; file formats, plotter names, fonts and MCP keep CADCraft identifiers. The macOS icns is not updated.
- Since 0.10.0 the released Windows installers are built with the `licensing` feature: drawing and editing need a PI ID sign-in and a device lease from production PI (`https://platform.pih.vn`; `pi-platform.tekshot.vn` still serves it but reports that issuer, so a build pinning the old name fails sign-in with "issuer mismatch"; lease key `lease-2026-10` pinned in erpcons-account 0.4.2); opening, viewing, saving and exporting stay free. The web build has no licence gate.
- From 0.10.6 the licence comes from ubotbuild.com instead of PI directly, as for UbotBIM: Sign in opens ubotbuild.com, a user already signed in there confirms UbotCAD on one page, and the app receives a 24-hour signed device lease (`ubotcad-lease+jwt`, audience `ubotcad-desktop`, ubotbuild.com key `ubotbim-2026-11`) renewed every minute. Access is granted to every PI-linked UbotBuild account and revoked at /admin/people/ubotcad; there is no plan or organisation choice. The device token stays in Windows Credential Manager. erpcons-account is no longer a dependency. The same release installs updates from inside the app (see docs/desktop-updates.md).
- 0.10.7 (2026-11-04): APPLOAD opens the Load/Unload Applications dialog (file picker, loaded files, History); linetypes (.lin) and hatch patterns (.pat) load from a file or are made and edited in forms; a Block Authoring palette in BEDIT; Ctrl+1 and Ctrl+Shift+H hide and show Properties and all palettes; colours show as swatches; the bar between Layers and Properties follows the pointer and drags Layers closed and open again.
- 0.10.8 (2026-11-05): the V6.5 fixes of the web build in the desktop too — TCVN3 text in LPC's `ketcau-*` styles (`chhbg.shx`) shows as Vietnamese, a window or crossing selects a block only where it meets the block's own strokes, text or fills (one rebar tab, not the title block round it), REFEDIT draws everything outside the working set dimmed, and Quick Print takes a page list (3-5,10,14-15), colour / monochrome / grayscale and every layout at once.
- 0.10.9 (2026-11-06): live drawing for pi-core (feature `picore`, on in the Windows packages): Help ▸ Kết nối pi-core… pairs this computer with the user's pi-core assistant through the browser (pi-core's `/cad-link` page hands a one-time code to a loopback port; random state, S256 PKCE) and keeps the device token in Windows Credential Manager (an owner-only `picore-token.json` in the settings folder elsewhere), with the address that issued it. The app then connects on startup by itself, pi-core's `cad_*` calls draw in a tab, and the status bar shows "AI (pi-core) đang vẽ…" while they run. Nothing pi-core sends can read or write a file on disk. Disconnect forgets the token; the user removes the device in pi-core. Packages default the address to `https://pi-core.tekshot.ai` (`UBOTCAD_PICORE_URL` at build time).
- Unreleased (pi-core assistant): the pi-core device link speaks `picore: 2`. The app reports the tab the user is looking at (`state.view`, its id and title) whenever it or its title changes; a request may name any open tab (`req.drawing`, the tab's `DocState::uid`) and runs there without changing the tab, prompt, selection or view the user sees: the user's command in progress is set aside for the call and put back in the same frame. Replies name the tab they ran on (`res.drawing`), and the new `list_drawings` tool lists the open tabs. Only `new_drawing` and `open` switch to the tab they create, and they wait (`busy`) while the user is in the middle of a command. A command left at a prompt on a tab the user is not looking at is cancelled, and only the tab in view zooms to extents after a change. While a LISP routine runs, requests for other tabs wait too. Against a pi-core that predates protocol 2 (it closes the hello with 1008) the app falls back to protocol 1 for the rest of its run and behaves as 0.10.20. The status bar note names the tab a request ran on ("AI (pi-core) đang vẽ trong Mặt bằng.dwg…"). A second WebSocket, with the same server and device token, speaks pi-core's own chat protocol (`/ws`: chat list, history, live run events, stop, approvals, the agents with the UbotCAD tools and file downloads), reconnects with backoff and re-attaches the open chat; it never shares the device socket. View ▸ Trợ lý AI and the status bar's AI button open the dockable "Trợ lý AI" panel (`crates/ui-egui/src/assistant`, right side, 280–600 px): the same chat list as pi-core's web app, replies streamed as Markdown (`pulldown-cmark`), one line per tool step (`tool · drawing`, expandable), `cad_render` images inline, "Lưu về máy…" for other files, approval cards (no always-allow for tools pi-core asks about every time, and "Đang chờ người duyệt" for four-eyes approvals), Enter sends and Shift+Enter adds a line, Stop, an agent picker when there is a choice, and the not-paired, offline, other-window and no-agent states. Builds without `picore` and the web build have neither the menu item nor the button.
- Unreleased (pi-core drafting, one entry for the agent drafting work): the engine commands `drawing.profile` and `drawing.query` read a drawing for agents in at most 20,000 bytes (a summary of units, extents, counts, layers, blocks, layouts, styles and the largest labels, each list shortened when needed and counted under `dropped`; a grep-like search that counts or lists compact entities a page at a time), and the engine command `arch.apply` draws a batch of architectural operations for agents as one command and one undo step: structural grids (axes, labelled bubbles and a chain of axis dimensions below and to the left), dimension chains with an optional overall dimension, single-line text moved off texts already there, and raw engine commands, which the caller's origin (pi-core, MCP) limits as it does outside a batch. Each role draws on its own layer (`A-GRID`, `A-DIMS`, `A-ANNO`…), created when first used; `layers` renames them, and the current layer is left as it was. When an op fails, the drawing and its undo history stay exactly as they were and the error names the op. Walls draw two face lines per segment with mitred corners and an end line at each free end; they join the walls `arch.apply` drew before with L, T and X joins, and leave other objects on the wall layer untouched with a `WALL_JOIN_SKIPPED` warning. A wall line that a join or an opening moves or splits is replaced by new lines, so associative dimensions and hatches on it let go and keep what they measure instead of following its end. Doors and windows snap onto their wall, cut both faces and add jamb lines; a door gets a leaf and a 90° swing, a window three lines. Rooms write their name and area (`S = 24,0 m²`) inside a given boundary or the smallest loop of walls around a picked point. The read-only command `drawing.check` lists what is wrong in a region, the way a failing test does: as errors, wall ends that stop 1–500 mm short of another wall, walls overlapping along their length, doors and windows no longer on a wall, door swings crossing a wall or another swing, and dimension texts that differ from what the dimension measures; as warnings, texts overlapping each other or a wall, and rooms under 2 m² (`room_min`). `arch.apply` returns the findings about its own objects in the area the batch drew, checked after associative dimensions, hatches and constraints have followed the batch, and keeps its whole result under 20,000 bytes: past that it lists the first handles of each op and counts the rest under `dropped`. (the pi-core device link speaks `picore: 3`. Each turn of the agent becomes one undo group per tab: it opens with the turn's first `execute` of a command that can change the drawing, `command_line` or `script` there (reads such as `drawing.profile` open none) and closes when pi-core sends the new `turn_end` frame, when the connection is replaced, dropped by the user, revoked or taken over by another window, when the tab closes, or as soon as the user starts a command or an edit on that tab, so one Ctrl+Z takes back the agent's turn and the user's own steps stay their own. After an `arch.apply` the tab in view zooms to its batch with a 10% margin, unless the batch is already in view or the tab shows a layout; other requests no longer zoom to extents on protocol 3. `new_drawing` and `open` with `"background": true` open their tab behind the one the user sees, without interrupting the user's command. The handles the turn created or changed are kept as `CadApp::ai_highlight` until the user starts a command on the tab or the session's next turn edits (a request more than 5 minutes after the session's last edit counts as a next turn, in case its `turn_end` was lost); the canvas draws them in a magenta of their own (theme token `ai_highlight`, a darker one on a light model background; at least 3:1 against the canvas) on the tab they belong to, 2 px wide, skipping any the user deleted since. Against a pi-core that closes the protocol-3 hello with 1008 the app falls back to protocol 2, then to 1.) The "Trợ lý AI" panel gains a row "AI đang vẽ ở <tab> · Xem" while an agent turn is open or highlighted on a tab; Xem makes that tab the active one and, in model space, zooms to what the turn drew. The status bar shows "AI đang vẽ ở <tab>" while a turn is open, even when the user is looking at another tab; the app never switches tabs by itself.
- Unreleased (pi-core architect drafting): golden tests for `arch.apply` drawings. `crates/engine/tests/arch_golden.rs` replays the `arch.apply` params of each `tests/golden/<case>.ops.json` on a new metric drawing and compares a canonical JSON snapshot of model space (entities sorted, numbers rounded to 0.01, no handles; the layers, text styles and dimension styles they use) and an 800 px picture (at most 0.2% of the pixels may differ by more than 32 in a channel) with the `<case>.json` and `<case>.png` beside it. `UBOTCAD_GOLDEN=update` rewrites them; a mismatch writes the actual files, and a red picture of the differing pixels, to `<target>/golden-out/`. The five cases (`room-4x6-clear`, `grid-6x4`, `house-8x12`, `continuation-220-110`, `room-with-shaft`) record what the engine draws today, including the open slit where a 110 wall continues a 220 wall and the shaft counted in the room's area (`S = 31,4 m²`). Tests only; the app is unchanged.
- Unreleased (pi-core architect drafting): a wall that continues another straight on with different faces (a 110 wall after a 220 wall, or one offset from it) no longer leaves an open slit in the outline: each wall keeps the part of its end line that the other's end does not cover, so a centred 220→110 joint keeps two 55 mm step lines and a flush one keeps one 110 mm step, whichever wall is drawn first. The kept parts stay tagged as the wall they belong to. Equal walls end to end still leave no line across. Tests: `engine tests/arch_walls.rs`; golden `continuation-220-110` gains the two step lines.
- Unreleased (pi-core architect drafting): `arch.apply` grid axes are tagged like walls: each axis line carries `{"kind":"grid","id","axis","dir","at"}` (the grid's id, `g1`, `g2`… unless the op gives one, the axis label, `x` for an axis from `xs` and `y` from `ys`, and its position), and the grid op returns its id; bubbles, labels and dimensions stay untagged. `drawing.check`'s `WALL_END_FREE` no longer takes a wall end that stops on a grid axis (or any other line `arch.apply` tagged; walls still count through their faces), or on any line whose linetype has gaps (a dashed or dash-dot axis drawn by hand), as touching something: such an end is reported as free. Plain continuous lines still count. Tests: `engine tests/arch_apply.rs`, `engine tests/drawing_check.rs`; golden `grid-6x4` gains the tags on its ten axis lines.
- Unreleased (pi-core architect drafting): `drawing.check` gains the error `WALL_OPEN_END`: an end point of a tagged wall line (face or end line) that comes within 1 mm of no other wall line, no line of a tagged opening and no plain model-space line or polyline segment (grid axes and lines whose linetype has gaps do not count) leaves the wall's outline open there, such as the slit a 110 wall continuing a 220 wall left before the step lines were drawn, or a step line erased since. Each open point is reported once, with the wall line that ends there; `rules` accepts the code and `arch.apply` reports it for its batch. Tests: `engine tests/drawing_check.rs`.
- Unreleased (pi-core architect drafting): `arch.apply` reports what it drew, so the caller can compare it with the sizes it asked for: the result of a closed `wall` op gains `"faces": {"outer": [[x0,y0],[x1,y1]], "inner": [[x0,y0],[x1,y1]]}`, the bounding boxes of the wall's two face loops as the wall ends up after the batch (the inner one encloses the smaller area; values rounded to 0.001), and a `room` op's result gains its `name` and `area` (m², rounded to 0.01). Open walls report no `faces`. Tests: `engine tests/arch_apply.rs`.
- Unreleased (pi-core architect drafting): an `arch.apply` door opens where the caller says, whatever way its wall was drawn: `opening` takes `into: [x,y]`, a point on the side the leaf opens to (left of the wall direction when the point is), and `hinge_toward: [x,y]`, a point the hinge jamb is nearer to (`start` when it lies before the door along the wall, else `end`). Without `into` or `side`, a door in a closed wall now opens into the loop (to the right of a clockwise loop, where it used to open outward); an open wall keeps `left`, and the hinge keeps `start`. `into` with `side`, or `hinge_toward` with `hinge`, is refused ("give `into` or `side`, not both"), and either on a window is refused ("`into` and `hinge_toward` are for doors"). Tests: `engine tests/arch_walls.rs`.
- Unreleased (pi-core architect drafting): a picked `arch.apply` room leaves out what stands inside it and says when it runs on through an open passage. The parts of the wall graph not joined to the room's loop that stand inside it (a shaft drawn as a closed wall) are holes: the area is the loop's less theirs, the room tag gains `holes` (their outlines, always present, empty for a `boundary` room) and the labels stay clear of them (moved like `LABEL_MOVED`). `room` takes `close: [[[x,y],[x,y]], …]` (at most 50, only with `pick`, else "`close` needs `pick`"), lines that join the walls for the pick without being drawn, to close a passage. When the room's loop runs around the free end of an open wall (the line across it still drawn), `arch.apply` warns `ROOM_THROUGH_PASSAGE` with the wall id and the middle of that end. `wall::free_end_caps` (from `drawing.check`'s free-end helpers) finds those ends; `room::island_segments` is the hook for later outlines (columns) and adds none yet. Tests: `engine tests/arch_walls.rs`; golden `room-with-shaft` (area 30,4 m², labels moved off the shaft).
- Unreleased (pi-core architect drafting): a redrawn `arch.apply` room replaces the old one instead of leaving its labels beside the new ones, and a `text` op no longer moves a note metres away. `room` takes `id`: a room drawn with an id already in the drawing, or one drawn over the same space (the old room's tagged boundary holds the new label anchor and the new outline holds the old room's), removes every model-space entity tagged with the old room's id, keeps that id (a given `id` wins) and warns `ROOM_REPLACED`: ``room `<id>` "<old name>" was replaced``; a given `id` not in the drawing becomes the new room's id. The `text` op looks for a free spot only 6 rings (3 text heights) out; with none, it stays where asked and warns `LABEL_CROWDED` (``text "<value>" overlaps other texts and was left where asked``). Room labels keep 40 rings, bounded by the room. Tests: `engine tests/arch_apply.rs`; no golden changes.
- Unreleased (pi-core architect drafting): `drawing.check` gains the warning `OPENING_AT_CORNER`: for each tagged opening, at each jamb and on each face of its wall, the face line of that wall that ends at the jamb point is the pier beside it (0 when there is none, as for a door flush with a corner). When the smallest pier is under 100 mm (in drawing units by `INSUNITS`) it reports ``opening `<id>` leaves <d> of wall `<wall>` beside it before a corner or joint; leave at least 100 so the frame fits`` at that jamb's midpoint, with the opening's jamb lines. `rules` accepts the code (after `WALL_OPEN_END`) and `arch.apply` reports it for its batch. Tests: `engine tests/drawing_check.rs`; no golden changes.
- Unreleased (pi-core architect drafting): `drawing.check` gains the warning `ROOM_BOUNDARY_MISMATCH`: for each tagged room, the loop of tagged wall faces, opening gaps and island outlines around its anchor (the centroid of its tagged boundary when inside it, else the middle of its labels) is measured as a `pick` there would measure it; when that clear area differs from the room's tagged area by more than 1% or 0.05 m² it reports ``room "<name>" (`<id>`) is <a> m² by its boundary but the walls around it enclose <b> m²; draw it with `pick` at a point inside the room`` (a room drawn on the wall centre lines, or at a size the walls were not drawn to). A room with no wall loop around it is not judged. A picked room's tag now records the op's `close` lines (`"close": [[[x,y],[x,y]], …]`, only when given) and the check adds that room's own lines to its loop, so a room split at a passage is not reported; older tags without the field read as before. `rules` accepts the code (after `OPENING_AT_CORNER`) and `arch.apply` reports it for its batch. Tests: `engine tests/drawing_check.rs`; no golden changes.
- Unreleased (pi-core architect drafting): the dimensions `arch.apply` draws (the `dims` op and grid dimension chains) carry the arch tag `{"kind":"dim"}`, and `drawing.check` judges them. New warning `DIM_OFF_GEOMETRY`: a `dim`-tagged linear or aligned dimension whose `p13` or `p14` lies further than 1 mm (in drawing units by `INSUNITS`) from every model-space line, polyline segment, arc or circle (centre or curve) or point, on any layer, tagged or not, is reported once, at the first point off geometry: ``the dimension "<value>" measures from [<x>, <y>] where nothing is drawn; put its points on the walls or axes it measures``. The user's own (untagged) dimensions are not judged. `TEXT_OVERLAP` also looks at the text of every visible model-space dimension, its box from the rendered dimension text (or, without a font, the value's length at 0.7 of the text height per character), quoted by its value. `rules` accepts the code (after `ROOM_BOUNDARY_MISMATCH`) and `arch.apply` reports it for its batch. Tests: `engine tests/drawing_check.rs`; goldens `grid-6x4` and `room-4x6-clear` (dimension tags only).
- Unreleased (pi-core architect drafting): `arch.apply` default sizes are paper sizes at the plot scale in the drawing's units (`INSUNITS`; a unitless drawing counts as millimetres): grid axis overshoot 15 mm, bubble diameter 8 mm, room text 3 mm, text and dimension text 2.5 mm, each times the new batch parameter `scale` (plot scale denominator, 1 to 10,000, default 100) over millimetres per drawing unit. A millimetre drawing at 1:100 keeps the old values (1500, 800, 300, 250); a metre drawing no longer gets 1.5 km axis overshoots. A size given in an op is still in drawing units. The `UNITS_ASSUMED` warning for a small unitless drawing now only states that values are taken as millimetres and no longer tells the caller to ask the user.
- Unreleased (pi-core architect drafting): `arch.apply` writes all its text (the `text` op, room labels and grid bubble labels) in text style `PICORE-VN`, added when missing as `arial.ttf` / family `Arial` (width 1), so Vietnamese reads in UbotCAD and in AutoCAD, whose `txt.shx` (what the built-in stroke font is saved as) has no Vietnamese letters; an existing `PICORE-VN` is used as it is. The new batch parameter `styles: {text?, dims?}` names a style of the drawing to use instead (`dims` is accepted and not used yet); a missing one is refused (``text style `<n>` is not in the drawing``) and nothing is drawn. A style whose family, else font file, names a TCVN3 font (`.VnArial`, or a `vn*`/`vh*` file) gets its text in TCVN3 (`LegacyVi::unicode_to_tcvn3`); a text with a letter TCVN3 has no code for goes to `PICORE-VN` with the warning `TEXT_STYLE_FALLBACK` (``text "<value>" has letters style `<n>` cannot write; it uses PICORE-VN``). A VNI style is not written to: every text of the batch goes to `PICORE-VN`, with one `TEXT_STYLE_FALLBACK`. The style is resolved at the batch's first drawing op, so a batch of raw commands adds no style. Saved to DXF, the style's group 3 is `arial.ttf`. Tests: `engine tests/arch_apply.rs`; goldens `grid-6x4`, `house-8x12`, `room-4x6-clear` and `room-with-shaft` (their texts in `PICORE-VN`, and the pictures drawn in its font).
- Unreleased (pi-core architect drafting): `arch.apply` dimensions (the `dims` op and grid dimension chains) use dimension style `PICORE-VN`, added when missing as `ISO-25` with architectural ticks (`DIMTSZ` 1.0), `DIMDLE` 1.0, `DIMEXO` 1.0, `DIMEXE` 1.5, `DIMZIN` 8 (no trailing zeros), `DIMDEC` by `INSUNITS` (mm 0, cm 1, m 3, otherwise 2) and the batch's text style as `DIMTXSTY`; an existing `PICORE-VN` is used as it is. An imperial or customer drawing whose current style is `Standard` no longer gets `3000.0000` with arrows. `styles.dims` names a dimension style of the drawing to use instead; a missing one is refused (``dimension style `<n>` is not in the drawing``) and nothing is drawn. The drawing's current dimension overrides are copied only when the style used is the current `DIMSTYLE`, and the per-dimension `scale` divides the text height by that style's `DIMTXT` (not the current style's), so a tick is 1 mm on paper. Tests: `engine tests/arch_apply.rs`; goldens `grid-6x4` and `room-4x6-clear` (their dimensions in `PICORE-VN`, and the pictures drawn with ticks).
- Unreleased (pi-core architect drafting): a layer `arch.apply` creates gets its role's linetype and lineweight as well as its colour: `A-GRID` 1 / `CENTER` / 0.18 mm, `A-WALL` 7 / Continuous / 0.50, `A-WALL-PATT` (new role `wall_fill`, for the cut-wall fill; nothing is drawn on it yet) 8 / Continuous / 0.09, `A-DOOR` 2 / 0.25, `A-WIND` 4 / 0.25, `A-ROOM` 6 / 0.25, `A-DIMS` 3 / 0.18, `A-ANNO` 3 / 0.25 (Continuous). A linetype missing from the drawing is loaded from the standard library (`standard_linetypes_for`, in inches on an imperial drawing); a layer that already exists is never changed. `layers` accepts `wall_fill`. Grid axis lines carry `ltscale` = the plot scale over millimetres per drawing unit (times 25.4 on an imperial drawing, whose patterns are in inches), so the centre-line dash reads at its paper size: 100 for a millimetre or inch drawing at 1:100, 0.1 for a metre drawing. Tests: `engine tests/arch_apply.rs`; goldens `continuation-220-110`, `grid-6x4`, `house-8x12`, `room-4x6-clear` and `room-with-shaft` (their layer tables; the `grid-6x4` picture draws its axes as centre lines).
- Unreleased (pi-core architect drafting): `arch.apply` fills cut walls. After its ops, a batch that drew or changed wall or opening lines removes the fills tagged `{"kind":"wall_fill"}` that meet the bounds of those lines grown by twice the thickest wall (and, in turn, those meeting each removed fill), then hatches every bounded face of the planar graph of the tagged wall lines and opening jamb lines there whose inside lies in a wall: one hatch per piece of wall on `A-WALL-PATT` (role `wall_fill`), its outer loop plus the outlines of the separate parts inside it as holes (a closed outer wall with no opening is a ring around its interior), so a door or window gap is left out. The new batch parameter `wall_fill` is `"solid"` (default), `"none"` (fills are only removed) or a hatch pattern of the library, drawn at the plot scale (`linetype_scale`); an unknown one is refused (`` `wall_fill`: no hatch pattern `<n>` ``) and nothing is drawn. Fills are in the batch's undo step and their handles come back as `fills` at the top of the result, cut by the read limit after the handle lists (counted under `dropped.fills`). Above 20,000 wall lines around the batch the fill is skipped with the warning `WALL_FILL_SKIPPED`. Room picks (`face_around`) now share the face search (`loops::bounded_faces`). Tests: `engine tests/arch_walls.rs`; goldens `continuation-220-110`, `house-8x12`, `room-4x6-clear` and `room-with-shaft` (their wall fills and the `A-WALL-PATT` layer; the pictures show the walls filled grey).
- Unreleased (pi-core architect drafting): `arch.apply` grids follow VN practice. Default axis letters leave out I and O (A…H, J…N, P…Z, then AA, AB… from the same 24 letters). The new `grid` field `bubbles` is `"both"` (default), `"start"` (below and left, as before) or `"end"` (above and right); each axis gets a bubble at the chosen ends. With `dims`, every bubbled side gets the axis chain half the extend in from the axis ends and, when that direction has three or more axes, an overall first-to-last dimension a quarter of the extend in from the axis ends, so it lies outside the chain and short of the bubbles. Tests: `engine tests/arch_apply.rs`, `cmd::arch::grid::tests::letters_skip_i_and_o`; golden `grid-6x4` (bubbles at both ends, chains and overalls on all four sides).

## V2.2/V3.1 GĐ0

2026-10-22 · Fixes T1–T8 of the V2.2/V3.1 plan's release-blocker phase.

- Browser keys (web): defaults and saved-profile dispatch exclude browser-reserved keys, the shortcut editor refuses them with "The browser uses this key", and menus hide their hints. This includes F5/Ctrl+E for ISOPLANE, Shift+F10 and Ctrl+Shift+C; F8/F9 remain available. Replacement defaults wait until GĐ3; desktop bindings are unchanged.
- Leaving unsaved drawings (web): standalone pages request the browser's standard beforeunload confirmation when any open drawing is dirty; clean drawings do not request it. A prior user gesture is required. In `?host=parent` mode the parent remains responsible through dirty reporting. This does not provide drawing autosave.
- Customize undo/redo (web and desktop): routes Ctrl+Z, Ctrl+Shift+Z and Ctrl+Y to layout undo/redo while Customize is open, including when a page button keeps focus. A focused text field keeps those keys; other shortcuts remain blocked while any Customize widget has focus. Outside Customize, drawing undo/redo keeps its existing behavior.
- File delivery (web): PLOT, PUBLISH, EXPORT, PDFBOOK, plotter configuration saves and workspace export use the shared file writer to deliver a named file with its MIME type instead of rejecting paths. Standalone pages download files; embedded mode uses host delivery. PUBLISH downloads each output separately, with no zip in GĐ0. Desktop keeps its temporary-file-and-rename writes.
- Workspace import (web): the existing `pick_open_kind(&FileKind)` API routes `WORKSPACE_FILE` selections to a JSON upload and `ui.workspace.import`; invalid UTF-8 or oversized uploads are rejected. Drawing uploads still use `open_bytes`. DXF IMPORT still opens a new drawing rather than inserting it; GĐ0 does not change that behavior.
- Apply to Layout (web and desktop): the Plot dialog now retains the device, plot-style table, paper or custom width/height, margins, orientation, centering, fit or explicit scale, lineweights, display plot styles and transparency setting when applying page setup.
- PDFBOOK omissions (web and desktop): results include BLOCK issues for unplottable frames (`FRAME_PAPER_MISMATCH`, `FRAME_OUT_OF_RANGE`) and the model-entity scan cap (`FRAME_LIMIT`). Issues identify frame windows and sizes where applicable; the summary counts omitted frames, excluding the scan-limit issue. With no printable frames, the error lists up to ten issues and counts the rest. The requested-height filter is retained: other-height outlines are ignored; only requested-height frames without matching paper get `FRAME_PAPER_MISMATCH`.
- Damaged workspace profiles (web and desktop): startup tries up to 20 snapshots newest first, skips invalid copies and restores the latest valid one with a revision notice, before falling back to SIMPLE. The damaged bytes are retained; if preservation fails, writes wait until they can be kept. The next commit rewrites the restored set. A newer-major profile still falls back to SIMPLE without snapshot recovery.
- Concurrent workspace writers (web and desktop): commits compare the stored revision before writing. A stale writer reports "Changed in another tab" and stops automatic retries; UI/autosave offers "Keep my layout" or "Use the other tab's layout" through `ui.workspace.resolve`. Programmatic conflicts return an error without opening a dialog. Web storage events adopt external changes when no local edits are pending and report "Updated from another tab". This is local conflict handling; the localStorage check and write are not atomic until GĐ4 IndexedDB transactions.

## V2.2 GĐ1A

- UBPLOT selection follows AutoCAD: Shift removes, Enter finishes, Esc cancels; this replaces the spec’s “Ctrl add/remove, ESC finish”.

## V3.1 i18n và registry

- Added Tiếng Việt with saved locale selection, live switching, U-F ribbon terminology and glossary-checked translations. Ukrainian and Vietnamese are required for UI catalogs; Vietnamese also covers discovered engine prompts. The catalog includes Quick Plot and 31 remaining ribbon labels (1,831 rows total); native review pending (user/LPC).
- Registry metadata exposes stable namespaced IDs, label keys, contexts, platform availability and version. Legacy command IDs remain accepted; dispatch/control results carry outcome codes. Programmatic calls retain their JSON behavior.
- Command Palette shares accent-insensitive Vietnamese/English/alias search with Command Reference, Quick Access and Customize. Vietnamese/Latin-1 normalization and IME guards protect typing; desktop Ctrl+Shift+P opens the palette, while web uses the UI without that reserved shortcut.
- Added temporary qps pseudo-localization and a seven-screen Vietnamese catalog-text regression at 1366×768, including Quick Plot. Plot translates the built-in Model label while preserving user layout names. Engine history, diagnostics and CLI/MCP output remain English.
- T13 source work is complete; native/wasm tests, build gates, browser visual QA (including 200% zoom), desktop smoke and native terminology/IME review remain with the lead. No execution pass is claimed here.

## V2.2 GĐ2

Paper, physical scale, preflight and audited approval (B1–B9). Gate 2 results are below; the benchmark and one 200% re-check remain open.

- UBPLOT ratios use `INSUNITS`, independently of `MEASUREMENT`: `1:100` in a metre drawing prints 1 m as 10 mm. `scale_label` preserves the requested or frame-derived physical ratio. Unitless and unknown codes assume millimetres with INFO `UNITS_ASSUMED`. PLOT and EXPORTPDF retain their legacy paper-units-per-drawing-unit meaning unless `scaleMode: "real"` is supplied.
- PLOT and EXPORTPDF with an explicit `scale` and no `fit` now preserve that scale on Model instead of silently fitting. PDF page items and PNG use the same default; `fit: true` remains an explicit request to fit. UBPLOT Ratio sheets always publish with `fit: false`; only Fit sheets are fitted. Paper/scale mismatches block instead of shrinking the drawing.
- Paper strings accept `auto`, standard A0–A5 and elongated names such as `A1x4`, custom `841x2400` mm, and `roll:914` or `roll:914:5`, including per-sheet overrides. Roll length follows the scaled frame plus both margins, rounded up to 1 mm. Too-narrow rolls block with `PAPER_TOO_SMALL`; oversized rolls use `PAPER_TOO_LARGE`; fixed-paper mismatches use `SCALE_PAPER_MISMATCH`. Merged pages retain their own MediaBox and scale.
- PDF limits are 1000 pages per file, 512 MiB and 15000 mm (15 m) per paper edge. The two-pass writer gathers glyphs separately and releases each page display list after writing it. Edges over 5080 mm (14400 points) use `/UserUnit`, scaled MediaBox/content and catalog PDF 1.6. Oversized paper is rejected; merged jobs over the page cap suggest split output. PNG retains its pixel cap.
- Preflight reports essential missing xrefs as BLOCK `XREF_MISSING`, unloaded xrefs as WARN `XREF_UNLOADED`, and missing xrefs outside all sheets as plan-level INFO `XREF_MISSING_OUTSIDE`. Nested transforms, visibility and layout viewport model bounds are considered. Empty definitions without usable bounds remain plan-level diagnostics; traversal limits block with `XREF_SCAN_LIMIT`. Web messages explain that external references are not loaded there.
- Fonts used on planned sheets produce plan-level WARN `FONT_MISSING` / `FONT_FALLBACK` or INFO `FONT_MAPPED`; cached `last` scans refresh font settings. Duplicate ids warn on every copy (`SHEET_ID_DUPLICATE`). The revision register uses natural order: old/missing revisions warn (`REVISION_OLD`), newer revisions report INFO (`REVISION_NEWER`), and superseded templates warn (`TEMPLATE_SUPERSEDED`). `PLOT_STYLE` and renamed split deliveries (`FILE_RENAMED`) are INFO. The full code/severity table is in [UBPLOT](docs/ubplot.md).
- Clean and INFO-only sheets are `READY`; unapproved WARNs are `NEEDS_PREVIEW`; BLOCKs are `BLOCKED`. Scan summary counts sheet verdicts under `pass`, `info`, `warn`, `block`; plan-level issues do not inflate those counts. The dialog defaults to exceptions, groups by code/severity, offers confirmed bulk WARN approval, and disables Publish for unapproved warnings or BLOCKs in merged output. BLOCK groups offer fixes or exclusion and have no approval control.
- `ubplot.approve` atomically approves WARNs for `user` or named agents and appends fingerprinted audit records with host timestamps. Only WARNs can be approved; BLOCKs can never be approved, including via JSON or an agent. Unchanged rescans preserve approvals and audit history; changed messages require approval again. Publishing rejects forged flags and unapproved warnings with `BLOCK_NOT_APPROVABLE`, `APPROVAL_WITHOUT_AUDIT` or `WARN_NOT_APPROVED`; there is no bypass.
- Device limits use the greatest short and long paper sides: at least 95% warns (`DEVICE_LIMIT_NEAR`), exceeding either blocks (`DEVICE_LIMIT_EXCEEDED`). A split proposal requires explicit approval through `ubplot.approve {split}` and a geometry/device-bound audit entry; this resolves the device-size cause rather than approving a BLOCK. Overlap defaults to 20 mm (0–200 mm). Approved pieces preserve scale/rotation, follow sheet/piece order, use numbered page labels, and show 0.25 mm dashed seams with 10 mm end ticks. A short side beyond the device width stays blocked; choose PDF.
- UBPLOT on the web publishes PDF only. Unknown desktop devices and non-PDF web devices fall back to PDF after WARN `DEVICE_UNAVAILABLE` approval; another printer is never selected silently. Desktop UI offers overlap and split approval. Real printers, driver queries, queues/resume and folder publishing remain GĐ5 work; LPC templates and PrintProfile remain GĐ6 work.

### Gate 2 results (lead)

2026-10-23 · Lead results. The benchmark was not run; 200% web re-check of the Exceptions fix is pending.

| Check | Result / evidence |
| --- | --- |
| `sp05_mixed_a1_a3_long_in_one_pdf_each_own_mediabox` | Pass — Linux gate `4ea3c75`, run 39874361985 |
| `roll_914_length_follows_frame` | Pass — Linux gate `4ea3c75`, run 39874361985 |
| `sheet_15m_uses_user_unit` | Pass — Linux gate `4ea3c75`, run 39874361985 |
| `pages_with_scale_are_not_fitted` | Pass — Linux gate `4ea3c75`, run 39874361985 |
| `insunits_meters_plot_1_100` | Pass — Linux gate `4ea3c75`, run 39874361985 |
| SP07: `essential_missing_xref_blocks_the_sheet` | Pass — Linux gate `4ea3c75`, run 39874361985 |
| SP07: `font_missing_warns_at_plan_level` | Pass — Linux gate `4ea3c75`, run 39874361985 |
| SP11: `duplicate_sheet_ids_warn_on_every_copy` | Pass — Linux gate `4ea3c75`, run 39874361985 |
| SP11: `old_revision_against_register_warns` | Pass — Linux gate `4ea3c75`, run 39874361985 |
| `block_is_never_approvable_even_by_json` | Pass — Linux gate `4ea3c75`, run 39874361985 |
| Native/wasm clippy, fmt, affected crate tests, layers | Pass — Linux gate `4ea3c75` (run 39874361985); Windows desktop job green at `ff1b42d` (run 39831171062), cancelled at `4ea3c75` when Actions blocked the repository |
| `bench_thousand_dense_pages`: bytes/page, total bytes, time | Not measured — the test is `#[ignore]` and was not run; no numbers are claimed |
| Independent PDF CLI checks on mixed-size and 15 m output | Pass (pypdf strict; qpdf/mutool not installed) — web output: A3 420×297 mm and 841×2400 mm pages with labels S-002/S-003; `ROLL15` page 3 has UserUnit 3 → 841×15000 mm |
| Web release build and visual QA: 1366×768, 1920×1080, 200% zoom | Partial — artifact `39b8b32`: 1366×768 Block ALL → 3 sheets, `XREF_MISSING` BLOCK disables Publish, excluding it publishes 2 pages; 1920×1080 `ROLL15` publishes 3 pages. At 200% the Exceptions body was not visible and did not scroll; fixed in `bedb169`, re-check pending |
| Desktop smoke: approved three-piece split and PDF inspection | Pass — Windows artifact `459b1a2`: A1-only device, 594×2400 frame → `DEVICE_LIMIT_EXCEEDED`, split panel "3 pieces", Approve split clicked → no BLOCK, audit records the split; merged PDF has 3 pages 594×813.3 mm labelled S-001 (1/3)…(3/3). The UI Publish button (native save dialog) was not clicked |

## V3.1 chrome, focus, keys

2026-10-23 · GĐ3 source changes with scoped web QA and Windows desktop smoke recorded
below. Evidence and remaining checks are in `docs/workspace/acceptance.md`.

- Ribbon modes/flyout (desktop/web): Expanded, Compact, TabsOnly and Hidden, height fallback and a bounded scrolling flyout; `crates/ui-egui/src/ribbon/render.rs` and `src/wsprofile/schema.rs`.
- Tab overflow and menus (desktop/web): `»` keeps overflow tabs reachable; context controls hide/show tabs, select modes, open Customize and reset only the ribbon; `crates/ui-egui/src/ribbon/render.rs` and `src/ribbon/mod.rs`.
- Ribbon ordering and toolbar conversion (desktop/web): Customize supports drag or Alt+Up/Down command ordering; dropping a toolbar creates a group, hides its source and supports layout undo; `crates/ui-egui/src/customize/ribbon_tab.rs` and `src/toolbars/drag.rs`.
- Quick Access (desktop/web): pin/unpin from toolbars and Tool Sets, drag or Alt+Left/Right ordering, persisted title/above/below placement independent of menu visibility; `crates/ui-egui/src/quick_access.rs`.
- Fullscreen (desktop/web): desktop uses native viewport requests with Ctrl+Shift+F; web needs a click and Fullscreen API permission, falls back to focus on refusal and reports Unsupported for programmatic calls; `crates/ui-egui/src/fullscreen.rs` and `apps/cadcraft-web/src/fullscreen.rs`.
- Focus mode (desktop/web): temporary hidden chrome with a floating/hidden command line, Escape priority and exact layout restoration; desktop Ctrl+0, web menu/button entry; `crates/ui-egui/src/focus.rs`.
- Density/contrast (desktop/web): Compact, Normal and Comfortable metrics, ≥32-point sampled Comfortable controls and light/dark text/focus contrast assertions; `crates/ui-egui/src/theme.rs` and `src/wsprofile/schema.rs`.
- Web key table: Properties Ctrl+Shift+1, Command Line Ctrl+Shift+9 and Help Shift+F1, with browser-reserved defaults/profile bindings filtered; desktop keeps its bindings plus the focus/fullscreen entries; `crates/ui-egui/src/shortcuts.rs`.
- Alias editor (desktop/web): ASCII validation, conflict confirmation, keyboard entry, reset and JSON import/export; `crates/ui-egui/src/customize/alias_tab.rs`.
- Block context and replacement (desktop/web): INSERT-only context with the same commands for U-BOT; `blockreplace` preserves transforms, matches attributes by tag and rejects xrefs/locked layers; `crates/ui-egui/src/ribbon/contextual.rs` and `crates/engine/src/cmd/blocks/replace.rs`.
- Blocks/History panels (desktop/web): dockable block insertion and command replay, saved placement and legacy Blocks ID; F2 retains command-line history expansion; `crates/ui-egui/src/docking.rs`, `src/dialogs.rs` and `src/cmdline.rs`.
- CAD Manager/Minimal presets (desktop/web): local management layout and TabsOnly canvas layout; SIMPLE stays the safe fallback, with no company authorization service; `crates/ui-egui/src/wsprofile/presets.rs` and `src/wsprofile/presets/{CAD_MANAGER,MINIMAL}.json`.
- Screen remap (desktop/web): proportional dock/floating geometry with split/panel clamps on resize/scale changes; desktop floats remain inside one main window, browser owns web monitor placement; `crates/ui-egui/src/wsprofile/apply.rs` and `src/dock_clamp.rs`.

### QA 2026-10-23

Web QA used integration wasm artifacts in headless Chromium, real device-scale factors 1/2,
EN/VI: first pass `0055a51`, re-check `4ea3c75`. Linux gate `4ea3c75`, run 39874361985,
was green (fmt, clippy -D warnings, tests, wasm). Its Windows desktop CI job was cancelled
when GitHub Actions blocked the repository ("repository invocation blocked"); there is
no Windows CI evidence. Desktop smoke used a local `cargo build --release -p cadcraft`
at `d490620` on Windows 11, isolated `CADCRAFT_CONFIG_DIR`, a control port and
`ui.screenshot`, at 1366×768 logical / 150% display scale.

| Check | Result / evidence |
| --- | --- |
| Web ribbon and chrome | Four modes/flyout at 1366×768, 1920×1080 and 200% (683×384 CSS, DPR 2); Display Mode lists all four. Compact text buttons and ‹ › paging reach Clipboard at 1366. Density modes, Block context and alias page render; Customize has four columns and lists ≥5 rows; Options closes on Esc. |
| Focus / fullscreen | Web Focus exit is top-centre, clear of ViewCube; Esc restores layout. Same-origin click enters browser fullscreen; cross-origin iframe without `allow="fullscreen"` falls back to Focus with a blocked status. Desktop fullscreen covers 2560×1600 px; Esc returns to the window. Desktop Focus hides chrome and Esc exits; TabsOnly is accepted. |
| Vietnamese layout | Checked at 1366/900/600/450 px; Properties chips/selection combo do not overlap at 900. Pre-existing untranslated Properties labels, missing CJK/Arabic language-name glyphs, clipped menu and overlapping status bar at ≤600 px remain. |
| Open observations / remaining QA | Default desktop workspace has no ribbon tabs: TabsOnly/Compact show empty strips (~40/95 px). Physical monitor removal / OS relocation (TC15, UX07, H13), real Telex/VNI typing, screen readers and browser-owned fullscreen Esc remain unverified; headless input cannot deliver the latter. Other row-specific checks remain in acceptance. |

## V3.1 GĐ4: local persistence v3

2026-10-23 · Source inventory with recovery, migration and safe-mode smoke recorded below;
real browser quota exhaustion and concurrent-tab race QA remain pending.

- Workspace sets and exports write numeric `schemaVersion: 3`, camelCase schema keys and
  unchanged snake_case enum values. Canonical SHA-256 checksums cover stored sets, snapshots
  and exports. Readers migrate 1.x profiles, retain unknown fields and keep the exact v1
  original before replacing it. `ui.workspace.rollback` restores that original and suspends
  workspace writes until restart; see the [migration runbook](docs/workspace/migration-runbook.md).
- Web workspace storage preloads an in-memory mirror from IndexedDB database `cadcraft`.
  A commit checks the stored revision and writes current, snapshot and pruning in one
  transaction. Accepted writes remain pending until the transaction completes. Quota recovery
  retries after pruning older valid snapshots, retaining current, the latest valid snapshot,
  damaged evidence and the migration backup. The old localStorage current key is retained
  for one release. IndexedDB failure falls back to localStorage, then a store that reports
  failed saves if localStorage is unavailable.
- A Device layer between User and Session owns interface scale, screen and layout geometry,
  including the dock tree. Exports omit it; imports keep this device's geometry. Drawing and
  layout save states have separate status labels; workspace changes debounce for 600 ms.
- Workspace safe mode uses SIMPLE without workspace-store reads or writes through `WsState`:
  desktop `--safe-mode`, web `?safe`, or `ui.workspace.safemode {on: true}`. Ending it discards
  temporary layout edits and reloads the stored workspace. Web host preload/migration still
  precedes safe attachment; browser storage isolation needs further QA.
- With IndexedDB available, web dirty drawings autosave as DXF through the existing SAVETIME
  planner, independently of profiles (64 MiB per drawing). Visibility/pagehide events request
  urgent saves. Drawing Recovery offers stale-instance drawings; recovered drawings are dirty
  and have no source path. `ui.recovery.status` reports drawing and workspace recovery separately.
- `ws_sync` uses user-owned `/command_line/lines` in place of device-only `/ui_scale` for its
  remote conflict probes; `ui_scale_is_not_synced` covers local scale retention. These are
  MemoryRemote tests, not a cloud-sync implementation. Fonts still use localStorage; real
  quota exhaustion and concurrent-tab races remain unverified. Scoped crash recovery is
  recorded below. Test mappings are in
  [acceptance](docs/workspace/acceptance.md#v31-gđ4-local-persistence-source-inventory).

### QA 2026-10-23

Web `0055a51` and Windows `d490620` smoke supplement the Linux gate recorded under GĐ3.

| Check | Result / evidence |
| --- | --- |
| Separate status labels | Untruncated at EN 1366/1920 and VI 1366/200%. |
| Web recovery / safe mode / import | After a renderer crash with heartbeat older than five minutes, Drawing Recovery lists the autosaved drawing; layout restores separately. `?safe` shows the safe preset and unsaved-layout notice. Import opens a JSON-pointer changes preview with Import/Cancel before applying. |
| Desktop migration / rollback / safe mode | `aged-5y.json` migrates 1.0.0 → schemaVersion 3 with byte-identical `backup-v1.json`. Rollback returns `{"restored":"1.0.0"}`, restores exact original bytes and reports saving suspended until restart. `--safe-mode` reports Safe mode; a ribbon change leaves the stored current set untouched. |
| Remaining QA | Real concurrent-tab IndexedDB races, quota exhaustion, transaction abort/fallback, browser startup storage isolation and asynchronous rollback durability remain unverified. Recovery edge cases remain in acceptance. |

## Smart Plotter: batch jobs

2026-10-23 · GĐ5 queue, workers, Folder mode and CLI source coverage, with scoped runtime
QA below. T12 adds desktop printer discovery and checked queue submission with PDF
fallback; physical-printer QA and T13 benchmarks remain pending (T13 is not merged).

- `ubplot.publish {background: true}` queues a persisted job and returns `jobId`/`QUEUED`;
  the default synchronous publish retains its existing result. Desktop runs a worker thread;
  web advances at most one sheet per frame and commits progress to IndexedDB `print-jobs`.
  Interrupted UI jobs require Resume or Discard; web resume requires the same source drawing.
- Manifests record ordered sheet status, attempts, checksums, output file/page indices and
  delivery destinations. Resume reuses valid completed artifacts and skips recorded deliveries;
  missing or changed undelivered artifacts are rebuilt. Failed sheets retry within the job's
  limit; a file group containing failures is withheld while other groups can be delivered.
- `ubplot.jobs` lists, inspects, resumes, cancels and removes jobs. Desktop stores them under
  `<settings dir>/jobs`; CLI defaults to `<OUT directory>/.ubplot-jobs`. Folder mode bounds
  recursive DWG/DXF discovery, records skipped paths/reasons and rereads source hashes before
  rendering. `folder.json` selects its file loader on resume.
- `cadcraft-cli ubplot` accepts a drawing or `--folder`, output grouping and job-store options;
  `--templates FILE` supplies a strict registry for that run only. CLI has no printer host.
  See [plotters](docs/plotters.md#batch-jobs) for the manifest excerpt, limits, storage and
  CLI syntax; no batch performance numbers are claimed.
- `ubplot.printers {refresh?: false}` lists desktop printers with a 60-second discovery cache.
  System-printer papers feed existing device checks; built-ins and plotter files keep precedence.
  Background publish records the system printer. Missing/offline devices and missing PDF
  PrintTo handlers retain PDFs with manifest WARNs; successful submissions record `printer:<name>`.
  Windows uses CIM paper names and PrintTo; CUPS uses `lpstat`/`lpoptions`/`lp`. Profiles are
  unchanged. Processes are bounded at 20 seconds and 4 MiB output. Added tests await CI;
  the surveyed Edge handler lacks PrintTo, and no physical-print pass is claimed.

### QA 2026-10-23

Web `a664cc8`, re-checked at `4ea3c75`, and Windows `d490620` smoke supplement the Linux
gate recorded under GĐ3. These are correctness checks, not benchmark measurements.

| Check | Result / evidence |
| --- | --- |
| Web interruption / resume | Block → all → Quick Plot 100 sheets, merged at 64 pages/file. Plot Jobs shows progress, current sheet and Cancel. Closing mid-job and reopening shows Interrupted with Resume/Discard. Resume without the source reports `SOURCE_CHANGED`; with it open, Done 100/100 yields 64 + 36 pages without duplicates. |
| Job panel / keyboard | `UBPLOT.JOBS` opens the left panel clear of ViewCube and focuses the first job action; Enter resumes, providing the Cancel/Resume keyboard path. Status bar shows Done after resume. |
| Desktop publish / Folder | Background publish of 20 sheets at 8 pages/file finishes DONE 20/20, PDFs 8 + 8 + 4. Folder mode on three DXFs × four approved A1 frames finishes DONE 12/12 with 12 split PDFs and no drawing open. Jobs panel is on the left with a keyboard hint and per-file Open folder. |
| Remaining gates | Real browser quota exhaustion, physical-printer submission and benchmark numbers remain pending. T13 is not merged, awaiting the user decision on T13B. |

## V2.2 GĐ6

- UBPLOT print profiles merge Platform → Company → Project → SheetSet → Drawing → User,
  preserving inherited locks. The Print Profile dialog shows origins and locked fields;
  `ubplot.profile` supports JSON edits/import/export without dialogs. SheetSet has no host
  binding yet. Desktop keeps last-good copies; browser print settings last for the visit.
- Frame templates have versioned ids, approval status and source hashes. Read-only audits
  feed explicitly approved baseline imports; changed sources supersede prior active versions
  while retaining them. Revision/duplicate/template reports are available as JSON or CSV.
- LISP adds `getpropertyvalue` and `ubplot-*` adapters. General VLA/ActiveX and AutoCAD `-plot`
  prompt compatibility remain unavailable.
- APPLOAD asks before loading unreviewed source; JSON APPLOAD and `(load)` require an approved
  digest. The LISP panel shows Reviewed/Unreviewed and eight digest characters. Desktop
  **Allowed folders…** controls manage write roots through LISPSANDBOX; web shows a read-only
  notice because LISP file streams cannot write there. SAVE/SAVEAS/WBLOCK still use host I/O
  outside this policy. MCP cannot change permissions or Company print policy.
- Editing routines retain one undo step and produce audit records. The panel shows the latest
  20, newest first; desktop rotates JSONL logs and web retains the session ring. Company locks
  and write restrictions are local policy, not an OS security boundary.

### QA 2026-10-23

Web `4ea3c75` QA and Windows `d490620` smoke supplement the Linux gate recorded under GĐ3.
`d490620` (Print Profile column fix) was verified locally only:
`cargo clippy --release -p cadcraft-ui-egui --all-targets -D warnings` clean and
`cargo test --release -p cadcraft-ui-egui --test ubplot_profile_ui` 2/2 pass.

| Check | Result / evidence |
| --- | --- |
| Web LISP panel | Empty state, Allowed folders… read-only notice and Load Application… reachable at 1366×768 and 200%. Web APPLOAD asks for a file name without a picker; loaded-file state was checked on desktop. |
| Print Profile | Value column was ~40 px wide at 1366/200%, cutting values. Fixed in `d490620`; desktop shows wide values in full ("CADCraft PDF", "{stem}"). Web re-check of the fix remains pending. |
| Desktop APPLOAD | Unreviewed file prompts with digest `ede1f430` and Yes/No/Always (default No). N refuses it and its command remains unknown; Y loads it, its command runs and the panel shows "Unreviewed ede1f430". |
| Open observations / remaining gates | P3: a long APPLOAD path overflows the floating command line. The LPC template audit step remains blocked on LPC-KHUNG TEN.dwg / LPC-ISO.dwt; AutoCAD round-trip acceptance is not claimed. |

### LPC samples (2026-10-23)

- Native golden checks read the local reviewed manifest and four DWGs through
  `UBOTCAD_LPC_DIR`; no sample data is committed. They check source hashes, sheet counts,
  exact issue-code counts, attributes, paper sizes and unchanged originals after scans.
- The three KC samples have 4, 8 and 15 `Khungten` INSERTs respectively. Each produces one
  297×420 mm sheet with `KIEU=A3`; all sheets correctly carry `FRAME_AMBIGUOUS` BLOCK because
  their closed outlines belong to missing xrefs (each frame also reports `XREF_MISSING_OUTSIDE`).
  PHỤ TRỢ produces 12 layout sheets at 297×420 mm with `PAPER_CUSTOM`, `FONT_MISSING` (17, SHX
  not available) and `PLOT_STYLE`, without BLOCK issues.
- `ubplot.templates audit` refuses these project drawings with `AUDIT_LIMIT`; one KC sample
  pins that refusal. The reviewed template uses plain registry import (approved, version 1).
  The plan's template audit step remains **blocked on LPC-KHUNG TEN.dwg / LPC-ISO.dwt**,
  which were not supplied; project-sample checks do not replace that baseline audit.
- Attribute text was observed in legacy TCVN3 (.VnTime), rather than Unicode. These checks
  pin the reviewed attributes; they do not establish legacy text conversion or font parity.

## KCS Plotter areas (KP / KL)

2026-10-26 · Print the way LPC prints with KCS Plotter (KetcauSoft) and a PDF printer.

- UBPLOT scan mode `kcs`: each Model-space LINE on layer `KCS_Plotter` (any case) is the diagonal of one window sheet; `handles` limits it to selected markers. Sheets default to ISO A3, orient by the window's long side and fit to paper, with `scale_label` `1:n` snapped to a whole `n` within 0.5 %. Lines with no width or height are skipped with plan-level WARN `KCS_LINE_DEGENERATE`; none at all is an error ("Không tìm thấy dấu hiệu của các vùng in!" in Vietnamese).
- Order replays KCS's own `Sap_Xep_Window_List` (decoded read-only from the plug-in's IL): an exchange sort over the lines in drawing order, top edge descending, then left edge ascending within a row of tolerance first-window-height / 12.5.
- The marker layer never plots on KCS sheets, whatever its plot flag: sheets carry `exclude_layers` and publish/background jobs plot from a copy with those layers set not to plot. Publish already merges into one PDF by default.
- `KP` (`kcsplotter`) scans all markers and opens the Quick Plot review with the new Source row on "Vùng in KCS (layer KCS_Plotter)"; `KL` (`kcsarea`) draws one marker from two points ("Chọn điểm đầu" / "Chọn điểm cuối"), creating `KCS_Plotter` with plotting off when missing, in one undo step. Typed UBPLOT gains the `Kcs` keyword. Fixed 0°/90° orientation is not offered (UBPLOT has no forced orientation); KPP (several files) is not ported.
- Checked on LPC's drawing with its xref: 17 A3 sheets in KCS order (2 x 1:100, 8 x 1:110, 7 x 1:50), one merged 17-page PDF without the marker layer.

## Xref files on the web

- The browser can't follow an xref's saved path, so a drawing opened on the web lost its xrefs (the LPC title-block frames are one). Now, after such a drawing opens, the command line names the missing xrefs ("Xref chưa nạp: … — mở bảng External References (XREF) và bấm Chọn file…"), and the External References palette shows **Choose file…** (vi "Chọn file…") for an xref that is Not Found or Unresolved. The picked DWG or DXF is loaded into that xref as a Reload from disk would load it: same parsing and binding (`xref/load.rs`), status Loaded, one "External References" undo step. A file of another name is accepted and the echo names it. A file that can't be loaded (not DWG/DXF, unreadable, over the size limits) leaves the drawing unchanged with a message. The picked file's own xrefs are not looked for; they stay unloaded and are listed on the command line.
- Engine: `Session::reload_xref_from_bytes` (`cmd/blocks/xref/picked.rs`) runs through `Session::execute_as`, the body of `execute` with the command's JSON form swapped for a call that takes bytes, so no base64 copy of the file is made. UI: `Services::pick_xref_file` (set only by the web app; the desktop palette is unchanged) and `CadApp::attach_xref_file`. Web: upload purpose `Purpose::Xref`.
- Nothing is kept: after a reload the file has to be picked again (IndexedDB storage is future work). One pick loads every xref of the drawing that is Not Found or Unresolved and whose saved path has the same file name (folders and case ignored, `\` or `/`), in the same undo step, with one "loaded from" line each; xrefs already loaded or unloaded are left alone.
- To avoid picking again on every visit: after the xref loads, **Bind** (or **Insert**) it in the palette and save the drawing. The frame then becomes part of the drawing, and the saved file keeps it.
- The command-line hint and the "drawing no longer open" error are logged in English and translated when shown (`echo` context), like engine messages: on the web a drawing can open before the UI language applies, which left the hint in English on a Vietnamese UI.

### XREF palette and -XREF on the web

- Status table (`cmd/registry.rs`): on the web only `xattach` and `xopen` are unsupported (they read files from disk); `xref`, `-xref` and `xbind` are available. `option_status_on` marks -XREF's Reload, Path, Attach and Overlay options unsupported on the web; `-xref` refuses them there with a message pointing to Choose file… (JSON and typed forms alike). Unload, Detach, Bind, Insert (bind keeping layer names) and Type work in memory. The desktop is unchanged.
- Palette (`ui-egui/src/xref_controls.rs` decides what shows): on the web, Attach DWG…, Reload All and Open are hidden; Reload shows only for an xref that is not loaded and opens Choose file…; the saved path is read-only with the note "On the web, use Choose file… to load" (vi "Trên web, dùng Chọn file… để nạp"), and Apply is hidden.

### Quick Plot: why Publish is disabled

- The reason now shows as a line next to Publish instead of only in a tooltip. Unapproved warnings read "Approve or exclude the warnings under Exceptions to publish" (vi "Chấp nhận hoặc loại trừ các cảnh báo ở mục Ngoại lệ để xuất bản"); the other reasons are "No sheets to publish" and "Fix or exclude blocked sheets before publishing a merged PDF".

2026-10-29 · Hovering over block references no longer stalls (UbotCAD V5.2-C, lag on Ryzen 5 2600 + GT 730).

- Picking under the cursor (rollover highlight and single-click pick) builds only the block contents within the pick box (`render::Options::near`) and takes solid hatch fills as their boundary loops (`Options::fill_loops`, `DisplayList::hit_fills`) instead of triangulating them.
- Hatch extents (ZOOM Extents, the spatial index, window selection, picks) come from the boundary loops directly (`geom::loop_bounds`, the same value as before bit for bit) instead of copying every loop into segments: 0.47 to 0.04 ms for a 3000-point hatch.
- Native release, 15 title blocks with 7 solid hatches of 3000 points each (`engine/tests/pick_insert.rs`, ignored timing tests): 0.5 / 1.0 ms per pick away from / on a hatch in a drawing past the spatial-index threshold; 4-8 ms in a drawing too small to index, where every pick measures all 15 blocks.
- Web build in Chrome, moving the mouse over those title blocks for 4 s (machine loaded by other builds): main thread busy 85% → 40% and long tasks 6 → 0 at normal CPU speed; at 4x CPU throttling, long tasks 33 (up to 176 ms) → 2-14 (up to 55-105 ms) and pointer moves handled 40 → 85-120. The long tasks left also happen over blank canvas: they are redraw cost, not picking.
- A point inside a solid hatch of a block now picks the block, and a point in that hatch's island doesn't, as for a hatch outside a block. Trim/extend, hatch boundaries and other callers of `hit_polylines`/`entity_distance` are unchanged.
- Desktop Ctrl+V when the Windows clipboard holds no text (a screenshot, copied files, another CAD program's objects, or a clipboard another program keeps busy): egui-winit used to drop the key, so nothing happened. `vendor/egui-winit` is egui-winit 0.36.2 (Emil Ernerfeldt, MIT OR Apache-2.0), used through `[patch.crates-io]`, with one change in `State::on_keyboard_input` marked "UbotCAD:": it now passes the key on as a key press, which the Ctrl+V binding turns into PASTECLIP with the drawing clipboard. Text on the clipboard still arrives as a paste as before. The web build doesn't use egui-winit.

## V5.8.1 góp ý KTS/KC (đợt 1)

2026-10-30 · Fixes from the architects' and structural engineers' feedback (UbotCAD V5.8.1 Parts 01–04). Source audit and the items still open: [docs/ubotcad-v5-8-1-g0-audit.md](docs/ubotcad-v5-8-1-g0-audit.md).

- Typed commands:
  - OS / OSNAP / DDOSNAP open Drafting Settings instead of toggling running object snap off. F3, the status bar and JSON calls still toggle.
  - D / DIMSTYLE open a Dimension Style Manager (set current, new, and DIMSCALE, DIMTXT, DIMASZ, DIMEXO, DIMEXE, DIMGAP, DIMDLI, DIMCEN, DIMTAD, DIMTXSTY, DIMDEC, DIMLFAC, DIMZIN, DIMTOL, DIMTP, DIMTM).
  - PU / PURGE open a Purge dialog listing what is unused by kind (`purge.list`), with Purge nested items, zero-length geometry and empty text, Purge Checked Items and Purge All. PURGE takes `types` and `nested`. -PURGE keeps its prompts.
  - WBLOCK / W ask for a file and write the selection, or the whole drawing with nothing selected. The written drawing keeps INSUNITS, MEASUREMENT and the unit formats (it was always inches), and WBLOCK writes through the shared file writer, so the web downloads the file instead of reporting success and delivering nothing.
  - A typed alias, the user's own included, reaches the same dialog as its command (MO opens Properties). Dashed forms (-PURGE, -LAYER) keep their prompts.
  - New aliases: MO (PROPERTIES), BL (BLOCK).
  - AutoComplete: Enter or Space on a partly typed name that is not itself a command, alias, LISP command or system variable runs the highlighted suggestion (HA, HAT → HATCH). Up and Down move through the suggestions while they show; otherwise they browse the history as before.
- Input reliability:
  - A mouse click on a ribbon, file, layout or palette tab no longer keeps the keyboard focus, which left the command line deaf to typing until the next click elsewhere. Keyboard activation still focuses the tab.
  - A press held up to 2 s (egui's default was 0.8 s) still counts as a click, so slow presses on ribbon and tool bar buttons are not dropped.
  - The command search index is built once per language, shortcut and alias set instead of every frame while a command name is typed.
  - Selection window: a press that moves at most 8 points before release opens a click-click window (it used to close a tiny window at once), and a second click that turned into a short drag closes it.
- Escape never leaves full screen: CAD users press it to cancel commands. Full screen is left with its button or Ctrl+Shift+F. On the web, entering full screen calls `navigator.keyboard.lock(["Escape"])` where the browser has the Keyboard Lock API (Chromium, Edge), so a short Escape reaches the app and only holding Escape leaves; Firefox and Safari still leave on Escape.
- Text:
  - At a free-text prompt (TEXT's contents, attribute values) the command line turns the OS input method on (`IMEOutput`), so Vietnamese Telex/VNI composes there. Command names, points and numbers keep it off.
  - TEXT draws a text cursor of the line's height at the insertion point of the line being typed.
  - Double-clicking a block reference with editable attributes starts ATTEDIT on it.
- Properties palette:
  - Linetype lists the library linetypes the drawing hasn't loaded (DASHED, HIDDEN, CENTER…); picking one loads and applies it. "Load..." opens the Linetype Manager (and its From File...).
  - A layout viewport shows Standard scale, Custom scale ("1:75", "2:1" or a number) and Display locked.
- Tool bar and ribbon right-click menus gain Toolbars ▸ and Palettes ▸ with a tick per bar and palette (Properties, Layers, External References… can be closed from there).
- Plot and Page Setup: "Custom" paper with Width and Height (mm, up to `MAX_PAPER_MM`) when no device is chosen, and a Plot Styles... button that opens the Plot Style Manager.
- TRIM trims XLINEs and RAYs: a cut XLINE leaves rays, a cut RAY a line from its base and/or a ray.
- Not run locally: the Windows GNU toolchain on the build machine has no assembler for `dlltool`, so tests ran on the `wip/**` CI gate only. Interactive behaviour (IME, keyboard lock, click timing) has not been checked by hand.

## V5.8.1 góp ý KTS/KC (đợt 2)

2026-10-30 · Second batch; statuses in [docs/ubotcad-v5-8-1-g0-audit.md](docs/ubotcad-v5-8-1-g0-audit.md) (#12, #20, #29, #31, #41).

- Edit Aliases: "Show commands without aliases", command suggestions from the catalog, and Remove Alias turns a built-in alias off (an empty command in the profile; Reset Aliases brings it back). The tab reuses the cached search index.
- Enhanced Attribute Editor: double-clicking a block reference with attributes, Edit Attributes... or ATTEDIT/EATTEDIT with one such block selected opens a Tag/Prompt/Value table applied through ATTEDIT.
- HATCHPICK previews the Hatch and Gradient dialog's pattern, scale, angle or gradient (`Session::hatch_pick_style`) together with the dialog's earlier picks.
- TEXTEDIT edits text in place: existing MTEXT opens the in-place editor with its contents and formats, TEXT and ATTDEF a one-line box at the text (`Interactive::editing_text`).
- OPEN echoes the entity types the screen can't draw (model space and layouts), and that images show as frames (`file::not_shown`).
- `purge.list` is view-only for the licence gate.

## V5.8.1 góp ý KTS/KC (đợt 3)

2026-10-30 · Third batch; statuses in [docs/ubotcad-v5-8-1-g0-audit.md](docs/ubotcad-v5-8-1-g0-audit.md) (#22, #35, #39).

- Plot Style Manager: Import... reads AutoCAD `.ctb`/`.stb` files (`PIAFILEVERSION` + zlib; colour, linetype, lineweight, end/join, fill) or our JSON; `stylesmanager` `load` takes `data` (base64) with `name`. New dependency `miniz_oxide` in cadcraft-doc.
- Layout from Template (`layout.import`, Insert ▸ Layout ▸ Layout from Template..., tab menu From Template..., LAYOUT T): copies a DWT/DWG/DXF's layouts with the blocks, layers and styles they use (`clipboard::transplant`, as PASTECLIP), free names "X (2)", the page's own plot style table; one undo step.
- REFEDIT shows a bar on the canvas while a reference is edited in place: Add/Remove from Working Set, Save Changes, Discard Changes.
- Web: uploads for plot style tables and layout templates (`Purpose::PlotStyle`, `Purpose::LayoutTemplate`).

## DXF that AutoCAD opens (acadrust)

2026-10-30 · A real drawing (dynamic blocks, a layer index) opened in UbotCAD and saved as DXF made AutoCAD 2025 refuse the whole file.

- acadrust is vendored in `third_party/acadrust` (0.6.8 from crates.io, MPL-2.0, changes listed in its `UBOTCAD-CHANGES.md`) instead of used unmodified from crates.io (0.6.4). 0.6.8 already fixed two of the six faults found (alignment grip orientation groups, `70 -9999` in visibility parameters); UbotCAD fixes the other four in its DXF writer and reader: the proxy node's extra subclass marker, the lookup parameter's and lookup grip's "LookUp" markers and group order, and the 90 before the first layer index entry.
- 0.6.8 converts hatch ellipse edge angles itself, so the bridge no longer does (`hatch_edges.rs` removed; it would convert twice). Groups 50/51 of an ellipse edge are circular angles, as AutoCAD writes them (checked against AutoCAD 2025); CADCraft's DXF reader took them as ellipse parameters and now converts them.
- Measured with UbotBuild `scripts/interop/run-cad01.ps1` on five customer drawings (AutoCAD 2025 reopening each output): AutoCAD now opens 5/5 DXF files UbotCAD writes (0/5 before). Two drawings keep known differences (a missing dimension arrow block, extents shifted).
- Tests: `crates/dwg/tests/dynamic_block_dxf.rs`, `crates/io/src/tests.rs` (`hatch_ellipse_edge_angles_are_circular`).

## DWG that AutoCAD opens (acadrust)

2026-10-30 · DWG files UbotCAD saved from the same five drawings: AutoCAD 2025 refused four (`ErrorStatus=53`), and Vietnamese names came out as `\U+XXXX`.

- Extended data: a null handle (`1005 0`, in AutoCAD's `ACAUTHENVIRON` data of block records) is kept, and an application with no data is no longer written with size 0 (the end-of-data marker, which shifted the rest of the record).
- `\U+XXXX` escapes in DXF text are always decoded, as AutoCAD does, so names from the bridge's R2000 DXF reach the DWG as text.
- Render presets keep their class version (acadrust shifted it by file version, writing 3 into R2018 DWG; AutoCAD stores 2 in every version).
- Data links are read and written in AutoCAD's layout: linked objects as handles only, then the data map (an Excel link's connection string, source date and update options), flagged in DWG by bit 8 of the option.
- Measured with `run-cad01.ps1` on the five drawings: AutoCAD opens 5/5 DWG files UbotCAD writes (1/5 before these fixes). One has no difference; one only the xref-dependent layers (as AutoCAD's own control); one the text style fonts UbotCAD fills in; two the dimension arrow block and the extents already seen in DXF.
- Tests: `crates/dwg/tests/xdata_null_handle.rs`, `cif_escapes.rs`, `render_settings_version.rs`, `datalink.rs`.

## Customer drawings as AutoCAD draws them

2026-10-31 · Differences left after AutoCAD opened UbotCAD's DWG and DXF of five customer drawings (UbotBuild `docs/interop/run-2026-10-30.md`): a missing arrowhead block on two, extents moved on two, font files on one, and a warning about regions that were in fact saved.

- Leader arrowheads: a standard arrowhead block nothing inserts is made by the writer, and was made only for dimension styles and dimension overrides. A LEADER whose DSTYLE xdata names one (DIMLDRBLK, `341`, e.g. `_DOTSMALL`) got a null handle and drew AutoCAD's default arrow; the writer now makes those too.
- Dimension blocks: AutoCAD draws a dimension's `*D` block moved by the dimension's group 12 (a dimension copied into a block keeps its old geometry and that shift). The reader ignored it, so such dimensions drew far from their points, in UbotCAD and in the files it wrote; the block's geometry is now moved there on reading (when every dimension using the block agrees on the shift).
- Extents: attribute definitions inside a block, and attributes with no value, no longer count in a reference's extents, as in AutoCAD (a title block of empty attributes far off moved ZOOM Extents).
- Clockwise hatch arc edges read from DWG: acadrust took the angles DWG stores (360° minus each, as DXF) as the true ones, so the arc came out as its complement; fixed in `third_party/acadrust` (its `UBOTCAD-CHANGES.md`).
- Text styles named by their TrueType family alone (`3` empty, family in `ACAD` xdata, e.g. `.VnTime`) are written back with no font file instead of the family as a file name AutoCAD looks for and substitutes.
- Saving DWG before 2013 no longer reports 3D solids, regions and bodies as not saved when they carry their ACIS data: the DWG writer writes it in their records (G05: 22 regions reported, all 22 reopened in AutoCAD).
- Tests: `crates/io/tests/autocad_drawing_fidelity.rs` (each fails without its fix), `crates/engine/tests/save_reports_not_saved.rs`.
- Tables (G02's schedule, 2026-10-31 later): a table's `*T` block is written in the table's own axes (insertion point at the origin), as AutoCAD writes and draws it; in the WCS a DWG table far from the origin drew twice as far and moved ZOOM Extents.
- TABLESTYLE cell types come data, title, header in a file (AutoCAD's Standard style: the second has the title's 0.25); read in the order data, header, title, the title row took the header's style.
- A text style of fixed height sets the height of the table text that uses it, as in AutoCAD (G02: 250 and 500 over the style's 0.18).
- A cell that shows a FIELD (344) and no text of its own shows the field's value (its `301`, or its code with each `%<\_FldIdx n>%` filled from its child fields): G02's 21 formula cells.
- acadrust: a TABLESTYLE read from DWG writes its text styles' names to DXF (`third_party/acadrust/UBOTCAD-CHANGES.md`).

## V5.8.1 góp ý KTS/KC (đợt 4)

2026-10-31 · Fourth batch; statuses in [docs/ubotcad-v5-8-1-g0-audit.md](docs/ubotcad-v5-8-1-g0-audit.md) (#2, #4, #37).

- PLOT in a layout: `plotArea` layout | extents | window (paper units). `PdfOptions::layout_window` lets PDF, PNG and SVG plot a window of a sheet only when asked; a stray `window` on a whole-sheet plot is dropped. The Plot dialog offers the areas and "Window <" picks the corners on the sheet (PLOTWINDOW works in paper space).
- Dimension Style Manager (`managers/dimstyle.rs`): New, Modify, Override, Compare and Delete with AutoCAD's seven tabs. New engine command `dimstyle.overrides` sets or clears the current style's overrides (header DIM* variables) in one undo step.
- Options: Files, Plot and Publish and System tabs. ZOOMFACTOR, PLOTTRANSPARENCYOVERRIDE and ACADLSPASDOC are profile variables; QNEWTEMPLATE is kept in the profile (`qnewTemplate`).

## V5.8.1 góp ý KTS/KC (đợt 5)

2026-10-31 · #41 "some lines of an outside drawing don't show"; status in [docs/ubotcad-v5-8-1-g0-audit.md](docs/ubotcad-v5-8-1-g0-audit.md). Measured on 82 customer DWGs from Downloads: the objects that didn't draw were REGIONs (SAT and SAB), ARC_DIMENSION / LARGE_RADIAL_DIMENSION, OLE2FRAME and a few 3DSOLIDs.

- Proxy graphics (`cadcraft_doc::proxy_graphics`): objects of types CADCraft keeps as read draw the picture they carry (DXF 92/160 + 310; lines, polygons, circles, arcs, meshes, shells, text, colours, model transforms), as AutoCAD does. An OLE object without one shows its frame.
- ACIS edges (`cadcraft_doc::acis`): REGION, 3DSOLID and BODY draw their edges seen from above (2D wireframe) from SAT text (DXF/DWG up to 2010, groups 1/3) or SAB/ASM binary in the data store (2013 and later): straight, circular/elliptical and B-spline edges, placed by the body's transform.
- ARC_DIMENSION and LARGE_RADIAL_DIMENSION draw their `*D` block, shifted by group 12 like a DIMENSION's (their proxy graphics are only a placeholder naming the class). DXF/DWG saving no longer drops those blocks.
- These objects count in the extents and are drawn in plots; they are not selected, since commands can't change them. OPEN reports only objects that still draw nothing.

## V5.8.1 góp ý KTS/KC (đợt 6)

2026-10-31 · #28 "STRETCH doesn't work" and #30 "area and coordinate fields that update themselves"; status in [docs/ubotcad-v5-8-1-g0-audit.md](docs/ubotcad-v5-8-1-g0-audit.md).

- STRETCH with objects selected first (a crossing window, then S) stretches them with that window, as AutoCAD does; it used to clear the selection and ask again. Objects picked one at a time move whole.
- STRETCH moves the arc ends inside the window and keeps the arc's height over its chord; hatch boundaries, spline control or fit points, 3D polylines, leaders, multilines and wipeouts move the vertices inside (they used to move only when their first grip was inside). A hatch wholly inside moves.
- FIELD: a multiline text (or an existing TEXT/MTEXT) shows the area, perimeter, length, position, X, Y, radius or diameter of an object, with a unit factor (e.g. 0.000001 for mm² to m²), decimals, prefix and suffix. It is worked out again after every command that changes the drawing and shows `####` when the object is erased. UPDATEFIELD updates on demand. Fields are kept in DXF/DWG (`CADCRAFT_FIELDS`); AutoCAD sees the last value as plain text, and AutoCAD's own fields are not yet read as live fields.

## V5.8.1 góp ý KTS/KC (đợt 7)

2026-10-31 · #30 fields, continued: AutoCAD's own fields and level marks. In 12 customer DWGs from Downloads the fields were almost all on block attributes — level marks whose height is the block's own insertion point Y, or a formula (`AcExpr`) of a base level and line end points — not on plain texts.

- A field is a template with values: an object property (area, perimeter, length, position, X/Y, start/end point, radius, diameter, a dimension's measurement, a text's text), another attribute's text, or a formula of these (`+ - * / ^`, parentheses). Numbers follow AutoCAD's format codes: decimals, unit factor, prefix/suffix, X/Y/Z of a point, zero suppression, decimal separator.
- Block attributes can hold a field (`field` with `insert` + `tag`). A field reading its own block follows the block's copies: a copied level mark shows its own height.
- AutoCAD fields on texts and block attributes that read object properties or formulas are read as live fields; on 128 such fields of 7 customer drawings CADCraft's values equal the ones AutoCAD saved. Fields CADCraft can't work out (system variables, sheet sets, fields inside block definitions) keep their last text.
- A text or attribute edited by hand drops its field, as AutoCAD turns it into plain text.
- Fields of attributes are saved in the `CADCRAFT_FIELDS` record too (version 2; version 1 is still read).

## V5.8.1 góp ý KTS/KC (đợt 8)

2026-10-31 · #23 "a block edited in BEDIT comes apart", #24 "can't dimension in BEDIT" and #26 "no UCS"; status in [docs/ubotcad-v5-8-1-g0-audit.md](docs/ubotcad-v5-8-1-g0-audit.md).

- #23: a dynamic block reference whose grips were dragged shows an anonymous block (`*U…`). Saving the block in the Block Editor now rebuilds each of those from the edited block with that reference's own values (`cadcraft_doc::dynblock::rebuild_references`); they used to keep the old geometry, so the edit seemed to come apart from some references.
- #24: not reproduced. DIMLINEAR, DIMALIGNED and QDIM in the Block Editor go into the block and stay after a DXF round trip; a test keeps it so.
- #26 UCS (in the plan): the UCS command sets World, a new origin and X axis, a rotation about Z, an object's (line, polyline, arc, circle, text, block), Previous, and named coordinate systems (save, restore, delete, list). The 3D options are left out.
- Typed points (`x,y`, `@dx,dy`, `d<a`), Dynamic Input, ortho, polar and object snap tracking, the grid and grid snap (SNAPBASE/SNAPANG are in the UCS), ID and the status bar coordinates are measured in the current UCS. `*x,y`, `*@dx,dy` and `@*dx,dy` stay world coordinates.
- The UCS icon turns with the UCS and loses its World square; the icon and the ViewCube's pill open a menu with World, the named UCSs, New UCS and UCS Previous. The pill shows the UCS's name.
- The current UCS is kept in the drawing (UCSORG, UCSXDIR, UCSYDIR, UCSNAME; PUCS… for paper space) and named ones in the UCS table, in DXF and DWG (a DWG doesn't keep the current UCS's name yet); UCS changes are undone with U.

## V5.8.1 góp ý KTS/KC (đợt 9)

2026-10-31 · #40 "copy a picture in from outside"; status in [docs/ubotcad-v5-8-1-g0-audit.md](docs/ubotcad-v5-8-1-g0-audit.md).

- IMAGEATTACH (IAT, Insert ▸ Raster Image Reference…) puts a PNG or JPEG into the drawing: the file is picked, dropped on the window, or pasted (Ctrl+V of a screenshot or a copied picture, on the web), then placed with an insertion point and a width (default four tenths of the view's width; the UCS's angle).
- The drawing keeps the image file's bytes (`Drawing::images`), so the picture shows wherever the drawing opens: on the canvas with its pixels under the lines (fade honoured), in PDF plots (JPEG as it is, PNG with its transparency), through copy and paste between drawings, and in DXF/DWG (`CADCRAFT_IMAGES` record). AutoCAD reads the IMAGE and looks for the file by its name beside the drawing.
- Images whose files aren't kept (from AutoCAD drawings) still show their crossed frame. Model space pictures show and plot through rectangular layout viewports. Not yet: pasting pictures in the desktop app, polygonal viewports, IMAGECLIP.

## V5.8.1 góp ý KTS/KC (đợt 10)

2026-11-01 · #21 "no command to make a dynamic block"; status in [docs/ubotcad-v5-8-1-g0-audit.md](docs/ubotcad-v5-8-1-g0-audit.md).

- In the Block Editor, BPARAMETER (PARAM) adds a linear parameter (a distance, optionally limited to a list of values or an increment with minimum and maximum), a point parameter or a visibility parameter; BACTION (AC) adds a stretch action (a frame: lines and polylines with vertices in it are stretched, objects inside it move) or a move action following a linear parameter's base or end point or a point parameter; BPARAMETER Delete removes a parameter with its actions.
- BVSTATE makes, sets, renames and deletes visibility states (a new state starts as the current one, all shown or all hidden); BVHIDE and BVSHOW hide and show objects in the current state, and the editor shows the current state.
- They are written as AutoCAD keeps a dynamic block (`dynblock::author`: the evaluation graph in the block record's `ACAD_ENHANCEDBLOCK` dictionary, each parameter with its grips, with CLASS records), so after BSAVE a reference gets its custom properties in Properties and its grips, and changing them stretches, moves and shows its objects, also after a save to DXF or DWG. The block's objects are saved shown as its first state has them.
- The Block Editor's bar has Parameter and Action buttons and, for a block with visibility states, the state shown, Visibility States, Make Invisible and Make Visible; parameters (as dimensions or markers with their names), their grips and actions (stretch frames dashed) are drawn on the canvas.
- A dynamic block copied to another drawing (copy and paste, also through the system clipboard as DXF) keeps its parameters and actions, AutoCAD's ones too; a reference with values of its own is pasted as it shows.
- Not yet: rotate, flip, scale, array, lookup, polar and XY parameters or actions made in UbotCAD (those read from AutoCAD drawings keep working), parameter chains, moving a parameter by its grips in the editor; drawings with dynamic blocks made in UbotCAD have not been opened in AutoCAD yet.

- Windows 0.10.2 authenticates bounded release metadata with a pinned Ed25519 public key; offline signing creates a separate feed while keeping 0.10.1 compatibility.

- Windows 0.10.3 fixes PI sign-in before browser launch by using the canonical platform.pih.vn issuer, preserving strict OIDC/PKCE and licence verification, with visible sign-in progress and a specific issuer error.

- Windows 0.10.4 adds a title-row Sign in/Account entry, one-time browser SSO connection after account restoration, cancellation, and a fixed-argument ubotcad://connect MSI handler for the website.
### Wipeout frame setting from files

- The wipeout frame mode (`WIPEOUTFRAME`: 0 hidden, 1 shown, 2 shown but not plotted) is read from the `WIPEOUTVARIABLES` object (group 70) of the `ACAD_WIPEOUT_VARS` entry of the named object dictionary, which DWG files carry too, instead of staying at the default 1. A drawing without the entry keeps 1. DXF save writes the entry and a `WIPEOUTVARIABLES` class when the drawing has a wipeout or an explicit frame mode, and no longer keeps a stale raw copy of the entry (`dxf_raw::MODELLED_KEYS`).
### MTEXT underline and overline across spaces

- `\L..\l` and `\O..\o` now draw one continuous stroke per line, spaces between words included, as AutoCAD does; before, each word got its own stroke and the line broke at every space. A wrapped run gets one stroke per line, and a space at a run's edge (or next to an unformatted word) is not ruled. Stroke height follows the tallest text in the run. The rules are built per line after layout (`line_rules` in `fonts/src/mtext.rs`, also used by the paragraph/column layout).
## Vietnamese notes: vns.shx, chhbg.shx and missing TrueType fonts (FONT-01)

- `vns.shx` bigfont codes (`cadcraft_fonts::MissingBigFont`, display only): `/D` Đ, `/}` Ư, `/{` Ơ, `/g` and `/G` the diameter sign, `//` a slash; marks typed after their vowel, `/M` circumflex, `/W` breve (A) or horn (O, U), tones `/F` `/S` `/R` `/X` `/J`, put on the nearest vowel of the word before them (`CHIE/M/FU` is CHIỀU, `L/}/{/JNG` LƯỢNG). Any other code, and a mark with no vowel that can take it, is drawn as typed. **The table is inferred from one customer drawing and the PDF AutoCAD plotted from it, not from the vns.shx file**, which we don't have and may not read.
- `chhbg.shx` is read as TCVN3 drawn in capitals, like an `.Vn…H` font (AutoCAD plots `m¸c` as MÁC and `b25` as B25). Bigfont codes are looked up on the text as typed and only the text between them is legacy-decoded, so a capitals font doesn't turn `/s` into the code `/S`, and a letter a code draws (`Ê` of `E/M`) isn't read again as a TCVN3 byte.
- A missing TrueType font (a `.ttf/.ttc/.otf/.otc` file, or a style with its TrueType family) with no replacement and no FONTALT is drawn with the first installed of Arial, Helvetica, Noto Sans, DejaVu Sans, Liberation Sans instead of the wider stroke font; the font report names it (`FontInfo::with`), so the plot preflight shows `FONT_FALLBACK` instead of `FONT_MISSING`. Missing SHX fonts still use the stroke font.
- Accented Latin and Vietnamese letters missing from a text's font take a Latin face first (Noto Sans, then Arial, Helvetica, Segoe UI, DejaVu Sans, Liberation Sans) instead of the first wide-coverage CJK face, which on the web was BIZ UDPGothic.
## AutoCAD plot style tables (.ctb / .stb)

2026-10-27 · Import AutoCAD plot style table files into the drawing (spec V4.3 PLOT-01).

- `cadcraft_io::plot_style_file::read_plot_style_file` reads a `.ctb`/`.stb`: the `PIAFILEVERSION_2.0,CTBVER1|STBVER1,compress` + `pmzlibcodec` header, three little-endian u32 (Adler-32, unpacked size, packed size) and a zlib stream of `key=value` / `key{ }` text. Unpacking is capped at `MAX_TABLE_FILE` (4 MB) and parsing at 100,000 entries: a larger declared size, a zlib bomb, a cut-short or damaged stream (the zlib stream's own Adler-32) is an error, never a panic. The header's Adler-32 is not checked (public descriptions differ on what it covers), and a packed size past the end of the file reads to the end.
- Mapping: `mode_color` (else `color`) by its method byte: 0xC2, 0xFF and 0x00 are RGB in the low 24 bits (stock tables write black as -16777216 = 0xFF000000), 0xC3 with 1–255 is that index colour; -1, 0xC3 with other low bits, by layer/block/pen (0xC0, 0xC1, 0xC4 = -1006632960, 0xC5, 0xC8) keep the object's colour, as does any style whose `color` is such a sentinel. `color_policy` bit 2 is grayscale (dithering is ignored), `screen` is screening, `lineweight` indexes `custom_lineweight_table` (mm) with 255 = object, `end_style`/`join_style`/`fill_style` map to ours (4/5/73 = object). Plot style linetypes (anything but 31) aren't supported: dropped to the object linetype and counted.
- STYLESMANAGER `load` also takes base64 `data` and reads `path` as bytes; content starting with `PIAFILEVERSION` goes to the reader (installed by each app through `cmd::file::set_plot_style_reader`, since the engine doesn't depend on `cadcraft-io`), anything else is our JSON as before. A binary table is named after its file (or `name`) with the extension of its kind; the result carries `unsupportedLinetypes`.
- Plot Style Manager: **Import .ctb/.stb…** where the host has a file picker. The desktop opens its file dialog (filter "Plot style tables (CTB, STB)"); the web picks through `Purpose::PlotStyle` (accept `.ctb,.stb`, at most 4 MB) and loads the bytes as `data`. The command line and status bar say what was imported and how many linetypes were dropped.
- **Untested with a real customer `.ctb`/`.stb`**: the fixtures are built in the tests from the public description of the format. Check with LPC's own tables (e.g. a monochrome one) before relying on it.
### Quick Plot: plot style modes and lineweights

- `ubplot.publish` (Quick Plot, KCS) and background jobs plot with a plot style table and the lineweight setting: `plotStyleTable` and `lineweights`. An explicit value overrides every page, layouts included: "None" prints colours as displayed even where a layout's page setup names a table, and `lineweights: false` plots every pen at the thinnest width. Left out, they come from the print profile when a level above Platform sets them, else each page keeps its own setting as before.
- Both go through the profile lock check like paper and device (`LOCKED_BY_POLICY`); table names compare without letter case, and "None" equals "".
- Background jobs keep the table and lineweights in their definition (`plot_style_table`, `lineweights`) and in the job id only when a value was sent or a profile level above Platform set it. A publish with neither (the default Quick Plot dialog, or a JSON call without them and with no such profile value) writes the same job definition and job id as before this change; any explicit value gives a new job id.
- `JobRunner::step` renders each job with its own plot style through `SheetRenderer::job_renderer`, so the desktop and web Plot Jobs pumps, `ubplot.jobs resume` and Folder runs all honour it.
- A table that is neither the drawing's nor built in: the scan adds plan-level WARN `PLOT_PROFILE_MISSING` (vi "Thiếu bảng nét in") naming it, and `ubplot.publish` (sync and background) refuses that table with an error starting `PLOT_PROFILE_MISSING:`. "None" or a known table publishes and drops the warning from the remembered plan, so it leaves Exceptions.
- The Quick Plot Publish section has "Màu gốc" (sends "None"), "Đen trắng" (`monochrome.ctb`) and "Theo nét in" with "Theo thiết lập trang" (sends no table) followed by the drawing's and the built-in tables, and "In độ dày nét", sent only once changed in the dialog or set above Platform. Without such a profile value the dialog starts on "Theo nét in / Theo thiết lập trang", so layouts keep their page setup's table and lineweights and Model/KCS sheets print in colour. A profile table set above Platform starts on that table instead ("None" → Màu gốc, monochrome → Đen trắng, in the profile's own spelling), and "Theo thiết lập trang" is then not offered, since an unsent table means the profile's. A locked field is disabled with "Locked by company policy". "Theo nét in" with an unknown table disables Publish with a reason; the other two modes publish even when the profile names a missing table.

2026-10-28 · DWG saves never lose data silently (UbotCAD Cloud V4.2 §07, ADR-0005).

- `cadcraft_dwg::dxf_to_dwg_reported` returns what the DWG writer left out (`Dropped`: entities and objects by type); `cadcraft_io::write_reported` passes it on, and the apps wire it into the engine with `cmd::file::set_write_reported`. With that hook the writer's list is exact; without it the engine still estimates entity losses (`not_saved_as`), now skipping xref blocks, whose objects are never saved with the host.
- SAVE/QSAVE/SAVEAS report `notSaved`, `objectsNotSaved`, `dataNotSaved` (xdata on BLOCK, reactors on table records), `readNotes` and `skippedRecords` (records the reader couldn't place) on the command line and in the result; lists name 6 types, then "N more types".
- Saving over the file the drawing was opened from (OPEN or RECOVER; SAVEAS doesn't change it) is refused when the new file would leave out anything that file holds, with a message saying how to save instead (SAVEAS another name, or DXF). A new drawing, a lossless save and the web download are unchanged.
- `cadcraft-cli convert`/`--save`/`--export` print the same lists and refuse to replace the opened file with a lossy copy.
- About names acadrust (MPL-2.0, used unmodified) with links to its source and the licence (MPL-2.0 §3.2(a)).
- Tests: DWG saves are byte-identical across saves, versions, a reopen and UI language/theme/workspace changes (QA-032).

2026-10-29 · DWG save loss coverage after acadrust 0.6.4 (UbotCAD Cloud V4.2 §07/§12, ADR-0005).

- Measured through DWG (`dwg_preserves_or_reports_record_data`, `dwg_drops_reactors_on_every_symbol_table_record_type`): lost are xdata on the BLOCK entity and reactors on LAYER, LTYPE, STYLE, DIMSTYLE, APPID, VIEW, VPORT and UCS records; kept are xdata on LAYER and BLOCK_RECORD, 430 colour book names on layers and entities (from AutoCAD 2004), reactors on entities and XRECORDs in a layer's extension dictionary (this includes `ADSK_XREC_LAYER_*_OVR`).
- Every lost item is now reported as `dataNotSaved` (commits 20d3df9, 944ff15), and a lossy QSAVE over the opened DWG is refused.
- A save below AutoCAD 2004 (SAVEAS with version 2000) no longer fails on colour books: it strips them (430) and reports "colour book on LAYER" / "colour book on entity"; a true colour (420) is approximated by the writer to the nearest ACI index, not stripped, and reported as "true colour on LAYER" / "true colour on entity" (af3535f, 9615e61).
- §12 silent loss: removed in cadcraft 9615e61 for the four kinds above; still awaiting a check on a real DWG corpus.
- Per-viewport layer overrides are kept raw: CADCraft does not yet show or edit `ADSK_XREC_LAYER_*_OVR`, and AutoCAD does not see CADCraft's VPCOLORS. A two-way mapping is a separate feature, not part of this change.

2026-10-30 · Host save acknowledgement (UbotCAD Cloud client, `?host=parent&ack=1`).

- With `ack=1` next to `host=parent` (any other `ack` value is ignored) `cadcraft:ready` carries `ack: true`. A drawing save (SAVE, SAVEAS) goes out as `cadcraft:save { id, name, bytes, report }` instead of `{ name, bytes }`: `id` counts up from 1, `bytes` is a transferred `ArrayBuffer`, `report` is the Cloud `SaveReport` (snake_case), which carries the DWG loss lists from the 2026-10-28 entry.
- The drawing stays unsaved until the parent answers `cadcraft:saved { id, ok, error? }`: `ok` true once the file is durably stored, false with a short `error` otherwise. No answer within three minutes counts as a failure. A second save is refused while one is pending, and the app repaints while it waits. A confirmed save makes the app send `cadcraft:dirty` again, because the parent clears its own flag.
- Exports (SVG, PNG, PDF, plots) are not posted in ack mode, since the parent can only store drawings: they download in the browser. Without `ack=1` the host protocol is unchanged.
- Only the same-origin parent window is heard or answered; see the module doc of `apps/cadcraft-web/src/host.rs`.

## UbotCAD Distributed Cloud: S0 audit and drawing package manifest

2026-11-09 · Spec 03 "UbotCAD Distributed Cloud" (PI Production Engineering v2). Audit, decisions and open items: [docs/ubotcad-cloud-s0-audit.md](docs/ubotcad-cloud-s0-audit.md).

- `wip/cloud` (host save acknowledgement, DWG save loss reports, Quick Plot plot styles) merged into main. Where main had since done the same work another way, main's version is kept: AutoCAD .ctb/.stb are read by `cadcraft_doc::plotstyle::acad` (the branch's `cadcraft_io::plot_style_file` and `set_plot_style_reader` are removed), hatch ellipse edges are converted by acadrust 0.6.8 (the branch's `hatch_edges.rs` would convert twice), and `chhbg.shx` stays a guessed upper-case legacy font.
- Quick Plot has one colour choice, under Publish (Original colors, Black and white, Grayscale, By plot style table; locked by the company print profile), and keeps "Pages to print".
- `package.manifest` (view-only): the root drawing (SHA-256 when saved), its xrefs with the ones nested in their files (package path relative to the root drawing's folder, SHA-256, units), fonts, plot style tables and raster images, and issues with a severity (`info`, `warn`, `block`) and the spec's QA id: `XREF_MISSING` (UB003), `XREF_CIRCULAR` (UB004), `PATH_TRAVERSAL` (UB011, the file is not read), `PATH_ABSOLUTE`, `PATH_CASE_MISMATCH`, `XREF_PATH_FALLBACK`, `UNITS_MISMATCH`, `FONT_MISSING`, `PLOT_STYLE_MISSING`, `IMAGE_NOT_EMBEDDED`, `UNDERLAY_UNSUPPORTED`, `ROOT_UNSAVED`… The schema `ubotcad.drawing-package/0.1` is a proposal: it is not sent to the Cloud service until that contract is signed.
- Tests: `crates/engine/tests/package_manifest.rs`, `cmd::package::tests`.
- About names acadrust 0.6.8 "with UbotCAD's fixes" under the MPL-2.0 (it said "used unmodified") and links the source of the version shipped: the web build copies `third_party/acadrust` next to itself (`apps/cadcraft-web/index.html`), served at https://ubotbuild.com/cad/third_party/acadrust/, whose `UBOTCAD-CHANGES.md` lists every changed file. `NOTICE` says so.
- The server side of the Cloud service (`lpcteam/ubotcad-cloud` a08f33b), audited from its code: [docs/ubotcad-cloud-server-audit.md](docs/ubotcad-cloud-server-audit.md).

## Large drawings: block bounds measured once per space

2026-11-09 · Lag videos from the LPC structural team (desktop, large DWGs far from the origin). On a 79,000-entity drawing with 15,000 block references, the first mouse move after opening froze for 14.8 s and Zoom Extents took 6 s: every top-level reference re-expanded its block definition to measure it, for the spatial index (picking, selection, snaps) and for the extents. `cadcraft_doc::BlockBounds` keeps each definition's bounds while a whole space is measured (`entity_bounds_cached`, used by `Drawing::extents` and `spatial::SpatialIndex`). Measured on that drawing: opening 41 s → 14 s, first move 14.8 s → 1 s, Zoom Extents 6 s → 0.9 s. Test: `block_bounds_shared_across_a_space_match_each_reference_measured_alone`.


## UBOT CAD góp ý 09/11: Attach menu, CPU drawing, PDF folder

2026-11-09 · Feedback document `UBOT CAD_20261109.docx` (three items). Desktop 0.10.11 (with the 0.10.10 merge); web 0.10.10 from the same source.

- External References palette: "Attach DWG..." is now an Attach File menu, in AutoCAD's order: Attach DWG..., Attach Image... (IMAGEATTACH with the host's picker, the web's included), and Attach DWF/DGN/PDF/Point Cloud/Coordination Model..., which are listed greyed out because UbotCAD can't show those underlays yet (`xref_controls::attach_menu`). Test: `the_attach_menu_attaches_dwg_or_images_and_greys_out_the_rest`.
- Objects that vanished right after they were drawn while a window selection still showed their grips (model space: a circle; a layout: an MVIEW frame). This was not reproduced here. The grips are drawn by egui and the objects by the GPU canvas pipeline, so the GPU path is the suspect on the reporter's machine. Two changes:
  - Options ▸ System ▸ Hardware acceleration (`hardwareAcceleration`, on by default, kept in the profile) draws the drawing area on the CPU when it is off (`CadApp::apply_renderer`).
  - A GPU error or device loss now also switches the canvas to the CPU for the rest of the session, and the Graphics error notice says so.
  - Test: `hardware_acceleration_and_gpu_faults_choose_the_renderer`.
- Options ▸ Open and Save ▸ PDF and plot file location (`plotFolder`, desktop only, with Browse...): the save dialogs of Plot, Export PDF, Publish and UBPlot publish open in that folder, with the drawing's name suggested (`CadApp::plot_file_name`). Empty keeps the dialog's own choice. The browser downloads instead, so the web has no folder. Tests: `the_pdf_folder_is_checked_kept_and_suggested`, `plot_and_print_open_the_plot_dialog_and_exportpdf_asks_for_a_file`.

## Area and perimeter; Ctrl+1 and Ctrl+8 hide their palettes

2026-11-10 · Requested: area and perimeter as in AutoCAD (AREA was only in Tools > Inquiry, out of sight in the default Tool Sets layout), and Ctrl+1 should hide Properties again; check the other display keys.

- Tool Sets > Drafting has a Utilities group: Area and Distance, then Measure Geometry, Radius, Angle, ID Point, List, Region/Mass Properties and Count.
- AREA's Arc option works (it said "not available yet"): from the last point an arc tangent to the boundary so far, until Line; Undo and Total as for lines. The boundary's area and perimeter follow the arcs exactly (`Polyline::area`/`len`).
- Properties: Area for every polyline (open ones measured as if closed, as AutoCAD), hatches, full ellipses and regions (with Perimeter), Arc length for arcs. With several closed objects selected: Cumulative Area and Cumulative Perimeter.
- Keys: the shortcut handler ran `ui.panel.*` with `{}`, which only ever opens a palette, so Ctrl+1 never hid Properties. Palette keys now act as their Window menu item. Ctrl+8 (shown beside QuickCalc in the menu but never bound) opens and hides QuickCalc. Ctrl+3, Ctrl+9, Ctrl+0 and Ctrl+Shift+H already toggled (now tested by key); F2 toggles the history the same way.
- Tests: `inquiry_keywords::area_arc_continues_the_boundary_with_a_tangent_arc`, `palettes::tests::cumulative_area_adds_closed_objects_only`, `docking_workflows::display_keys_hide_what_they_show_on_a_second_press`, and the duplicate List label in `ws_toolbars` (Tool Sets now has one).

## Layout tabs: several selected; crosshair only on the sheet

2026-11-10 · Requested: select several layouts on the tabs as in AutoCAD, and on a layout show the crosshair and pickbox only over the sheet (the arrow elsewhere).

- Ctrl+click on a layout tab adds it to the selection or takes it out (the current layout stays in); Shift+click selects the layouts from the current one through the clicked one. A plain click clears the selection and switches as before. Selected tabs are shaded.
- The tab menu on a selected tab offers Delete Selected Layouts (`layout.delete {names}`, one undo step, refused when no layout would be left) and Print Selected Layouts... (Quick Plot with those layouts). Every tab menu has Select All Layouts.
- On a layout the crosshair is drawn only over the sheet, or over the active viewport while working inside one (MSPACE); elsewhere the system arrow shows and no Dynamic Input tooltip. Picking and the command line work as before.
- Tests: `chrome::tests::ctrl_and_shift_click_select_several_layout_tabs`, `cmd::layout::tests` (several names deleted and undone together).

## Slow machines: graphics backend probe (desktop 0.10.12)

2026-11-10 · Reported: on some machines (Ryzen 5 2600, GeForce GT 730) UbotCAD lagged from the moment it opened, while other machines were fine. The Windows build ran on DirectX 12 only. On a card with no DirectX 12 driver (GT 730 Fermi, Intel HD before Haswell, or no vendor driver installed), wgpu fell back to Microsoft's software rasterizer (WARP). Measured here with WARP forced (`CADCRAFT_SOFTWARE_RENDERER=1`): every frame of the empty window took ~170 ms (17 ms on the card), and ~1.3 s with a 1.4-million-primitive drawing.

- Before the window opens, `graphics::probe_backends` tries DirectX 12, then Vulkan, then OpenGL, and uses the first that reaches a graphics card. OpenGL, which can crash AMD's driver, is only created when the other two found none. `WGPU_BACKEND` still overrides it. All three draw the large test drawing on the card here (move round trip: DX12 33 ms, Vulkan 11 ms, OpenGL 33 ms).
- The log records each probe and the adapter in use (name, backend, vendor/device, driver); About shows "Graphics: <adapter> (<backend>)", and `ui.inspect` reports `adapter`, `frames` and `repaintCauses`. With only the software rasterizer left, the status line asks for the graphics card driver to be updated.
- Hardware acceleration off draws the canvas on the CPU, which is much slower on large drawings (about 1 s a frame on the test drawing). The option's tooltip says so, and About says when it is off.
- Tests: `graphics::tests::the_first_backend_with_a_graphics_card_is_chosen`.

## UBOT CAD góp ý 10/11: text in mirrored blocks, linetype shapes, fonts, embedded spreadsheets, UCSICON

2026-11-10 · From "UBOT CAD - Góp ý_20261110.2" (font pack, lost linetype symbols, embedded spreadsheet, LISP, block attributes, MIRRTEXT, selection, layout of the window).

- Upside-down attributes (the rebar tags "1 Ø8A200"): DWG/DXF reading ignored TEXT/ATTRIB generation flags (group 71, backwards / upside down). A tag mirrored in AutoCAD keeps its attribute at 180° with both flags set, which reads normally there and drew upside down here. Backwards text now turns into the same footprint read left to right; upside down is backwards turned half round. ATTRIB/ATTDEF vertical justification is read from group 74; group 73 there is the field length (always 0, so every attribute read as baseline).
- Embedded spreadsheets (OLE2FRAME, e.g. a drawing list pasted from Excel) show their table: cell fills, borders, and text in its font, on a white page in the object's frame, as AutoCAD shows them. They used to show an empty frame. The picture is the metafile the object keeps of itself (the `\x02OlePres000` stream of the compound file in the 310 groups: an EMF, or an EMF split in "WMFC" comments of a WMF). Each text spans the width the program laid it out with, so it stays in its cell whatever font draws it. The data is read within limits (size, records, chain lengths); broken data shows the frame. Objects that are bitmaps (Picture (Device Independent Bitmap)) still show the frame. The embedded workbook is not editable.
- Attribute reading keeps group 71 after `AcDbAttribute…` as the attribute's kind (multiline), not generation flags.
- MIRROR keeps text and block attributes reading left to right in the mirrored footprint, as AutoCAD draws with MIRRTEXT 0. Mirrored about a vertical line, left-justified text now ends where it began (its justification swaps ends) instead of overlapping what it labelled. Mirrored about a horizontal line, the baseline moves by the text height. Attributes of a mirrored block used to turn 180°.
- MIRRTEXT is a typed variable (`Enter new value for MIRRTEXT <0>`). UbotCAD draws no backwards text, so 1 is refused rather than ignored.
- UCSICON (typed: ON, OFF, Noorigin, ORigin): hides the UCS icon or puts it at the UCS origin (when the whole icon fits on screen, else in the corner). Kept with the drawing. The icon's menu offers UCS Icon at Origin / in Corner, and View > UCS Icon and Hide UCS Icon set the same value.
- Complex linetypes: shape elements (LTYPESHP.SHX circles, boxes, zigzags…) are drawn from the SHX shape file the user adds in Tools > Fonts, scaled by the element and linetype scale; they used to be left out. When a drawing opens, the status line names the shape files it lacks.
- Fonts: the desktop takes a whole office font folder (up to 4096 files and 512 MB; it was 64 files and 128 MB, so the 1,600-file LPC pack was refused). Add font folder reports once ("Added N fonts…; M could not be added (…)") instead of a note per file. SHX bigfonts are still not read.
- Properties: a block reference with attributes has an Attributes group with each tag's value, editable (ATTEDIT).
- Drafting Settings > Object Snap has Select All and Clear All.
- Command Aliases: the window can be resized and the list grows with it. The user's own aliases (added or changed) come first; "Group by command" puts every alias of a command together (CO and CP → COPY).
- Window: right-clicking an auto-hidden palette's edge tab offers Dock and Close; Close removes the palette and the strip, its command or key opens it again. Ctrl+1 on an auto-hidden Properties closes it with its strip. The ribbon has a minimize button at the end of its tabs (tabs only ↔ full ribbon), as AutoCAD's.
- Crossing selection hits a dimension or multileader on its lines, arrows and text, not on its bounding box, which reached past the geometry and took neighbouring dimensions of a chain.
- APPLOAD lists AutoCAD application files (LSP, VLX, FAS, DVB, ARX, DLL) and says why each kind other than LSP does not load. NETLOAD, VBALOAD and ARX say the same instead of being unknown. The LPC LISPs TUB.lsp and TKTHEP.lsp only call `-VBARUN`; their macros are already built in (VBARUN).
- Installer: the drives' free space opens from a "Disk space…" button in a dialog wide enough to read it (MSI dialogs cannot be resized; the list was cut off).
- Tests: `doc tests::mirrored_text_and_attributes_read_left_to_right_in_the_mirrored_footprint`, `io tests::text_generation_flags_draw_readable_in_the_same_footprint`, `io tests::attribute_vertical_justification_is_group_74_not_the_field_length`, `linetype_text::tests::shapes_are_drawn_from_the_added_shape_file`, `engine tests/ucsicon_mirrtext.rs`, `doc ole::tests::an_embedded_sheet_draws_its_metafile_in_the_frame_on_a_white_page`, `doc ole::tests::broken_ole_data_shows_only_the_frame`.

### DIMLINEAR select object (2026-11-11)

From a Zalo note with a video ("DLI-enter-enter thì chỉ cần chọn thanh là tự đim kích thước").

- DIMLINEAR / DIMALIGNED, Enter at the first prompt, then a pick: a polyline is dimensioned along the side picked, as AutoCAD does. It always took the polyline's first side, so picking a beam or column drawn as a polyline gave the wrong length. The JSON form takes `pick` beside `object` for the same choice.
- Tests: `engine tests/dimlinear_select_object.rs`.

### Program file UbotCAD.exe (2026-11-11, 0.10.17)

- The installed and portable program is `UbotCAD.exe` (it was `cadcraft.exe`): the MSI, App Paths, Open with, the desktop shortcut and the portable zip use the new name, and the version resource's OriginalFilename says so. Cargo still builds `cadcraft.exe`; `package.ps1` renames it. The program's component has a new GUID.
- The in-app updater looks for `UbotCAD.exe` in the recorded install folder (`self_update::APP_EXE`).
- Updating from 0.10.16 or older through the app: the old version installs the update but reopens the program by its old name, which is gone, so open UbotCAD from its shortcut once. A taskbar pin of `cadcraft.exe` has to be pinned again.

### UBOT CAD góp ý 11/11 (2026-11-11)

From `UBOT CAD - Góp ý_20261111.1.docx` and `Ubot cad -Góp ý -Minh_20261111.1.docx`, the items still marked open (cyan). Report: `docs/ubotcad-gop-y-20261111.md`.

- Hatch dialog: after a pick the hatch shows under the dialog with its pattern, scale and angle before OK (`cadcraft_engine::hatch_dialog_preview`); OK keeps the pattern, scale and angle as HPNAME/HPSCALE/HPANG (HATCH/GRADIENT `remember`), so the next hatch opens with them.
- Text Style: New copies the selected style (`style` `copyFrom`; table and multileader styles copy the fields shown); Delete (not Standard, the current style or one in use, the reason shown in the dialog); the font list takes typing at once and lists names starting with what was typed first. Fonts: the Used by column shows three styles and "+N" (all on hover), so the dialog fits the screen.
- Window ▸ Layers Palette hides and shows Layers as Ctrl+1 does Properties, closing an auto-hide strip with it; an auto-hidden palette's overlay has a Close button beside Pin.
- Plot Style Manager ▸ Import takes several .ctb/.stb files at once (`Services::pick_open_many`; the web file input allows several).
- Properties: Linetype menus draw each linetype's dashes beside its name; Lineweight menus draw each weight's thickness, and picking one with lineweights hidden turns LWDISPLAY on and says so.
- Desktop: Ctrl+V with a picture on the clipboard (a screenshot, an image copied from a browser or an office document) starts IMAGEATTACH with it as PNG (`apps/cadcraft/src/paste_image.rs`).
- Tables: cell text wraps at the cell's width inside its margins, as AutoCAD's does; header text no longer runs over the next cells. The width is written with the table block's MTEXT.
- A missing TrueType font is drawn with an installed face of the same look: narrow (VHARIALN, .VnArial NarrowH) with Arial Narrow or Liberation Sans Narrow, Times-like (.VnTime) with Times New Roman or Liberation Serif, else Arial as before, so MTEXT doesn't wrap where the drawing's didn't.
- Tables in R2007-and-older DWG: formula and field cells show their values (an LPC steel schedule had lost its numbering and every weight column). acadrust kept a legacy text cell's FIELD handle only as `value_handle`, so the DXF bridge wrote no `344`; the reader now makes it the cell's field, and the DWG writer writes a field cell's handle (`third_party/acadrust/UBOTCAD-CHANGES.md`, test `crates/dwg/tests/table_field_cells.rs`).
- Complex linetypes: shapes from AutoCAD's `ltypeshp.shx` (130 track tie, 131 zigzag tooth, 132 box, 133 circle, 134 batting loop) are drawn from our own outlines, sized from AutoCAD plots, when that file wasn't added, so FENCELINE1/2, TRACKS, ZIGZAG and BATTING no longer lose their symbols (`render linetype_text::standard_shape`). LTYPE element rotation (`50`) is read and written in degrees, as AutoCAD and the DWG bridge write it; ZIGZAG's and BATTING's turned elements (`r=180`) had been turned 180 radians.
- Not done: DWF/DGN/PDF/point cloud underlays (new readers; DGN V8 and point clouds have no public specification); lines missing after import need the drawing (`nHAP.dwg`).
- Tests: `engine tests/hatch_dialog_helpers.rs` (2 new), `engine tests/text_style_copy.rs`, `engine tests/table_styles.rs`, `fonts substitution::tests::missing_fonts_are_matched_by_look`, `ui-egui hatchdlg::tests::the_picks_show_filled_under_the_dialog_and_ok_keeps_the_scale`, `managers::style_manager_tests`, `fontmgr::tests::a_long_used_by_list_is_cut_to_three_names`, `cadcraft paste_image::tests`.

### Update window (2026-11-13)

Users found the in-app update "primitive": after Update, Windows Installer's own grey box appeared.

- The copy that finishes an update shows UbotCAD's own window instead (`apps/cadcraft/src/update_window.rs`, ported from UbotBIM): closing UbotCAD, checking the package, waiting for Windows' permission, installing with a percentage read from the installer's log (`update_progress.rs`), done; after a failure the reason in Vietnamese with Thử lại / Mở lại UbotCAD. Windows Installer runs without a window of its own (`/qn`), started elevated through `crates/elevate` (`ubot-elevate`, the one crate allowed `unsafe`), so the permission prompt names Windows Installer.
- The handover carries the release's SHA-256: the copy checks the MSI again and holds it open while Windows Installer runs. UbotCAD still reopens with `--updated` / `--update-failed <code>`.
- The window draws with the software renderer (WARP); when no window can open, the update runs behind `msiexec /passive` as before. See `docs/desktop-updates.md`.
- Tests: `cadcraft self_update::tests` (handover arguments, checksum, exit codes, 1620 retry, log reader), `cadcraft update_progress::tests`, `ubot-elevate tests`.

### Uninstall window (2026-11-14, 0.10.26)

Settings ▸ Apps ▸ Uninstall showed Windows Installer's grey "Are you sure…" box and progress bar.

- The MSI hides Windows Installer's entry (`ARPSYSTEMCOMPONENT=1`) and writes UbotCAD's own under `HKLM\…\Uninstall\UbotCAD` (`packaging/windows/cadcraft.wxs`, `UninstallEntry`): its Uninstall runs `"UbotCAD.exe" --uninstall [ProductCode]`; `QuietUninstallString` keeps `msiexec /x … /qn` for scripts. Upgrades are unchanged.
- `--uninstall {GUID}` copies the program to a fresh `%TEMP%\ubotcad-uninstall-…` folder and starts the copy with `--uninstall-run {GUID}`, which shows UbotCAD's uninstall window (`apps/cadcraft/src/uninstall.rs`, `uninstall_window.rs`, drawn with the update window's pieces): confirm, Windows' permission, progress read from the `msiexec /x /qn` log with uninstall steps, done (restart note for 3010/1641) or the reason with Thử lại / Đóng. A malformed product code, or one Windows lists under another name, is refused. When no window can open, `msiexec /x` runs with its own interface.
- `run_elevated` became `self_update::run_msiexec_elevated` (any msiexec parameters and landmark set); the log parser also reads `Executing op: ActionStart(Name=…)` and `Action ended` marks.
- Tests: `cadcraft uninstall::tests` (product code, arguments, msiexec parameters, exit codes, messages, copy folder, cleanup command), `cadcraft update_progress::tests` (uninstall steps and landmarks, hostile log lines), `cadcraft uninstall_window::tests` (each page laid out and clicked with egui_kittest; `UBOTCAD_UNINSTALL_SHOTS=<dir>` with `--test-threads=1` saves PNGs).

### Feedback of 2026-11-16 (0.10.27)

From `tài liệu cập nhật ubotcad lỗi 16-11` (14 items, videos 1, 3, 7, 8, 13, 14).

- Excel cells copied with Ctrl+C paste with Ctrl+V as a TABLE (`engine cmd/clipboard/sheet.rs`): the tab-separated text gives the cells, Excel's HTML (CF_HTML on the desktop through arboard, `text/html` on the web) their merged cells and column widths; the picture Excel puts beside them is no longer pasted instead.
- Properties: Justify for TEXT and MTEXT keeps the text where it is (`cmd/props/justify.rs`); a polyline's Geometry has Current vertex with its segment's start and end widths.
- Plot styles install once for every drawing: Import (several .ctb/.stb at once) copies them to `<settings>/Plot Styles`, a process-wide library (`cadcraft_doc::set_plot_style_library`, `engine plot_style_library`) that every drawing lists after its own tables; the Plot Style Manager opens and reloads the folder and deletes an installed table; STYLESMANAGER has `install` and the `library` action.
- Opening a drawing that is already open switches to its tab; the desktop runs one UbotCAD: a second start hands its files to the running one over a loopback port with a per-run key (`apps/cadcraft/src/single_instance.rs`, `<settings>/instance`) and exits.
- Fonts: the dialog fits the screen and scrolls, lists the fonts added with a filter, and opens and reloads `<settings>/fonts`, so fonts copied there count for every drawing.
- FIELD shows a block attribute (`FieldNode::Attrib` with a format) in a letter case (`%tc`: upper, lower, first capital, title); the Field dialog (`ui-egui fielddlg.rs`: object, property, format and preview) opens from Insert ▸ Field..., and from the text editor's context menu or Ctrl+F, where the field goes in at the caret and stays live (`field` `template`). The command line offers the attribute tags and the cases as keywords.
- The text editor edits TCVN3 text of `.Vn*` styles as Unicode Vietnamese and writes it back in TCVN3 (`LegacyVi::editable_tcvn3`); its toolbar no longer shows empty boxes for glyphs the interface font lacks.
- Not done: DGN/PDF/point cloud references; VLX/FAS and .NET LISP applications.
- Tests: `engine tests/clipboard_sheet.rs`, `props_justify_vertex.rs`, `plot_style_library.rs`, `fields.rs` (2 new), `doc field::tests::text_case_formats`, `fonts legacy_vi::tests::tcvn3_round_trips_through_the_editor`, `ui-egui opening::tests` (2 new), `cadcraft single_instance::tests`.

### Feedback of 2026-11-17: plot styles and fonts installed once, as AutoCAD's folders

The 16/11 items 3 (plot styles) and 13 (fonts) were still not met in 0.10.27: the folders sat hidden in `%APPDATA%\UbotCAD`, the tables a user already keeps for AutoCAD had to be imported again one by one, and nothing was read until Reload.

- Plot styles (`engine plot_style_library`): several folders, read in order (a table of an earlier folder wins its name): `Plot Styles` next to UbotCAD.exe, `<settings>/Plot Styles`, and the user's AutoCAD folders `%APPDATA%\Autodesk\AutoCAD*\R*\<lang>\Plotters\Plot Styles` (`autocad_folders`; the user's own tables, nothing of the AutoCAD program is read). Import installs into the first folder that can be written; Delete refuses a table of a folder UbotCAD only reads. `reload_if_changed` reads the folders again when a table file was added, changed or removed; the app calls it when its window comes back to the front and when the Plot Style Manager opens, which also shows the other folders read. STYLESMANAGER `library` reports `folders`.
- Fonts (`ui-egui fontfolders.rs`): `Fonts` next to UbotCAD.exe, `<settings>/fonts` and folders the user adds once (Add font folder… on the desktop now remembers the folder in `<settings>/font-folders.txt` instead of copying its files) are read at start and again when the window comes back to the front, only the files added or changed since. Tools ▸ Fonts lists the folders with Open folder / Stop reading, and offers AutoCAD's `Program Files\Autodesk\AutoCAD*\Fonts` folders with one click (read only when the user chooses).
- The MSI makes `Fonts` and `Plot Styles` in the install folder, which BUILTIN\Users may modify (`PermissionEx` SDDL), so files are copied in without elevation, as into AutoCAD's folders.
- Tests: `engine tests/plot_style_library.rs` (several folders, AutoCAD folder detection, reload when changed, read-only delete refused), `ui-egui fontfolders::tests`.
- New drawings are metric: the startup drawing and `new` without parameters use millimetres (`MEASUREMENT` 1, `INSUNITS` 4, dim style ISO-25). `new {metric:false}` and the start-tab item "New (inch)" (replacing "New (metric)") give an imperial drawing; a set `QNEWTEMPLATE` still wins. Tests: `engine tests/new_drawing_units.rs`, `template::tests`.
- Unreleased (pi-core drafting): the `dims` op of `arch.apply` takes `text_height` (drawing units, default 250), and the dimensions from `dims` and from a grid with `dims: true` carry a per-dimension scale of `text_height` over the current dimension style's text height (2.5 when that is not a positive number), so their text is readable in a drawing in millimetres. Tests: `engine tests/arch_apply.rs`.
- Unreleased (pi-core drafting): a `room` `boundary` of two points is the axis-aligned rectangle with those opposite corners (counter-clockwise from the minimum corner); two points that share an x or a y are refused. Three or more points work as before. Tests: `engine tests/arch_apply.rs`.
- Unreleased (pi-core drafting): `drawing.check` gains two warnings, `WALL_END_FREE` (the free end of an open wall touches no other wall, line or polyline within its thickness and has no wall ahead for `WALL_GAP`) and `WALL_ANGLE` (a wall of at least 1,000 mm runs more than 2 degrees off the angle most wall length runs at, modulo 90 degrees); `rules` accepts both and `arch.apply` reports them for its batch. Tests: `engine tests/drawing_check.rs`.
- Unreleased (pi-core drafting): `ui.render` in the app (the `render` tool over the control port and from pi-core) no longer rasterizes on the UI thread: the request takes the tab's drawing as it is (`control::RenderJob`, a shared copy, so later edits do not change it) and a worker thread builds, rasterizes, writes `path` and replies, so the window stays responsive while a large drawing renders. Refusals and checks still answer at once. Tests: `ui-egui control::tests`, `cadcraft picore::runner::tests`.
- Unreleased (pi-core drafting): the assistant panel's drawing row says "AI vừa vẽ ở {tab}" once the agent's turn has ended and only the last turn's highlight remains, and keeps "AI đang vẽ ở {tab}" while a tab holds an open AI group. Tests: `ui-egui assistant::panel::tests`.
- Unreleased (pi-core drafting): the status bar says "AI (pi-core) đang vẽ trong ..." only after a pi-core request that edits the drawing; a read (`inspect_drawing`, `query_entities`, `find_text`, `render`, an `execute` of a command that records no undo step) leaves it as it is. Tests: `cadcraft picore::runner::tests`.
- Unreleased (pi-core drafting): every drawing carries a drawing key and a registry of the regions pi-core's assistant drew in (`Drawing::agent`, `cadcraft_doc::AgentData`), saved in DXF and DWG as the `CADCRAFT_AGENT` XRECORD (JSON in strings of at most 250 bytes; a damaged record reads as empty and never fails the file). A new drawing or a file without a key gets one (32 lowercase hex, `cadcraft_engine::new_agent_key`) without becoming dirty; opening, undo, save and SAVEAS keep it, and `DocState::agent_key_saved` says whether it is in the file yet. Tests: `io tests/agent_data.rs`, `engine tests/agent_key.rs`.
- Unreleased (pi-core drafting): `arch.apply` takes `region: {name, label?, origin, size}`, the named part of the drawing the batch draws in. It is kept in the drawing's region registry (`Drawing::agent`, replaced by name, new names at the end, undone with the batch) and set as `region` on the `PICORE_ARCH` tag of every object the batch's non-raw ops drew. Every object a grid, `dims` or `text` op draws is now tagged too: kind `grid` (bubbles, labels and the grid's dimensions take the grid's id, without `axis`), `dims` or `text`, with the first free id `g<n>`, `d<n>` or `t<n>` echoed in the op's result; dimensions are no longer tagged `dim`, and `drawing.check` judges every dimension that carries an arch tag. `cadcraft_engine::agent_summary` counts the tagged entities and names the first 20 regions. Raw ops stay untagged; wall fills keep their `wall_fill` tag without id or region. Tests: `engine tests/arch_apply.rs`, `tests/drawing_check.rs`.
- Unreleased (pi-core drafting): `drawing.profile` gains an `agent` section, what pi-core's assistant drew: `{key, regions: [{name, label?, origin, size, objects: {kind: n}}], objects: {kind: n}, outsideRegions?: {kind: n}, droppedRegions?: n}`. Objects are counted once per distinct tag kind and id (a wall of four segments is one `wall`; wall fills, which have no id, are not counted), per region by the tag's `region`, and under `outsideRegions` when the tag names no region in the registry; kinds with no object are left out. At most 50 regions are listed, the rest counted in `droppedRegions`. A drawing the assistant never drew in shows only `{"key": …}`, and one with no key, no region and no tagged object has no `agent`. The section is part of the profile's 20,000-byte budget: the other lists shrink to leave it room. Tests: `engine tests/drawing_profile.rs`.
- Unreleased (pi-core drafting): device protocol 4, one pi-core connection per window. The hello names the window (`window`, 32 lowercase hex from `getrandom`, one per process and the same on every reconnect), so pi-core keeps each UbotCAD window online in parallel and replaces only a socket of the same window. `state` adds `active` (the window has the OS focus) and, in `view`, `drawing: {key, saved, pathHash?}` (the drawing key, whether it is in the file yet, and the first 32 hex of the SHA-256 of the file's absolute path with forward slashes, lowercased on Windows; the path itself is never sent) and `ai: {objects, regions}` (from `agent_summary`, at most 20 region names of at most 40 characters, left out when the drawing has no AI object and no region; counted once per tab and revision). A `state` goes out when any of these change. `list_drawings` rows add `key`. A pi-core that refuses the protocol-4 hello gets protocol-3 frames, as before. Tests: `cadcraft picore::protocol::tests`, `picore::socket::tests`, `picore::drawing_ref::tests`, `picore::runner::tests`.
- Unreleased (pi-core drafting): a command the user starts while pi-core's assistant draws closes the assistant's undo group only when it records undo steps or takes them back (an undoable command, U/UNDO/REDO/MREDO, a LISP command or an unknown name), the rule `execute` already used. ZOOM, PAN, DIST, LIST, ID and the other view and inquiry commands no longer split an AI turn, so one undo still takes the whole turn back. Tests: `engine tests/ai_undo_group.rs` (4 new).
- Unreleased (pi-core drafting): `drawing.query` list rows of objects `arch.apply` drew carry their tag, `tag: {kind, id, name?, region?}` (`name` for rooms; wall fills, which have no id, show only `kind`); rows of other objects have no `tag`. The filter `tag: {kind?, id?, region?}` keeps the objects whose tag has every given value; any other field is refused. The engine's `cmd::arch::names` lists the tagged grid axes (one per label and direction, from the axis lines' `axis`, `dir` and `at`) and rooms (one per id, still inside their tagged boundary) for the commands that name places in a drawing. Tests: `engine tests/drawing_query_tags.rs`, `cmd::arch::names::tests`.
- Unreleased (pi-core drafting): the read-only command `drawing.locate` names what `arch.apply` drew near a place, by the names a user and pi-core speak of it. Given one of `point: [x, y]`, `window: [[x, y], [x, y]]` or `handles: [hex]` (the box round those objects), it returns `{rooms: [{id, name, area}], walls: [{id, distance}], grids: [{label, axis, at, offset}], objects?}`, numbers to three decimals. At a point: the rooms whose tagged boundary holds it, the walls whose nearest face line is within 2000 drawing units (nearest first, with that distance), and for each direction the nearest grid axis within 5000 (`offset` = point − `at`). Over a window or a selection: the rooms whose boundary meets it, the walls with a face line in it (distance 0) and up to two crossing axes each way, nearest the centre first; a window also counts the model-space objects whose box meets it (`objects`). At most 5 rooms, 5 walls and 4 axes. Tests: `engine tests/drawing_locate.rs`.
- Unreleased (pi-core drafting): the engine's `cmd::markup_of(doc, handle)` reads a revision cloud the user drew as a redline, for the pointing payload pi-core receives: a closed model-space polyline of 4 or more vertices whose every segment is an arc with |bulge| ≥ 0.2 (what REVCLOUD draws) gives `Markup {handle, bbox, note}`. The note is the TEXT, MTEXT (formatting removed) and multileader texts whose insertion point lies in the cloud's box grown by half its width and half its height on each side, nearest the box centre first, joined with " | " and cut to 300 characters; no text gives an empty note. Any other object gives nothing. It is a function only, not a command. Tests: `engine tests/markup.rs`.
- Unreleased (pi-core drafting): the engine records one AI turn on a tab and can take it back. `ai_turn::TurnLedger` is built from each edit of the turn (`record(before, after)`): the objects it created, each pre-existing object as it was before the turn first changed or erased it, the turn's latest version of each, the layers it added, whether someone changed the tab between two of its edits, and whether it changed anything outside model space beyond added layer, linetype, text style, dimension style and block records. `Session::ai_turn_discard(uid, &ledger)` undoes the turn's own undo steps when nothing came after or between them (Redo brings it back); otherwise it records one undo step "Discard AI Turn" that erases what the turn created, puts back each object it changed or erased under its own handle and removes the layers it added that nothing uses, reporting `partial` when changes outside model space stay. It is refused while a command or LISP routine runs on the tab, while the Block Editor is open on it, or while an AI turn holds the tab's undo group. The command `ai.discard` discards the turn the host gives it (`ai_turn::with_turn`) and is refused to pi-core.
- Unreleased (pi-core drafting): the user can point the AI at places in the drawing. The "Trợ lý AI" panel has two buttons above the input, "Chỉ điểm" and "Chỉ vùng", which run the new command `aipick` (typed: Point or Region, then the picks, Enter or Esc ends; JSON `{mode: "point", points}` or `{mode: "region", windows}`). It changes nothing in the drawing, records no undo step, leaves an AI turn's undo group open, works in model space only ("Chuyển sang Model để chỉ cho AI" in a layout, where the buttons are disabled) and is refused to pi-core. Each pick is kept in the session (`Session::ai_picks`, `take_ai_picks`) and the panel turns it into a chip "Điểm n" or "Vùng n" (at most 10 of each), drawn on the canvas as numbered pins and dashed boxes in the new theme colour `ai_pointing` (cyan) on the tab they were picked on. The selection of the drawing in view shows as the chip "Đã chọn n đối tượng"; × removes a chip, and the selection chip comes back when the selection changes. Switching to another drawing drops the point and region chips with the notice "Đã bỏ các chỉ trỏ của bản vẽ trước". Tests: `engine tests/aipick.rs`, `ui-egui assistant::panel::tests`, `theme` `ai_pointing_contrasts_with_the_canvas`.
- Unreleased (pi-core drafting): each AI turn the app runs is kept until the user keeps or discards it (`CadApp::ai_turns`, replacing the single highlight that went at the user's first action). A turn belongs to a tab and to the chat the user talks to: the request's `turn` on protocol 4, so the delegates of one chat share one turn and one undo group, else the request's own session. Every edit of the turn is recorded in its `TurnLedger`; `turn_end` ends the chat's open turns with its status (completed, aborted or error; completed when absent), and a turn whose `turn_end` never came ends 300 s after its last edit, with its undo group. The user's own work no longer clears anything; only closing the tab drops its turns. The next turn of the same chat on the same tab keeps the ended one, and at most 8 turns are kept (the oldest is kept implicitly). Keep (`ai_turn_keep`) clears a turn; Discard (`ai_turn_discard`) takes it back through `Session::ai_turn_discard` and, for a turn named by `req.turn`, queues the `discarded` notice for pi-core. The canvas highlights what every turn on the tab in view added or changed, and draws what it erased dashed. Tests: `cadcraft picore::runner::tests`.
- Unreleased (pi-core drafting): the "Trợ lý AI" panel shows a review card for each AI turn under the conversation, in place of the "AI vừa vẽ ở" row. The title says where and how the turn stands ("AI đang vẽ ở {tab}…", "AI đã vẽ ở {tab}", "Đã dừng. AI đã vẽ ở {tab} trước khi dừng." with the hint "Bấm Bỏ để hoàn tác cả lượt, hoặc Ctrl+Z.", "Lượt AI gặp lỗi. AI đã vẽ ở {tab}.", or "AI đánh dấu ở {tab}" for a turn that only marked); a line counts what it added, changed and erased, and one row per kind (Tường, Cửa, Phòng, Trục, Kích thước, Chữ, Khác, from the object's `arch.apply` tag, else its type) expands into its objects, each going to the tab and zooming to it on a click. "Xem" goes to the turn's tab and zooms to the turn; "Tô sáng" hides or shows its highlight. Once the turn has ended, "Giữ" closes the card and "Bỏ" goes to the turn's tab and discards it, after a confirmation when objects of the turn were changed since; it is refused while a command runs ("Kết thúc lệnh đang chạy rồi bấm Bỏ.") or another AI turn draws on the tab, and says how many changes it took back (and when changes outside model space stay). With the panel hidden, the status bar shows "AI: chờ Giữ/Bỏ" while an ended turn waits; a click opens the panel. The engine exports `cmd::tag_ref` for the card. Tests: `ui-egui assistant::panel::tests`, `assistant::review::tests`.
