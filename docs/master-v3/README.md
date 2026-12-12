# UbotCAD Master V3 — first P0 slice

Spec: `UbotCAD_MASTER_V3_20261210.md` (10/12/2026) and the expert review "Phản biện chuyên gia
UbotCAD Master V3" (GO with conditions). The review's first P0 slice is the five faults the
engineers reported, plus the installer. This branch (`ubotcad/master-v3-p0`) covers the four that
could be traced in code. The zoom lag on the Dell G3 (M2) is BLOCKED until there is a trace from
that machine.

| Fault | Status | Where | Tests |
|---|---|---|---|
| OPEN does nothing | fixed, not yet checked on the Dell | `apps/cadcraft/src/main.rs` `owned_dialog` (1bda9222, from `ubotcad/v06-pdf-import`) | V3-FI-01/02 by hand |
| MIRROR `Y` + Space does not confirm | fixed | `engine/src/prompt.rs` `Prompt::is_choice`/`takes_spaces`, `engine/src/lib.rs` `cmdline`, `ui-egui/src/cmdline.rs` | `engine/tests/space_is_enter.rs` `a_space_confirms_mirrors_yes_no`, `name_prompts_keep_their_spaces`; `ui-egui/tests/ime_guard.rs` `space_confirms_mirror_yes` |
| APPLOAD loaded before, not now | fixed, not yet checked on the Dell | `ui-egui/src/appload.rs` `review_prompt`, review queue in `lib.rs` `load_lisp` | V3-FI-09/11 by hand; the Space rule above |
| CUILOAD unknown | partial (subset below) | `engine/src/cmd/cui.rs`, `ui-egui/src/cui.rs`, `menus.rs` | `engine/src/cmd/cui_tests.rs`, `ui-egui/src/cui.rs` tests |
| Zoom/pan lag on Dell G3 | BLOCKED (no trace) | diagnostic only: `ui-egui/src/gpu.rs` `faster_card_unused` | `gpu.rs` `an_unused_discrete_card_is_named` |

Root causes and reproductions: `defects.csv`.

## Space, Enter and Esc

One rule in the engine (`Prompt::takes_spaces`) is used by the command line, typed lines and the
input method:

| Context | Space | Enter | Esc |
|---|---|---|---|
| No command running | repeats the last command | repeats the last command | clears the selection |
| Point, number or selection prompt | confirms | confirms | cancels |
| Choice (`[Yes/No]`, option list: keywords without `?`) | confirms the typed keyword or the default | confirms | cancels |
| Free text (TEXT contents, file and object names, prompts that offer `?`) | types a space | confirms | cancels |
| MTEXT editor | types a space | new line | leaves the editor |
| Dialog | follows the focused control | confirms | closes or cancels |

At a choice prompt the input method (Telex/VNI) stays off, so `No` is not rewritten as marks.

## CUILOAD subset (published limits)

Read: `.cuix` (ZIP) and the older single-XML `.cui`. Menu bar menus (`POP1`…`POP499`) with their
submenus, tool bars (shown as *Toolbars ▸ name* under the file's first menu), keyboard shortcuts
(listed in the report, never assigned over UbotCAD's own). Macros that run: one command
(`^C^CTKT`) or a typed line (`^C^C_LINE;0,0;10,0;;`), after Esc.

Not run, and listed in the load report and greyed in the menu: macros with AutoLISP (`^P(…)`),
DIESEL (`$M=`), pauses (`\`), other control codes, a flyout inside a flyout or naming a tool
bar of another file. Not read yet: quick access tool bar, workspaces, ribbon combo boxes and
galleries, the images of a .cui (kept beside it, not inside), double-click actions, `LSPFiles.cui` (load LISP with APPLOAD,
where it is reviewed). Tool bars are drawn as window tool bars (see the third slice).

Safety: read in memory (nothing is extracted, so part names cannot escape a folder). Each part is
capped at 8 MB before and while it is inflated. DOCTYPE/ENTITY is refused (no XXE, no entity
expansion). XML depth is capped at 128, and a file holds at most 20 000 menu items and 32 loaded
groups. Loading runs no macro.

## Second slice (branch `ubotcad/master-v3-p0b`)

Work that needs no Dell: evidence for the zoom lag, the input cases the review added, the CUILOAD
shortcut preview, crash reports and the command inventory.

| Test | What landed | Where | Tests |
|---|---|---|---|
| V3-PF-01/07/17 | PERFRECORD (Help ▸ Record Performance): frame intervals, UbotCAD's own time per frame, input events and the graphics card, for 60 s (or `{"seconds": n}`, at most 600) or until typed again. Echoes median/P95 while working and stalls over 250 ms; writes `perfrecord-*.csv` under `<settings>/reports/` (no drawing name, path or content) and shows it in Explorer. About lists every graphics card and its type. | `ui-egui/src/perfrec.rs`, `dialogs.rs` `about`, `lib.rs` `set_wgpu` | `perfrec` unit tests |
| V3-IN-09 | A command name or keyword rewritten by Unikey/EVKey (Telex `MỈROR`/`MIRỎ` for MIRROR, `Yé` for Yes, `ĐEDIT`, `ƯBLOCK`; VNI digits) is read back when exactly one name fits; several fits are listed, none is guessed. Free-text prompts are never touched. | `engine/src/telex.rs`, `ui-egui/src/lib.rs` `vietnamese_typing` | `telex` unit tests; `ui-egui/tests/master_v3_input.rs` |
| V3-IN-10 | Ctrl+V while typing at the command line or answering a prompt types there: one line joins what is typed; several run one a frame as if typed (an empty line is Enter), at most 2 001; Esc stops the rest and says how many did not run. With nothing typed and no prompt, Ctrl+V still pastes into the drawing. | `ui-egui/src/cmdline.rs` `paste`, `clipboard.rs` | `master_v3_input.rs` |
| V3-CU-02/03/06 | A loaded file's keyboard shortcuts open a preview (Tools ▸ Customize ▸ Customization Shortcuts...): free keys start ticked, a key a command uses says which and starts unticked, keys UbotCAD keeps and macros that do not run cannot be ticked. Ticked keys go into the user's workspace profile (kept across updates). After CUIUNLOAD, or a start without the file, the key says the file is not loaded instead of running a macro. | `ui-egui/src/cui.rs` `key_rows`, `apply_shortcuts`, `keys_dialog`; `menus.rs` `shortcuts` | `cui` unit test `shortcuts_are_previewed_with_their_conflicts` |
| V3-OB-01 | A panic writes `crash-*.txt` under `<settings>/reports/` (message, place, stack, version; the home folder written as `%USERPROFILE%`; at most 5 a run, 10 kept). The next start after a run that did not end normally says where the report is; nothing is sent. The installer asks Windows Error Reporting to keep up to 5 small dumps of UbotCAD.exe in `%LOCALAPPDATA%\CrashDumps` for native (driver) crashes. | `apps/cadcraft/src/crash_report.rs`, `packaging/windows/cadcraft.wxs` | `crash_report` unit tests |
| WP0 | `command-inventory.csv`: every engine command with menu, aliases, input form, undo, Desktop/Web status, risk, stub or implemented, and how many test files name it. Regenerate with `cargo test -p cadcraft-engine --test command_inventory -- --ignored`. | `engine/tests/command_inventory.rs` | `every_command_has_one_inventory_row` |

Saving was already atomic (temporary file in the same folder, then rename; the original stays on a
failed write: `engine/src/cmd/file.rs`, test `store_file_writes_atomically_and_keeps_old_on_failure`),
so V3-FI-04/06 need the hardware matrix, not a code change.

## Still open for the slice

- Check OPEN and APPLOAD with the released installer on the Dell (M2) and a clean Windows user
  (V3-UP-01).
- Zoom lag: PERFRECORD from the Dell while zooming and panning the drawing that lags (the CSV and
  About's graphics line), then a WPR + PresentMon trace if the CSV points at the GPU or the driver.
- CUILOAD: workspaces; a flyout's own image (`ShowOwnIcon`); images in menus; a ribbon panel's
  slide-out part is shown in line with the rest.

## Third slice: CUILOAD tool bars

| Test | What landed | Where | Tests |
|---|---|---|---|
| V3-CU-01/03 | A loaded file's tool bars are window tool bars (`cui.bar.<GROUP>.<n>` in the workspace profile): floating where the file puts them (`ToolbarOrient`, `xval`/`yval`, `ToolbarVisible`), or on the edge it names; dock, float, lock and Window ▸ Toolbars work as on UbotCAD's own bars. Buttons carry the file's names (two letters on the button, the name in the tip) and run the macro as the menu item does; a macro that does not run is a greyed button. While the file is unloaded the bar is neither drawn nor listed; a reload keeps where the user moved it, and its buttons follow the file. | `engine/src/cmd/cui.rs` `BarPlace`; `ui-egui/src/cui.rs` `sync_toolbars`, `bar_loaded`, `bar_labels`; `toolbars/render.rs`, `toolbars/menu.rs` | `cui_tests` `a_cuix_gives_menus_toolbars_and_shortcuts`; `cui` `a_loaded_tool_bar_floats_and_keeps_its_place` |
| V3-CU-01 | Button images: a .cuix's own BMP or PNG images (told by their bytes, not their name; LPC's `.png` names are bitmaps) are drawn on the buttons: the small image, or the large one when the small one is AutoCAD's built-in `RCDATA_…`. A bitmap without alpha loses the background its corners share (flood from the edge, so the same grey inside the drawing stays). Each image at most 256 kB and 256 px a side; a damaged one leaves the button's initials. Flyouts: a `ToolbarFlyout` becomes one button (the last button chosen from it, with a corner mark) that opens the buttons of the tool bar it names, by id, alias or name; in the overflow menu it is a submenu. | `engine/src/cmd/cui.rs` `Group::images`, `image_key`, `bar_items`; `ui-egui/src/cui_icon.rs`; `ui-egui/src/cui.rs` `flyout_buttons`, `icon_texture`; `toolbars/render.rs` `flyout_button` | `cui_tests` `tool_bar_buttons_get_their_images_and_flyouts_their_buttons`, `many_flyouts_stay_bounded`; `cui_icon` (5 tests, hostile bitmaps and a PNG bomb); `cui` `a_flyout_lists_its_buttons_and_images_decode_once` |
| V3-CU-01 | Ribbon: each `RibbonTabSource` becomes a ribbon tab after UbotCAD's own (`cui.tab.<GROUP>.<n>` in the workspace profile), its referenced `RibbonPanelSource`s as groups. Buttons keep the file's text and image (large ones first, as `ButtonStyle` says); a split button's buttons stand in its place; a macro that does not run is a greyed button with its name. The tab hides while the file is unloaded and keeps its place when it is loaded again; the load report counts ribbon tabs. | `engine/src/cmd/cui.rs` `RibbonTab`, `read_ribbon`; `ui-egui/src/cui.rs` `sync_ribbon`, `tab_loaded`, `loaded_name`; `ribbon/render.rs`, `ribbon/mod.rs` | `cui_tests` `ribbon_tabs_read_their_panels_and_buttons`; `cui` `a_loaded_ribbon_tab_joins_the_ribbon` |
