# ADR-004: Compiled LISP (FAS/VLX) and 0LPC.VLX

Status: accepted 2026-11-26 — option 2 (FAS/VLX loader and VM) · Scope: Master V2 WP3 (LS-03, LS-04)

## Context

LPC's main library is `0LPC.VLX` (644 072 bytes, sha256 `0d64b5c8…79d6e7`): a Visual LISP
application holding 28 compiled `.fas` modules (168 `c:` commands) and 13 `.dcl` files. UbotCAD
refuses compiled LISP with `LISP_UNSUPPORTED_COMPILED` and asks for the `.lsp` source.

The Master forbids unauthorised decoding ("không giải mã trái phép") and says a bridge result is
not a native PASS.

What was measured (structure only, for the inventory): the VLX container lists its modules; the
DCL parts are plain text; the FAS modules are Visual LISP bytecode (FAS4) whose function and
symbol tables name the AutoLISP functions they call. 111 distinct AutoLISP functions are called;
all but `namedobjdict`, `dictsearch` and FAS-internal helpers (`ads-cmd`, `kwote`,
`vl-acad-defun`, a reactor callback) now exist in UbotCAD.

## Options

1. **LPC provides the `.lsp` sources** of the library (it is LPC's own code). They then run
   natively with the DCL runtime (ADR-003); each command is checked against AutoCAD output (LS-04).
   No decoding of any kind is needed.
2. **A FAS/VLX loader and bytecode VM** in UbotCAD, executing the compiled modules as AutoCAD
   does. Legitimate only for files whose owner authorises it, behind APPLOAD's trust prompt;
   significant work (opcode set, constant tables, encryption layer) and a compatibility risk
   with each Visual LISP version.
3. **Bridge**: run the routine in a licensed AutoCAD/accoreconsole and import the result. Not a
   native PASS; useful only as an oracle.

## Recommendation

Option 1 now; option 2 only with LPC's written confirmation that it owns `0LPC.VLX` and wants it
run without sources, recorded in this ADR before any work starts. Until then LS-03/LS-04 stay
**BLOCKED** (not FAIL, not PASS).

## Sign-off

- LPC owner of 0LPC (ownership + choice of option): confirmed 2026-11-26 by the LPC user who
  requested the work, in the UbotCAD session: LPC owns `0LPC.VLX` and asks UbotCAD to run it without
  sources (option 2). Loading still goes through APPLOAD's trust prompt.
- CAD lead: _pending_

## Outcome (26/11)

- `crates/engine/src/lisp/fas.rs`: VLX container, FAS4/FAS5 streams and their key, the loader
  that fills both constant tables, and the byte-code machine, run as a frame of the evaluator
  (input waits, `*error*`, `vl-catch-all-apply`, dynamic bindings restored on errors).
- Each instruction was checked against what AutoCAD 2025's `vlisp-compile` makes of known source
  (`oracle/fas/`: modes 'st, 'lsm, 'lsa): `tests/lisp_fas.rs` gets AutoCAD's values. Instructions
  never seen in that output or in 0LPC are refused with their code, not guessed.
- 0LPC.VLX: the 28 modules load and print their banners, the 13 DCL files are kept, the 167 `c:`
  commands run up to their first prompt. Commands the library types that UbotCAD lacks in their
  typed form: CHANGE (27 uses), LEADER (9), -DIMSTYLE (8), -STYLE (4), COLOR (1), -PLOT.

## -PLOT (27/11)

- `crates/engine/src/cmd/layout/dashplot.rs`: typed -PLOT asks what AutoCAD 2025 asks
  (`oracle/cmd/p`), detailed and short (page setup, device, file, save, proceed). AutoCAD device
  names are mapped: "DWG To PDF.pc3" → CADCraft PDF; a printer spools a PDF of the sheet.
- The model page setup (`Document.model_page`, with its plot window) is kept in the DXF, so a
  short -PLOT uses what was saved, as 0LPC's I1–I4 expect.
- For I1–I4: `DWGPREFIX`/`DWGTITLED` read the drawing's folder; an interactive `ssget` waits for
  SELECT to end (not for one pick) and leaves nothing selected. A `.ps`/`.plt` name gets `.pdf`.

## LS-04 (27/11)

- Each of the 167 commands run in UbotCAD with scripted answers and replayed in AutoCAD 2025
  with the same drawing and answers (`oracle/ls04`, `tests/lpc_ls04.rs`). What it found in the
  LISP runtime, all fixed and tested in `lisp::tests`: `=` on symbols, missing system variables
  (CMDECHO…), `entget` groups and extended data, `(ssget)` inside a running command, `pause` at
  "Select objects", `c:` commands against aliases, a refused input stopping the routine with
  "Function cancelled", `entmod` of a block reference, SETVAR of a missing layer.
- 28/11, the 29 commands whose prompts parted from AutoCAD's: `-INSERT` of a missing block ends
  with `*Invalid*`, a word where a point is wanted and a refused `pause` answer behave as in
  AutoCAD, `(command "_xref")` takes -XREF's options, selection sets list the newest object first,
  nil compares before anything in `<`, `vl-sort` drops repeated atoms, `vlr-beep-reaction`, PEDIT
  Join of two pieces starting at one point. None of the 29 is left.
- At load the library runs `(load "C:/WINDOWS/system32/cdsptbae.vlx" "")` (security note in
  `oracle/ls04/README.md`).
