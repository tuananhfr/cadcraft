# LS-04: each 0LPC.VLX command against AutoCAD 2025

Every one of the library's 167 commands is run in UbotCAD and replayed in AutoCAD 2025
(accoreconsole) with the same drawing and the same answers; the drawings after them are compared.

## Method

1. `crates/engine/tests/lpc_ls04.rs`, ignored test `lpc_ls04_record` (needs the private
   `LPC_VLX`; writes to `LS04_OUT`, one command with `LS04_ONLY`):
   - loads 0LPC.VLX in a new UbotCAD drawing and draws the fixture: two lines, a closed
     polyline, a circle, a text, block `kt` with attribute SH inserted at scale 0.1 (`FIXTURE`);
   - runs the command and answers each prompt the way a user testing it would: a dialog → OK;
     "Select objects" → `ALL` then Enter; a point → the next of `POINTS`; a distance or number →
     `100`; text → the first keyword, else `A1`; a prompt asked more than 3 times → Enter; at most
     24 answers;
   - writes `NAME.ub.txt` (prompts and answers, command log, errors the library's `*error*`
     swallowed, the dump) and `NAME.scr`: the same fixture, command and answers for AutoCAD,
     then the same LISP dump (`#E` entity lines with groups 0 1 2 3 6 7 8 10 11 40 41 42 50 62 70
     72 73, `#L` layers with colour, `#B` blocks).
2. `run.ps1` runs each script in accoreconsole (45 s limit) → `NAME.acad.txt`.
3. `compare.py DIR` → `ls04.csv`, one row per command.

The AutoCAD script also makes the layer Defpoints first: a new UbotCAD drawing has it, AutoCAD's
gets it with the first dimension, and the library moves objects to it (W0…W9).

## Results (28/11, after the DESYNC round)

See `results.csv` (`compare.py` and `run.ps1` are the scripts used; the `.scr` files are not
kept: they name the private library's path). All 167 commands were run again on both sides; the
20 that open a DCL dialog were then run in AutoCAD with its GUI (below), so the table counts them
in their classes:

| Class | Commands | Meaning |
|---|---|---|
| SAME | 50 | Same objects, layers and blocks after the command; the same prompts asked |
| SAME-OBJECTS-ERR-DIFF | 50 | Same drawing; one side printed an error the other did not |
| SAME-CANCELLED | 50 | Both stopped the routine at the same refused input ("Function cancelled"), or both went into its `*error*`; accoreconsole hangs after it, so there is no dump |
| SAME-LOOP | 4 | Both ask the same prompt again and again (PL12A, PL7A: the scripted count was 100; TSA, TSD: a diameter not in the list) |
| ENV | 7 | The difference is accoreconsole's, not UbotCAD's (below) |
| ACAD-CRASH | 2 | AutoCAD crashed (Access Violation): GDT, SAPTK |
| DIFF | 3 | The drawings differ: CHENKHUNGTEN, DOIBLOCK1, VCC (below) |
| SAME-OBJECTS-PROMPT-DIFF | 1 | ZD: same drawing; ZOOM Dynamic asks for its view box in AutoCAD |

No DESYNC is left: the 29 of the first round were UbotCAD differences (fixed, listed below) or
the classes above. In a SAME-CANCELLED row AutoCAD 2025 often refuses the library's own
`*error*`, which calls `(command)`: "Cannot invoke (command) from *error* without prior call to
(*push-error-using-command*)". UbotCAD runs that `(command)` (its UNDO End), which older AutoCAD
releases did too.

The 2 DIFF: CHENKHUNGTEN (environment: PASTECLIP pastes the machine clipboard in AutoCAD, the test
session's clipboard is empty); DOIBLOCK1 (the mirrored attribute: UbotCAD right-justifies it at
the mirrored end, AutoCAD keeps it left-justified and moves it by its text width in txt.shx,
which UbotCAD's Standard font measures wider; the same footprint for the same font); VCC (in the
dialogs below).

Fixed 28/11 after the full run: W0 (an attribute takes its reference's layer when inserted,
from a definition on layer 0, and keeps it when the reference goes to another layer by CHANGE,
CHPROP, the properties or entmod; renaming or merging a layer moves the attributes on it);
DOIBLOCK1's reference (MIRROR stores X scale -1, as AutoCAD, not Y -1 turned 180°).

### The 20 dialogs: AutoCAD with its GUI (28/11)

accoreconsole shows no DCL dialog, so these were run in `acad.exe` by `gui.ps1`: the same script
(with LOGFILEON for the command line), AutoCAD started minimized and not activated, and each
dialog of that process (window class `adesk_dlg…`) read (its controls, a PrintWindow picture of the
window alone) and answered with its default button, a WM_COMMAND posted to it. No screen capture,
no foreground change, no mouse or keyboard input. UbotCAD's run answers the same dialogs OK
(`D` lines in its result: each edit box, toggle, radio button and list with its value).
`compare.py DIR --gui` compares them like the other commands; `dialogs.py DIR` compares the
dialogs' values. AutoCAD with its GUI drops the rest of a script when a routine fails, so a run
where both sides stopped the routine has no AutoCAD dump (SAME-CANCELLED).

- The dialogs: all 20 show the same title and the same values, tile for tile, in UbotCAD and in
  AutoCAD (`dialogs.py`). VDB opens a second window in AutoCAD: its own "Load multiline style from
  file" after the routine failed at MLINE's style D100D.
- The drawings: 6 SAME (GDS, SUABIEN, T1, TKDAM, TKMB, VD); 4 SAME-OBJECTS-ERR-DIFF (MONGCOC,
  TAS, TDS, VC: both stop at `(setvar "CLAYER")` of a layer the drawing lacks; AutoCAD refuses the
  `*error*`'s `(command)`); 9 SAME-CANCELLED (MONGBANG, MONGDON: a block file not found; TATD,
  TSRD, TSRD2, VTMCD, VTMCDAM, VTMCN: `-LINETYPE` Set of a linetype not loaded; VDB: MLINE
  style D100D not loaded); 1 DIFF, VCC.
- VCC: the dialog's pile block name is empty, so `(command "_insert" "" pt 1 1 0)` inserts the
  fixture's block `kt` (INSNAME), whose attribute prompt takes the routine's next `"_insert"`;
  the arguments after it land on the command prompt. AutoCAD then repeats VCC on the Enter
  ("Unknown command", as R/ZA/ZE do) and a point there starts a window it waits on; UbotCAD
  ignores an Enter and points at the command prompt. Left as it is: the routine's own
  misalignment, not something to copy.
- Fixed in UbotCAD by this run: `-LINETYPE` Set of a linetype not loaded loads it from the
  library, as AutoCAD does from acad.lin, and one not there is refused ("Linetype "X" not found
  in acad.lin. You can use the "Load" option…"), so a routine stops there ("Function
  cancelled"; UbotCAD went on); a command that refuses a routine's answer is cancelled with the
  routine, not left asking; MLINE's style prompt words a missing style as AutoCAD does.

ENV, where accoreconsole is the difference:

- AR1: accoreconsole runs the pre-2012 ARRAY (Rectangular/Polar, rows, columns) the routine was
  written for, and also the pre-2016 REVCLOUD prompts; AutoCAD's ARRAY asks the associative
  array's prompts, as UbotCAD does.
- C1, M1, S1 (and WQ before its *error*): the routine gives COPY, MOVE, STRETCH or LINE a number
  for the second point, a direct distance along the cursor; accoreconsole has no cursor ("Point
  or option keyword required", "Invalid point").
- R, ZA, ZE send `""` after ZOOM: AutoCAD repeats the routine (the routine itself: "Unknown
  command") and the script stops; the drawing is unchanged on both sides.
- I1–I4 batch print: compared separately (`lpc_ls04_plots`); AutoCAD wrote I1 and I2 (two A3
  sheets each, 1:100 fit, same windows as UbotCAD); I3 and I4 print to the Windows printer,
  whose save dialog accoreconsole cannot answer, so AutoCAD is followed up to the -PLOT answers.

## Fixed in UbotCAD by this comparison

- `=` / `/=` on symbols and lists (`oracle/cmd/q`); CMDECHO, FILEDIA, MBUTTONPAN, SCREENSIZE,
  AREA, PERIMETER, DATE, CDATE.
- `entget` lists AutoCAD's default groups in AutoCAD's order (`oracle/cmd/g`,
  `crates/io/src/entget.rs`); extended data only when asked for, kept by `entmod`
  (`oracle/cmd/x`).
- `(ssget)` while a routine's command waits runs inside that command; `pause` at "Select
  objects" lasts the whole selection.
- A `(defun c:V …)` comes before the alias V.
- BREAK, PEDIT and OFFSET take an object given by name; STRETCH given a `ssget "C"` set stretches
  with its window; OFFSET of a closed outline goes in or out by where the point is (a point on
  the outline: out).
- `entmod`/`entmake` of a block reference to a block the drawing lacks give nil.
- `entmod` of an INSERT keeps its attributes.
- A command refusing an input, or ending itself (CHANGE to a missing layer or linetype), stops
  the routine with "Function cancelled" (`oracle/cmd/n`, `h`, `j`).
- SETVAR CLAYER, CELTYPE, TEXTSTYLE take only names the drawing has.

- (DESYNC round, 28/11) `-INSERT` of a name that is neither a block nor a file ends with
  `*Invalid*` (the routine stops), instead of taking the next arguments as block names.
- A word where a command wants a point (`"AcDbEntity"`) stops the routine, as a refused number
  does.
- `pause` lasts until the command takes an answer (an unknown MLINE style asks again); MLINE ended
  by Enter before two points is no cancel.
- `(command "_xref" …)` answers -XREF's prompts, as the palette command does in AutoCAD.
- ALL, `ssget "X"` and `ssget "_A"` list the newest object first (`oracle/cmd/o`); `"_A"` is
  All, not a selection; an interactive `ssget` ended with nothing is nil.
- `<`, `>`, `<=`, `>=`: nil comes before anything; a number and a string give "bad argument type
  for compare"; `vl-sort` drops a repeated integer, nil or symbol (`oracle/cmd/s`, `s2`, `s3`).
- `vlr-beep-reaction`.
- PEDIT Join of an object starting where the polyline starts puts it in front, turned round
  (`oracle/cmd/pj`; the first round's rule was read from a run that had picked the other line).

## Security note

At load time 0LPC.VLX runs `(load "C:/WINDOWS/system32/cdsptbae.vlx" "")`. A VLX hidden in
system32 is how known AutoCAD LISP malware spreads. The file is not on this machine; UbotCAD's
`load` returned the fallback value. No other file, registry or startup change was seen in the
167 commands. The library's owner should check where this line comes from before the VLX is
handed out again.
