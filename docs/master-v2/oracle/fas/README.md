# FAS oracle

`t1.lsp`, `t2.lsp`, `t3.lsp` are test routines written for UbotCAD. AutoCAD 2025 compiles them
(`c2.scr`, `c3.scr`: `vlisp-compile` in the 'st, 'lsm and 'lsa modes) to the files in
`crates/engine/tests/data/fas`, and `r2.scr` prints what the source and each compiled file give;
`tests/lisp_fas.rs` expects the same values from UbotCAD.

```powershell
& "C:\Program Files\Autodesk\AutoCAD 2025\accoreconsole.exe" /s c2.scr /l en-US
& "C:\Program Files\Autodesk\AutoCAD 2025\accoreconsole.exe" /s r2.scr /l en-US
```

The scripts use absolute paths under `C:/project/erpcons-workspace/fas-oracle`; change them to
where the files are.
