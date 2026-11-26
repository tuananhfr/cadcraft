# AutoCAD file types and UbotCAD (26/11)

Which files AutoCAD 2025 reads, and whether UbotCAD 0.10.37 reads them. Checked in the code
(file dialogs, `io::read`, the commands that take a file), not from documentation.

## Read

| Type | Used for | In UbotCAD |
|---|---|---|
| `.dwg`, `.dxf` (ASCII and binary), `.dwt` | drawings, templates | OPEN, INSERT, XATTACH, IMPORT, LAYOUT Template |
| `.svg`, `.svgz` | vector drawing | OPEN (as a drawing) |
| `.pdf` | PDF page | PDFIMPORT (as geometry) |
| `.png`, `.jpg`/`.jpeg` | raster image | IMAGEATTACH |
| `.lsp`, `.dcl` | AutoLISP, dialogs | APPLOAD, `(load)`, `load_dialog`, startup `acad.lsp`/`acaddoc.lsp` |
| `.vlx`, `.fas` (FAS4, FAS5) | compiled AutoLISP | APPLOAD, `(load)` (since 26/11, ADR-004) |
| `.scr` | script | SCRIPT |
| `.lin`, `.pat` | linetypes, hatch patterns | Linetype Manager, Hatch dialog |
| `.shx`, `.ttf`/`.otf`/`.ttc` | fonts (and SHX shapes in linetypes) | text styles, font folder |
| `.ctb`, `.stb` | plot styles | Plot Style Manager |
| `.pgp` | command aliases | ALIASEDIT |
| `.xlsx`, `.xlsm`, `.csv`, `.txt` | data links, tables | DATALINK, paste |
| `.dvb` | VBA | only the LPC macros TUB/TKTHEP, built in (VBARUN) |

## Not read

| Type | Used for (AutoCAD command) | Note |
|---|---|---|
| `.bmp`, `.tif`/`.tiff`, `.gif`, `.jp2`, `.ecw`… | raster images (IMAGEATTACH) | only PNG and JPEG |
| `.dwf`, `.dwfx` | DWF underlay (DWFATTACH) | |
| `.dgn` | MicroStation (DGNIMPORT, DGNATTACH) | |
| `.sat`, `.sab` | ACIS solids (ACISIN, IMPORT) | |
| `.wmf` | Windows metafile (WMFIN) | |
| `.fbx`, `.3ds` | 3D models (FBXIMPORT, 3DSIN) | |
| `.step`/`.stp`, `.iges`/`.igs` | 3D exchange (IMPORT) | |
| `.rcp`, `.rcs` | point clouds (POINTCLOUDATTACH) | |
| `.mln` | multiline style library (MLSTYLE Load) | styles are made in MLSTYLE |
| `.shp` | shape/font source (COMPILE) | compiled `.shx` is read |
| `.pc3`, `.pmp` | plotter configuration | plotters are UbotCAD's own (PLOTTERMANAGER) |
| `.sld`, `.slb` | slides (VSLIDE, DCL image tiles) | DCL images draw without the slide |
| `.cuix`, `.cui`, `.mnu`, `.mns`, `.mnl` | menus and their LISP (CUILOAD, MENU) | UbotCAD customises in its own dialog |
| `.dws` | CAD standards (STANDARDS, CHECKSTANDARDS) | |
| `.dst` | sheet sets (SHEETSET) | |
| `.dxe`, `.blk` | data extraction, ATTEXT templates | DATAEXTRACTION works without them |
| `.atc`, `.xtp` | tool palettes | |
| `.bundle` (`PackageContents.xml`) | plug-in autoloader | |
| `.arx`, `.crx`, `.dbx`, `.dll` | ObjectARX / .NET plug-ins | APPLOAD says why |
| `.des`, FAS2/FAS3 | protected or old compiled LISP | refused with `LISP_UNSUPPORTED_COMPILED` |
| `.sv$`, `.bak` | autosave, backup | rename to `.dwg`, as in AutoCAD |
| `.dxb` | binary drawing exchange (DXBIN) | |
| `.rtf`, `.txt` into MTEXT | MTEXT Import Text | |
| `.unt`, `.fmp`, `.cus` | unit definitions, font mapping, spelling dictionary | |

Everything inside `0LPC.VLX` is read (28 FAS4 modules, 13 DCL files).
