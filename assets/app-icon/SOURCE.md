# UbotCAD logo

The icons here are resized, never redrawn, from the official UbotCAD logo files (PI Holding brand set,
`logoubocad`, 2026-10-29), following "Bộ 01 – PI Desktop Installer & Brand Standard V2.0", INS-001.

| Used for | Source file | SHA-256 |
| --- | --- | --- |
| App icon: `cadcraft-1024.png` (and every size, `.ico`, `.icns`, `hicolor/`) | `Ucad nen vuong-01.png` (white square background) | `ac4f8afcefae7ded16e42d628e8fe81c638074160b457448512cdfc6977e6921` |
| Setup wizard panel (`packaging/windows/installer/panel.bmp`) | `Ucad tach nen.png` (transparent) | `d76d39a920c8c18e012625a00bdea8f6f9d4dae5163965c5d8260100709a94d5` |

The square version is the app icon (23/11/2026, back from the round one at the user's request): its white
square keeps the navy strokes visible on a dark taskbar; the transparent one disappears there. `cadcraft-1024.png`
is the whole square, edge to edge, `cadcraft-macos-512.png` the square at 410 px with a 51 px margin (Apple's grid),
`cadcraft.icns` at 824 of 1024 px, and the other sizes are Lanczos downscales of `cadcraft-1024.png`. The `.ico` holds 16, 20, 24, 32, 40, 48, 64, 128 and 256 px.

After a new logo: replace the two masters, regenerate the sizes (`packaging/icons.sh` on macOS), run
`packaging/windows/installer/art.py cad "<Ucad tach nen.png>"`, and update the hashes above.
