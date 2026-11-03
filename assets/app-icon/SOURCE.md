# UbotCAD logo

The icons here are resized, never redrawn, from the official UbotCAD logo files (PI Holding brand set,
`logoubocad`, 2026-10-29), following "Bộ 01 – PI Desktop Installer & Brand Standard V2.0", INS-001.

| Used for | Source file | SHA-256 |
| --- | --- | --- |
| App icon: `cadcraft-1024.png` (and every size, `.ico`, `.icns`, `hicolor/`) | `Ucad nen tron.png` (white round background) | `4a69a5b7a85f8589d09a625610b4d2730b48184c7971480025b7953b964387f5` |
| Setup wizard panel (`packaging/windows/installer/panel.bmp`) | `Ucad tach nen.png` (transparent) | `d76d39a920c8c18e012625a00bdea8f6f9d4dae5163965c5d8260100709a94d5` |

The round version is the app icon because its white disc keeps the navy strokes visible on a dark
taskbar; the transparent one disappears there. `cadcraft-1024.png` is the logo at 984 px with a 20 px
margin, `cadcraft-macos-512.png` at 410 px with a 51 px margin (Apple's grid), and the other sizes are
Lanczos downscales of `cadcraft-1024.png`. The `.ico` holds 16, 20, 24, 32, 40, 48, 64, 128 and 256 px.

After a new logo: replace the two masters, regenerate the sizes (`packaging/icons.sh` on macOS), run
`packaging/windows/installer/art.py cad "<Ucad tach nen.png>"`, and update the hashes above.
