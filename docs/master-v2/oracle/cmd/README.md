# Command-line oracle (CHANGE, -STYLE, -DIMSTYLE, COLOR, LEADER, -PLOT, AutoLISP)

What AutoCAD 2025 asks and does for the command-line forms that AutoLISP routines drive with
`(command …)` (0LPC.VLX sends CHANGE 27 times, LEADER 9, -DIMSTYLE 8, -STYLE 4, COLOR 1).
Each `X.scr` is run by `run.ps1 X` in accoreconsole; `X.out` is what AutoCAD printed.
`crates/engine/tests/typed_commands.rs` expects the same results from UbotCAD.

| Script | Covers |
|---|---|
| `a` | CHANGE Properties: every property, the resulting entity list |
| `c` | CHANGE with a change point: line ends, text prompts, circle radius |
| `d` | -STYLE (SHX and TrueType, new and existing, `?`), -DIMSTYLE (Save, Restore, STatus, unknown name) |
| `e` | COLOR (number, Truecolor, BYLAYER, name, Enter, invalid) |
| `f` | LEADER (None, text lines, Block with attributes, Copy, Format) |
| `k` | AutoLISP walk of a block reference: `entnext` through ATTRIB, ATTRIB, SEQEND, LINE; `entmod` of an ATTRIB (`tests/lisp_attribs.rs`) |
| `h`, `j` | LEADER Copy of a TEXT (becomes MTEXT); CHANGE with a missing layer, linetype or bad value: the routine stops with "Function cancelled" (`lisp::tests::a_command_cancelling_itself_stops_the_routine`) |
| `n` | `(command …)` given an input the command refuses (a radius `abc`): `*error*` gets "Function cancelled", the rest of the arguments are not sent |
| `q` | `=` and `/=` on symbols, strings, lists (`lisp::tests::arithmetic_follows_autolisp`) |
| `g` | `entget` of each entity type the LS-04 fixture and the library make: the groups and their order (`io/src/entget.rs`) |
| `x` | Extended data: `entget` hides `-3` unless the application is asked for, wildcards, `entmod` keeps it (`lisp::tests::xdata_is_listed_when_asked_and_kept_by_entmod`) |
| `p` | -PLOT detailed (every question, Proceed N), from `(command ...)` with a window and a `.ps` name, short form (`n`, page setup, device, file) (`tests/dash_plot.rs`) |
| `o` | Order of a selection set: `ssget "X"`, `"A"`, ALL typed at `(ssget)`, Previous: the newest object first (`lisp::tests::ssget_lists_the_newest_object_first`) |
| `s`, `s2`, `s3` | `<` and `>` with nil (nil comes first), strings, numbers, symbols ("bad argument type for compare"); `vl-sort-i` ties (last index first); `vl-sort` drops a repeated integer, nil, symbol or string object, not reals or lists (`lisp::tests::nil_compares_before_anything_and_vl_sort_drops_the_same_atom`) |
| `pj` | PEDIT Join of a line and another line or polyline, the four ways their ends can meet: an object starting where the polyline starts goes in front, turned round (`lisp::tests::pedit_takes_a_line_by_name_and_joins`) |

```powershell
powershell -ExecutionPolicy Bypass -File run.ps1 a
```

`run.ps1` expects the scripts in `C:\project\erpcons-workspace\cmd-oracle`; change `$dir`.
Run accoreconsole from PowerShell: piped through Git Bash it never ends.
