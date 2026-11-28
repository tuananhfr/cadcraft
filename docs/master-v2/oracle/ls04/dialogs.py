"""LS-04 dialogs: what each DCL dialog showed in UbotCAD (D lines of NAME.ub.txt) against what
AutoCAD 2025 showed (NAME.events.txt written by gui.ps1), when both were answered OK.

python -I dialogs.py DIR  -> DIR/dialogs.csv and the differences on stdout.
Edit boxes, toggles and radio buttons, popup lists and list boxes are compared in layout order
(Windows creates a DCL dialog's controls in that order).
"""
import csv
import re
import sys
from pathlib import Path


def ub_dialogs(path):
    out = []
    for line in path.read_text(encoding="utf-8").splitlines():
        if line.startswith("D "):
            parts = line[2:].split("|")
            tiles = []
            for p in parts[2:]:
                kind, _, kv = p.partition(" ")
                key, _, value = kv.partition("=")
                tiles.append((kind, key, value))
            out.append({"name": parts[0], "label": parts[1] if len(parts) > 1 else "", "tiles": tiles})
    return out


def acad_dialogs(path):
    out = []
    cur = None
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        m = re.match(r'DIALOG \d+ "(.*)" at', line)
        if m:
            cur = {"label": m.group(1), "controls": []}
            out.append(cur)
            continue
        if line.startswith(("PRESS", "WINDOWS", "BEFORE-CMD", "#KILLED")):
            cur = None
            continue
        if cur is not None and "|" in line:
            f = line.split("|")
            cls, style, visible, text = f[0], int(f[2], 16), f[3] == "1", f[4]
            extra = {k: v for k, _, v in (x.partition("=") for x in f[5:]) if k in ("check", "sel", "n")}
            items = [x for x in f[5:] if not re.match(r"^(check|sel|n)=", x)]
            cur["controls"].append({"cls": cls, "style": style, "visible": visible, "text": text, **extra, "items": items})
    return out


def acad_values(d):
    """(kind, value) of each control a tile maps to, in creation order."""
    vals = []
    for c in d["controls"]:
        bs = c["style"] & 0xF
        if c["cls"] == "Edit":
            vals.append(("edit_box", c["text"]))
        elif c["cls"] == "Button" and bs in (2, 3, 5, 6):
            vals.append(("toggle", c.get("check", "")))
        elif c["cls"] == "Button" and bs in (4, 9):
            vals.append(("radio_button", c.get("check", "")))
        elif c["cls"] == "ComboBox":
            i = int(c.get("sel", "-1"))
            vals.append(("popup_list", f"{i}:{c['items'][i] if 0 <= i < len(c['items']) else ''}"))
        elif c["cls"] == "ListBox":
            i = int(c.get("sel", "-1"))
            vals.append(("list_box", f"{i}:{c['items'][i] if 0 <= i < len(c['items']) else ''}"))
    return vals


def same_value(kind, u, a):
    if kind in ("toggle", "radio_button"):
        return (u.strip() or "0") == (a.strip() or "0")
    if kind in ("popup_list", "list_box"):
        # UbotCAD's "" (nothing chosen) is AutoCAD's -1.
        return u.split(":", 1)[0].strip() in (a.split(":", 1)[0], "" if a.startswith("-1") else "#") or u == a
    return u == a


def main():
    d = Path(sys.argv[1])
    rows = []
    for f in sorted(d.glob("*.events.txt")):
        name = f.name[: -len(".events.txt")]
        u = ub_dialogs(d / f"{name}.ub.txt") if (d / f"{name}.ub.txt").exists() else []
        a = acad_dialogs(f)
        notes = []
        if len(u) != len(a):
            notes.append(f"dialogs: UbotCAD {len(u)}, AutoCAD {len(a)}")
        for i, (ud, ad) in enumerate(zip(u, a)):
            if ud["label"] != ad["label"]:
                notes.append(f"#{i + 1} title: {ud['label']!r} / {ad['label']!r}")
            av = acad_values(ad)
            ut = ud["tiles"]
            if [k for k, _, _ in ut] != [k for k, _ in av]:
                notes.append(f"#{i + 1} tiles: UbotCAD {[k for k, _, _ in ut]} / AutoCAD {[k for k, _ in av]}")
            for (kind, key, uv), (_, acv) in zip(ut, av):
                if not same_value(kind, uv, acv):
                    notes.append(f"#{i + 1} {key}: {uv!r} / {acv!r}")
        rows.append({"command": name, "dialogs": f"{len(u)}/{len(a)}", "result": "SAME" if not notes else "DIFF", "notes": " ; ".join(notes)})
        if notes:
            print(name, "\n  " + "\n  ".join(notes))
    with open(d / "dialogs.csv", "w", newline="", encoding="utf-8") as fh:
        w = csv.DictWriter(fh, fieldnames=["command", "dialogs", "result", "notes"])
        w.writeheader()
        w.writerows(rows)
    print({r["result"]: sum(1 for x in rows if x["result"] == r["result"]) for r in rows})


if __name__ == "__main__":
    main()
