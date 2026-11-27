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

## Results (27/11, UbotCAD 0.10.39)

See `results.csv` (`compare.py` and `run.ps1` are the scripts used; the `.scr` files are not
kept: they name the private library's path). 42 SAME, 43 SAME-OBJECTS-ERR-DIFF, 26 SAME-CANCELLED,
20 DIALOG, 29 DESYNC, 4 DIFF, 3 others (DANHSOCOC, GDT: the scripted answers run into an
AutoCAD crash or a number prompt; ZD: same drawing, another prompt). Classes:

| Class | Meaning |
|---|---|
| SAME | Same objects, layers and blocks after the command; the same prompts asked |
| SAME-OBJECTS-ERR-DIFF | Same drawing; one side printed an error the other did not |
| SAME-CANCELLED | Both stopped the routine at the same refused input ("Function cancelled"); accoreconsole hangs after it, so there is no dump |
| DESYNC | AutoCAD asked for more or other input than UbotCAD did, and the dump line became an answer |
| DIALOG | The command opens a DCL dialog: accoreconsole shows none, so AutoCAD can't be driven the same way |
| DIFF | The drawings differ |
| UB-DUMP-FAILED | UbotCAD's dump did not finish |

The 4 DIFF: CHENKHUNGTEN and LAMKHUNGTEN (environment, below); W0 (a reference moved to another
layer by CHANGE takes its attributes along: UbotCAD keeps an attribute on layer 0 as following its
reference, a model change); DOIBLOCK1 (a mirrored reference is kept as Y scale -1 with rotation
180° where AutoCAD keeps X scale -1: the same picture).

DESYNC is where the two parted: AutoCAD asked for something the scripted answers did not give
(often the library's own `*error*` running `(command)`, which AutoCAD 2025 refuses: "Cannot invoke
(command) from *error*"). Each needs a look by hand: AR1 BTK C1 DANHCOT DANHTENCOT DANHTENDAM
DOIBLOCK0 G HEDAM I0 LANHTO M1 MANG MAY MR1 PL12A PL7A RO1 S1 SAPTK SC1 TKBMA TKMC TSA TSD WQ (and
R, ZA, ZE, below).

Known differences that are the test environment, not UbotCAD:

- CHENKHUNGTEN, LAMKHUNGTEN paste the Windows clipboard (PASTECLIP): AutoCAD pastes whatever
  the machine holds, UbotCAD's test session has an empty clipboard.
- R, ZA, ZE send `""` after ZOOM: AutoCAD repeats the last command (the routine itself:
  "Unknown command") and the script stops; the drawing is unchanged on both sides.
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
  the outline: out); PEDIT Join of an object starting where the polyline starts turns the
  polyline round.
- `entmod`/`entmake` of a block reference to a block the drawing lacks give nil.
- `entmod` of an INSERT keeps its attributes.
- A command refusing an input, or ending itself (CHANGE to a missing layer or linetype), stops
  the routine with "Function cancelled" (`oracle/cmd/n`, `h`, `j`).
- SETVAR CLAYER, CELTYPE, TEXTSTYLE take only names the drawing has.

## Security note

At load time 0LPC.VLX runs `(load "C:/WINDOWS/system32/cdsptbae.vlx" "")`. A VLX hidden in
system32 is how known AutoCAD LISP malware spreads. The file is not on this machine; UbotCAD's
`load` returned the fallback value. No other file, registry or startup change was seen in the
167 commands. The library's owner should check where this line comes from before the VLX is
handed out again.
