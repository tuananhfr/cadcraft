# Asset attribution

Every non-code asset in this repository (images, icons, fonts, example drawings, presets) is listed
here with its author, source and licence. `cargo xtask assets` (part of `cargo xtask ci`) fails if
an asset file is missing from this table.

**Policy (mandatory):** CADCraft contains **no Autodesk, Adobe or Avid iconography, images,
artwork, fonts, hatch patterns, linetypes, templates or presets.** Every asset is original work by
CADCraft contributors or third-party material under an open licence (OSI open source, public domain
/ CC0, or Creative Commons that allows redistribution). Screenshots of Autodesk software are never
committed. Font files are not added here: shared fonts live in
[storytold/craft-fonts](https://github.com/storytold/craft-fonts), an optional build input.

Generated-in-code assets are original and have no file to list:
- the UI icon set (`crates/ui-egui/src/icons.rs`);
- the "CADCraft Stroke" single-stroke drafting font (`crates/fonts/src/stroke.rs`);
- the standard linetype and hatch-pattern libraries (`crates/doc/src/library.rs`; industry-common
  names, our own dash/spacing values);
- the colour index palette, generated from its structure (`crates/color/src/lib.rs`);
- the sample drawings (`crates/engine/src/sample.rs`).

| Asset | Author | Source | Licence | Notes |
|---|---|---|---|---|
| `assets/app-icon/hicolor/128x128/apps/ai.storyteller.cadcraft.png` | PI Holding (mark); UbotCAD contributors (resizing) | Approved UbotCAD logo, 2026-10-29; provenance and master hashes in `assets/app-icon/SOURCE.md` | PI Holding / UbotCAD mark, all rights reserved; excluded from the code licence | Linux hicolor icon |
| `assets/app-icon/hicolor/16x16/apps/ai.storyteller.cadcraft.png` | PI Holding (mark); UbotCAD contributors (resizing) | Approved UbotCAD logo, 2026-10-29; provenance and master hashes in `assets/app-icon/SOURCE.md` | PI Holding / UbotCAD mark, all rights reserved; excluded from the code licence | Linux hicolor icon |
| `assets/app-icon/hicolor/24x24/apps/ai.storyteller.cadcraft.png` | PI Holding (mark); UbotCAD contributors (resizing) | Approved UbotCAD logo, 2026-10-29; provenance and master hashes in `assets/app-icon/SOURCE.md` | PI Holding / UbotCAD mark, all rights reserved; excluded from the code licence | Linux hicolor icon |
| `assets/app-icon/hicolor/256x256/apps/ai.storyteller.cadcraft.png` | PI Holding (mark); UbotCAD contributors (resizing) | Approved UbotCAD logo, 2026-10-29; provenance and master hashes in `assets/app-icon/SOURCE.md` | PI Holding / UbotCAD mark, all rights reserved; excluded from the code licence | Linux hicolor icon |
| `assets/app-icon/hicolor/32x32/apps/ai.storyteller.cadcraft.png` | PI Holding (mark); UbotCAD contributors (resizing) | Approved UbotCAD logo, 2026-10-29; provenance and master hashes in `assets/app-icon/SOURCE.md` | PI Holding / UbotCAD mark, all rights reserved; excluded from the code licence | Linux hicolor icon |
| `assets/app-icon/hicolor/48x48/apps/ai.storyteller.cadcraft.png` | PI Holding (mark); UbotCAD contributors (resizing) | Approved UbotCAD logo, 2026-10-29; provenance and master hashes in `assets/app-icon/SOURCE.md` | PI Holding / UbotCAD mark, all rights reserved; excluded from the code licence | Linux hicolor icon |
| `assets/app-icon/hicolor/512x512/apps/ai.storyteller.cadcraft.png` | PI Holding (mark); UbotCAD contributors (resizing) | Approved UbotCAD logo, 2026-10-29; provenance and master hashes in `assets/app-icon/SOURCE.md` | PI Holding / UbotCAD mark, all rights reserved; excluded from the code licence | Linux hicolor icon |
| `assets/app-icon/hicolor/64x64/apps/ai.storyteller.cadcraft.png` | PI Holding (mark); UbotCAD contributors (resizing) | Approved UbotCAD logo, 2026-10-29; provenance and master hashes in `assets/app-icon/SOURCE.md` | PI Holding / UbotCAD mark, all rights reserved; excluded from the code licence | Linux hicolor icon |
| `assets/app-icon/cadcraft.icns` | PI Holding (mark); UbotCAD contributors (resizing) | Approved UbotCAD logo, 2026-10-29; provenance and master hashes in `assets/app-icon/SOURCE.md` | PI Holding / UbotCAD mark, all rights reserved; excluded from the code licence | macOS icon |
| `assets/app-icon/cadcraft.ico` | PI Holding (mark); UbotCAD contributors (resizing) | Approved UbotCAD logo, 2026-10-29; provenance and master hashes in `assets/app-icon/SOURCE.md` | PI Holding / UbotCAD mark, all rights reserved; excluded from the code licence | Windows icon |
| `assets/app-icon/cadcraft-64.png` | PI Holding (mark); UbotCAD contributors (resizing) | Approved UbotCAD logo, 2026-10-29; provenance and master hashes in `assets/app-icon/SOURCE.md` | PI Holding / UbotCAD mark, all rights reserved; excluded from the code licence |  |
| `assets/app-icon/cadcraft-256.png` | PI Holding (mark); UbotCAD contributors (resizing) | Approved UbotCAD logo, 2026-10-29; provenance and master hashes in `assets/app-icon/SOURCE.md` | PI Holding / UbotCAD mark, all rights reserved; excluded from the code licence |  |
| `assets/app-icon/cadcraft-1024.png` | PI Holding (mark); UbotCAD contributors (resizing) | Approved UbotCAD logo, 2026-10-29; provenance and master hashes in `assets/app-icon/SOURCE.md` | PI Holding / UbotCAD mark, all rights reserved; excluded from the code licence |  |
| `assets/app-icon/cadcraft-macos-512.png` | PI Holding (mark); UbotCAD contributors (resizing) | Approved UbotCAD logo, 2026-10-29; provenance and master hashes in `assets/app-icon/SOURCE.md` | PI Holding / UbotCAD mark, all rights reserved; excluded from the code licence |  |
| `packaging/macos/dmg/background.svg` | @XusBadia | original work for this repository (2026-10-08), "CADCraft macOS DMG window background"; derived from the CADCraft app icon (`assets/app-icon/`, referenced via `<image>`, not copied); text is outlined Inter / JetBrains Mono glyph paths (OFL fonts the project already uses); no third-party material modified | MIT OR Apache-2.0 (same as the code: `LICENSE-MIT`, `LICENSE-APACHE`) | Finder window background of the macOS DMG; `packaging/macos/dmg/generate.py` renders it to `background.tiff` (see `packaging/macos/dmg/README.md`) |
| `packaging/macos/dmg/background.tiff` | @XusBadia | Rendered from `packaging/macos/dmg/background.svg` by `packaging/macos/dmg/generate.py` | MIT OR Apache-2.0 (same as the code: `LICENSE-MIT`, `LICENSE-APACHE`) | 1x + 2x HiDPI TIFF for the macOS DMG window; includes the app icon (see its row) and LittleCMS's built-in sRGB profile ("No copyright, use freely") |
| `examples/apartment.dxf` | CADCraft contributors | sample drawing made with cadcraft-cli commands | MIT OR Apache-2.0 | Original |
| `docs/images/ui-apartment.png` | CADCraft contributors | screenshot of CADCraft itself (examples/apartment.dxf) | MIT OR Apache-2.0 | Original; no Autodesk UI |
| `docs/images/ui-layout.png` | CADCraft contributors | screenshot of CADCraft itself (a layout of examples/apartment.dxf) | MIT OR Apache-2.0 | Original; no Autodesk UI |
| `docs/images/ui-bracket.png` | CADCraft contributors | screenshot of CADCraft itself (sample drawing generated in code) | MIT OR Apache-2.0 | Original; no Autodesk UI |

| `assets/app-icon/SOURCE.md` | UbotCAD contributors | Original provenance documentation for the approved PI Holding / UbotCAD masters | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`); documents, but does not license, the marks | Master names, hashes and resize instructions |
| `packaging/windows/installer/panel.bmp` | PI Holding (mark); UbotCAD contributors (composition) | Generated by `packaging/windows/installer/art.py cad` from the approved transparent UbotCAD master; see `assets/app-icon/SOURCE.md` | Original artwork: MIT OR Apache-2.0; PI Holding / UbotCAD mark excluded from the code licence | Setup wizard panel; no font file redistributed |
| `packaging/windows/installer/check.bmp` | UbotCAD contributors | Original circle and check geometry drawn by `packaging/windows/installer/art.py::badge` | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | Setup feature bullet |
| `packaging/windows/installer/done.bmp` | UbotCAD contributors | Original success badge drawn by `packaging/windows/installer/art.py::badge` | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | Setup completion badge |
| `packaging/windows/installer/warn.bmp` | UbotCAD contributors | Original warning geometry drawn by `packaging/windows/installer/art.py::badge` | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | Setup warning badge |
| `packaging/windows/installer/warn.ico` | UbotCAD contributors | Original circle and exclamation geometry drawn by `packaging/windows/installer/art.py::warn_icon` | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | Setup error icon |

## Interface translations

| Asset | Author | Source | Licence | Notes |
|---|---|---|---|---|
| `crates/ui-egui/src/i18n/uk.tsv` | @dmatviichuk | Original Ukrainian translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied |
| `crates/ui-egui/src/i18n/de.tsv` | the CADCraft contributors | Original German translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied |
| `crates/ui-egui/src/i18n/es.tsv` | @PedroGuille | Original Spanish translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied |
| `crates/ui-egui/src/i18n/pt_br.tsv` | @WladmirJunior | Original Brazilian Portuguese translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied |
| `crates/ui-egui/src/i18n/cs.tsv` | @Losminek (AI-assisted) | Original Czech translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied |
| `crates/ui-egui/src/i18n/ru.tsv` | @pechnikov2026-star | Original Russian translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied |
| `crates/ui-egui/src/i18n/fr.tsv` | @pechnikov2026-star | Original French translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied |
| `crates/ui-egui/src/i18n/zh.tsv` | @mayloglog | Original Simplified Chinese translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied |
| `crates/ui-egui/src/i18n/sv.tsv` | Erik Holmbom (@holmbom) with Claude Code (AI-assisted) | Original Swedish translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied; terminology and the running app reviewed by a native speaker |
| `crates/ui-egui/src/i18n/it.tsv` | Emanuele Bottelli (AI-assisted) | Original Italian translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied |
| `crates/ui-egui/src/i18n/ko.tsv` | @huk082 (AI-assisted) | Original Korean translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied; no font assets added |
| `crates/ui-egui/src/i18n/ar.tsv` | @hasan-sdaif | Original Arabic translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied |
| `crates/ui-egui/src/i18n/vi.tsv`, `vi_glossary.tsv` | the UbotCAD contributors | Original Vietnamese translations and CAD terminology from CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied; native review pending (user/LPC); no font assets added |
| `crates/ui-egui/src/i18n/hu.tsv` | @Skaywalker | Original Hungarian translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied |
| `crates/ui-egui/src/i18n/tr.tsv` | @ogzhnklvz (AI-assisted) | Original Turkish translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied; written from the English strings, no other catalog used as a source; the running app reviewed by a native speaker |
| `crates/ui-egui/src/i18n/el.tsv` | @Camthalion77 with ChatGPT (AI-assisted) | Original Greek translations of CADCraft English strings | MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`) | No proprietary localization resources copied; independent native proofreading pending |
