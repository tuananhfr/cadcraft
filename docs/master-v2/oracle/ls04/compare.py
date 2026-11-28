"""LS-04: compare each LPC command's UbotCAD run (NAME.ub.txt) with AutoCAD's replay (NAME.acad.txt).

python -I compare.py DIR [--gui]  -> DIR/ls04.csv and a summary on stdout.
--gui: AutoCAD ran with its GUI (gui.ps1) and its DCL dialogs were answered OK, as UbotCAD's
were: a command with a dialog is compared like the others.
"""
import csv
import re
import sys
from collections import Counter
from pathlib import Path


def norm(s):
    return re.sub(r"\s+", " ", s).strip()


def defpoints(line):
    """A new UbotCAD drawing has the layer Defpoints; AutoCAD makes it with the first dimension.
    Layers named after it (An_Defpoints, made by AN/SG for every layer) follow."""
    return line.startswith("#L ") and line.split()[1].lower().endswith("defpoints")


def ub(path):
    steps, log, dump, looped = [], [], [], False
    mode = "steps"
    prompt = None
    for line in path.read_text(encoding="utf-8").splitlines():
        if line == "#LOOP":
            looped = True
        elif line == "#LOG":
            mode = "log"
        elif line.startswith("#DUMP"):
            mode = "dump"
            rest = line[len("#DUMP"):]
            if rest:
                dump.append(rest)
        elif mode == "steps" and line.startswith("P "):
            prompt = line[2:]
        elif mode == "steps" and line.startswith("A "):
            steps.append((prompt, line[2:]))
        elif mode == "steps" and line == "A":
            steps.append((prompt, ""))
        elif mode == "log":
            log.append(line)
        elif mode == "dump":
            dump.append(line)
    entities = [l for l in dump if l.startswith(("#E ", "#L ", "#B ")) and not defpoints(l)]
    return steps, log, entities, looped, dump


def acad(path):
    t = path.read_text(encoding="utf-8", errors="replace")
    i = t.find("\n#AFTER")
    run = t[:i] if i >= 0 else t
    after = t[i:] if i >= 0 else ""
    entities = [l.strip() for l in after.splitlines() if l.strip().startswith(("#E ", "#L ", "#B ")) and not defpoints(l.strip())]
    # The dump's own line taken as an answer: AutoCAD asked for more (or other) input than
    # UbotCAD did. What it was asking is the prompt the line landed on.
    waiting = ""
    if "#END" not in t:
        j = t.find(r'(princ "\n#AFTER")')
        before = t[:j].splitlines() if j >= 0 else t.splitlines()[-3:]
        waiting = norm(" ".join(before[-2:]))[-160:]
    return run, entities, "#KILLED" in t, waiting


# Rows where accoreconsole, not UbotCAD, is the difference (checked by hand, see README).
ENV = {
    "AR1": "accoreconsole runs the pre-2012 ARRAY (Rectangular/Polar, rows, columns) the routine was written for; AutoCAD's ARRAY asks the associative array's prompts, as UbotCAD does",
    "C1": "direct distance: the routine gives COPY a number for its second point, which goes along the cursor; accoreconsole has no cursor (Point or option keyword required)",
    "M1": "direct distance for MOVE's second point (no cursor in accoreconsole)",
    "S1": "direct distance for STRETCH's second point (no cursor in accoreconsole)",
    "WQ": "direct distance for LINE's next point (no cursor in accoreconsole)",
    "R": "the routine sends \"\" after ZOOM: AutoCAD repeats the routine (Unknown command) and the script stops; same drawing",
    "ZA": "same as R",
    "ZE": "same as R",
}

# An input AutoCAD refused, as the last thing it printed.
REFUSED = re.compile(r"(Requires|Invalid|must be|keyword required|Unable to|Cannot find|not found)[^\n]*\.?\s*$")

ERR = re.compile(r"; error:.*|Cannot invoke \(command\) from \*error\*.*|\*Cancel\*")


def main():
    d = Path(sys.argv[1])
    gui = "--gui" in sys.argv[2:]
    rows = []
    for f in sorted(d.glob("*.ub.txt")):
        name = f.name[: -len(".ub.txt")]
        steps, log, ue, looped, rawdump = ub(f)
        a = d / f"{name}.acad.txt"
        if not a.exists():
            rows.append({"command": name, "result": "NO-ACAD"})
            continue
        run, ae, killed, waiting = acad(a)
        ub_err = sorted(set(m.group(0) for l in log for m in [ERR.search(l)] if m))
        ac_err = sorted(set(m.group(0) for m in ERR.finditer(run)))
        dialog = not gui and any(p == "<dialog>" for p, _ in steps)
        ub_stopped = any("Function cancelled" in l or l.startswith(("#HANDLED", "; error:", "Error:")) for l in log)
        ac_stopped = "Cannot invoke (command) from *error*" in run or "; error:" in run or bool(REFUSED.search(run.rstrip()))
        loop_prompt = norm(steps[-1][0] or "").rstrip(":").strip() if looped and steps else ""
        flat = norm(run)
        missing = [p for p, _ in steps if p and p != "<dialog>" and norm(p) and norm(p).rstrip(":").strip() not in flat]
        same_objects = Counter(ue) == Counter(ae)
        only_ub = list((Counter(ue) - Counter(ae)).elements())
        only_ac = list((Counter(ae) - Counter(ue)).elements())
        if not ue:
            result = "UB-DUMP-FAILED"
        elif dialog:
            result = "DIALOG"
        elif gui and killed and ub_stopped and ac_stopped:
            # AutoCAD with its GUI drops the rest of a script when a routine fails, so there is
            # no dump: both stopped the routine at the same place.
            result = "SAME-CANCELLED"
        elif killed:
            result = "ACAD-HUNG"
        elif waiting.endswith("Function cancelled") and any("Function cancelled" in l for l in log):
            # Both stopped the routine at the same refused input; accoreconsole then hangs, so
            # there is no AutoCAD dump to compare.
            result = "SAME-CANCELLED"
        elif waiting and loop_prompt and norm(run).count(loop_prompt) >= 12:
            # Both asked the same prompt over and over (the scripted answer was a big count).
            result = "SAME-LOOP"
        elif "Access Violation" in run:
            # AutoCAD itself crashed: nothing to compare.
            result = "ACAD-CRASH"
        elif waiting and ub_stopped and ac_stopped and "Can't reenter LISP" not in run:
            # Both stopped the routine at a refused input or in its *error* (AutoCAD 2025 refuses
            # the handler's (command): "Cannot invoke (command) from *error*").
            result = "SAME-CANCELLED"
        elif name in ENV:
            result = "ENV"
        elif waiting:
            result = "DESYNC"
        elif same_objects and not missing and bool(ub_err) == bool(ac_err):
            result = "SAME"
        elif same_objects and not missing:
            result = "SAME-OBJECTS-ERR-DIFF"
        elif same_objects:
            result = "SAME-OBJECTS-PROMPT-DIFF"
        else:
            result = "DIFF"
        rows.append({
            "command": name,
            "result": result,
            "inputs": len(steps),
            "looped": looped,
            "ub_errors": " / ".join(ub_err),
            "acad_errors": " / ".join(ac_err),
            "prompts_missing_in_acad": " / ".join(missing[:3]),
            "acad_waiting": waiting,
            "only_ubotcad": " ; ".join(only_ub[:3]),
            "only_autocad": " ; ".join(only_ac[:3]),
            "n_only_ub": len(only_ub),
            "n_only_ac": len(only_ac),
            "note": ENV.get(name, "") if result == "ENV" else "",
        })
    keys = ["command", "result", "inputs", "looped", "ub_errors", "acad_errors", "prompts_missing_in_acad", "acad_waiting", "n_only_ub", "n_only_ac", "only_ubotcad", "only_autocad", "note"]
    with open(d / "ls04.csv", "w", newline="", encoding="utf-8") as fh:
        w = csv.DictWriter(fh, fieldnames=keys)
        w.writeheader()
        for r in rows:
            w.writerow({k: r.get(k, "") for k in keys})
    print(Counter(r["result"] for r in rows))


if __name__ == "__main__":
    main()
