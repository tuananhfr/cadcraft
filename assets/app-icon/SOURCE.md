# UbotCAD logo

The icons here are resized, never redrawn, from the official UbotCAD logo files (PI Holding brand set,
`logoubocad`, 2026-10-29), following "Bộ 01 – PI Desktop Installer & Brand Standard V2.0", INS-001.

| Used for | Source file | SHA-256 |
| --- | --- | --- |
| App icon: `cadcraft-1024.png` (and every size, `.ico`, `.icns`, `hicolor/`) | `Ubot Cad nen trang-01.png` (white rounded square, logo set `logo chuan hoa 10112026`) | `e19f0d8c62c2e623d94c7bb8fd49aaafbd7f7298bd2b74e131889f43204ad819` |
| Setup wizard panel (`packaging/windows/installer/panel.bmp`) | `Ucad tach nen.png` (transparent) | `d76d39a920c8c18e012625a00bdea8f6f9d4dae5163965c5d8260100709a94d5` |

The standardised white rounded square (logo set of 10/11/2026) is the app icon since 0.10.33 (23/11/2026, the user's
request; 0.10.32 had `Ucad nen vuong-01.png`, earlier ones the round logo): its white square keeps the navy strokes visible on a dark taskbar; the transparent one disappears there. `cadcraft-1024.png`
is the whole square, edge to edge, `cadcraft-macos-512.png` the square at 410 px with a 51 px margin (Apple's grid),
`cadcraft.icns` at 824 of 1024 px, and the other sizes are Lanczos downscales of `cadcraft-1024.png`. The `.ico` holds 16, 20, 24, 32, 40, 48, 64, 128 and 256 px.

After a new logo: replace the two masters, regenerate the sizes (`packaging/icons.sh` on macOS), run
`packaging/windows/installer/art.py cad "<Ucad tach nen.png>"`, and update the hashes above.
