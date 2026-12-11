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
DIESEL (`$M=`), pauses (`\`), other control codes, tool bar flyouts. Not read yet: ribbon, quick
access tool bar, workspaces, images, double-click actions, `LSPFiles.cui` (load LISP with APPLOAD,
where it is reviewed). Tool bars are not yet drawn as floating bars (P1).

Safety: read in memory (nothing is extracted, so part names cannot escape a folder). Each part is
capped at 8 MB before and while it is inflated. DOCTYPE/ENTITY is refused (no XXE, no entity
expansion). XML depth is capped at 128, and a file holds at most 20 000 menu items and 32 loaded
groups. Loading runs no macro.

## Still open for the slice

- Check OPEN and APPLOAD with the released installer on the Dell (M2) and a clean Windows user
  (V3-UP-01).
- Zoom lag: a WPR + PresentMon trace and the drawing from the Dell; Windows' per-app GPU setting
  for UbotCAD.
- CUILOAD: floating tool bars, keyboard shortcuts assignment with conflict preview, CUIUNLOAD on
  restart (profile), ribbon.
