# ADR-003: DCL dialogs for AutoLISP routines

Status: accepted (2026-11-25) · Scope: Master V2 WP3 (LS-02, LS-04)

## Context

17 of the 28 parts of the LPC library `0LPC.VLX` (and most company tools) ask for their inputs in
DCL dialogs. UbotCAD had none of the DCL functions, so every such routine stopped at
`load_dialog` with "no function definition" (defect D-03).

The LISP machine (`crates/engine/src/lisp/eval.rs`) is an explicit-stack interpreter that can stop
for input (`Need::Get`, `Need::Pause`) and resume, so the interface keeps drawing while a routine
waits.

## Decision

- `crates/engine/src/lisp/dcl.rs`: a DCL parser (comments, `@include`, prototypes, the tiles of
  AutoCAD's `base.dcl` built in: `ok_cancel`, `errtile`, `spacer_1`, …) that resolves a dialog into
  a tile tree; the dialog functions (`load_dialog` … `dimy_tile`) keep their state per drawing.
- `start_dialog` stops the machine with a new `Need::Dialog`. The interface draws the open dialog
  (`Session::lisp_dialog`, egui renderer `crates/ui-egui/src/lispdlg.rs`) and reports each user
  action with `Session::lisp_dialog_event(key, value, reason)`; the tile's action runs to its end
  in the same environment with `$key $value $reason $data $x $y`; when an action calls
  `done_dialog` (or OK/Cancel without an action is pressed) the machine resumes with the status.
- Esc (`Session::cancel`) presses the dialog's Cancel button instead of aborting the routine, as in
  AutoCAD. A routine that ends or fails closes its dialogs. Programmatic runs (scripts, MCP) can't
  show a dialog: `start_dialog` returns 0 there.
- DCL files are data: APPLOAD keeps a `.dcl` without the source-approval prompt. DCL `action = "…"`
  attributes (code inside the DCL) are **not** run, so a DCL file can never execute anything.

## Not done (documented limitations)

A dialog started inside another dialog's action (the action can't wait), slides in image tiles
(the name is shown), `$x`/`$y` of image clicks (0), DCL `action` attributes.

## Evidence

Engine tests `lisp::dcl::tests::*` (parse, prototypes, values, lists, radio clusters, images,
actions, OK/Cancel/Esc, errors in actions, APPLOAD of `.dcl`); UI tests `lispdlg::tests::*`; the 13
DCL files of 0LPC.VLX (29 dialogs) parse, resolve and draw (`dcl_corpus`, `lisp_dialog_corpus`,
fixture outside the repo, see fixtures.json).
