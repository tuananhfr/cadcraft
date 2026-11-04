# Customizing and automating CADCraft

What you can use today to automate CADCraft or bring over add-ons written for other CAD programs,
and what is not there yet.

| You have | In CADCraft | More |
|---|---|---|
| LISP routines (`.lsp`) | Run with APPLOAD or `(load "name")`. The core language, `command`, entity lists, selection sets, `get…` input and `c:` commands work. | [autolisp.md](autolisp.md) |
| Startup LISP (`acad.lsp`, `acaddoc.lsp`) | Loaded from the support folder at startup and for each drawing. | [autolisp.md](autolisp.md#at-startup) |
| Scripts (`.scr`) | SCRIPT (Tools > Run Script...), `cadcraft-cli run --script-file`, and script text over MCP and the control channel. | below |
| Command aliases (`.pgp`) | ALIASEDIT `{file}` loads an alias file for the session; REINIT reads it again. | below |
| Linetypes (`.lin`) and hatch patterns (`.pat`) | Linetype Manager and Hatch dialog: Load File… picks the file, New… / Edit… make your own in a form. | below |
| Dynamic blocks | Block Editor with the Block Authoring palette: linear, point and visibility parameters, stretch and move actions, visibility states. | below |
| Compiled plug-ins (C++, .NET) | Not supported. A plug-in API is planned, for plug-ins written in Rust and compiled to WebAssembly. | [gaps.md](gaps.md) (E4) |
| Programs that drive the CAD program from outside | The JSON control channel, the MCP server and `cadcraft-cli`. Any language that can open a TCP socket or start a process can use them. | below |

## LISP routines

Most routines that only draw, edit and query objects run as they are. Not yet supported: Visual
LISP ActiveX functions (`vlax-…`, `vla-…`), DCL dialogs and reactors ([gaps.md](gaps.md) E1). A
routine that uses them needs those parts rewritten, for example with `command` calls and `get…`
prompts instead of a dialog.

Put routines you want in every session in the support folder (`support` in the settings folder;
paths in [autolisp.md](autolisp.md#at-startup)) and load them from `acad.lsp` or `acaddoc.lsp`, or
with `(autoload "file" '("CMD"))` so they load the first time their command is typed.

## Scripts

A `.scr` file is what you would type at the command line, one line at a time. Run it with SCRIPT
in the app, or headless:

```sh
cadcraft-cli run drawing.dxf --script-file setup.scr --save out.dxf
```

## Command aliases

ALIASEDIT reads a `.pgp` alias file (`ALIAS, *COMMAND` lines) and adds its aliases for the rest of
the session. Lines that would start external programs are skipped. From a script or the control
channel: `aliasedit {"file": "/path/to/aliases.pgp"}`.

## Linetypes and hatch patterns of your own

**Linetypes.** In the Linetype Manager (LINETYPE), **Load File…** opens a `.lin` file and lists
its linetypes: tick the ones to load; those already in the drawing are left as they are unless
"Replace the linetypes already in the drawing" is ticked. **New…** makes a linetype in a form:
its name, description and elements in order (Dash, Gap, Dot, and Text, such as the N of a water
pipe, with its height and X/Y offset), with a live sample. **Edit…** opens the selected
linetype in the same form. Linetypes are saved with the drawing.

**Hatch patterns.** On the Hatch dialog's Pattern tab, **Load File…** adds the patterns of a
`.pat` file to the swatches and selects the first one. **New…** makes a pattern from line
families (angle, origin, shift, spacing and dashes: a dash > 0, a gap < 0, a dot 0), starting
from Lines, Grid, Cross or Dashed, with a live swatch. **Edit…** and **Remove** work on the
patterns you loaded or made (a built-in pattern can't be replaced). The patterns you load or make
come back at the next start, and a hatch made with one keeps its definition in the drawing.

Both forms write the definition as a `.lin` / `.pat` file would hold it and load it with
`linetype {load, text, reload}` / `hatch.patterns {text}`; `hatch.patterns {remove: name}` forgets
one.

## Dynamic blocks

Open a block in the Block Editor (BEDIT). The **Block Authoring** palette beside the drawing adds
a parameter (Linear, Point, Visibility) or an action (Stretch, Move, following the parameter
chosen under Follows) with one click; the drawing then asks only for points and objects. The
palette lists the visibility states (click one to show it), makes, renames and deletes them, and
hides or shows objects in the state shown. Save Block on the top bar, and references to the block
get their grips and properties.

## Driving CADCraft from another program

Every command has a JSON form that runs without dialogs. `cadcraft-cli commands [FILTER]` prints
the catalog: each command's id and its parameters.

- **Headless batch jobs:** `cadcraft-cli run FILE --cmd 'id {json}' --save OUT --export OUT.png`.
- **The running app:** start it with `--control PORT` and send JSON lines to `127.0.0.1:PORT`.
  See [control-protocol.md](control-protocol.md).

  ```sh
  printf '%s\n' '{"id":1,"method":"cmdline.input","params":{"text":"circle 0,0 5"}}' | nc -w 2 127.0.0.1 7979
  ```

- **AI agents:** `cadcraft-cli mcp`, headless or connected to the app. See [mcp.md](mcp.md).
