# Live Draft v1 in UbotCAD

UbotBuild Master V3 §25 (ADR-V3-01), pi-core's `docs/superpowers/specs/2026-12-11-v3-command-contract-design.md` §2 and
decisions D-V3-6 / D-V3-7. A pi-core agent turn's writes stay a draft until a person applies or rejects it. Only a
protocol-4+ window speaks it; a request without `draft` (older pi-core, or the org's `live.draft_v1` off) runs as before.

## Where it lives

| Part | Where |
|---|---|
| `preview_hash`, canonical JSON, report (`draft` frame body, Vietnamese summary), `idem` ledger, audit hash chain | `crates/engine/src/live_draft.rs`; golden vectors `crates/engine/tests/live_draft_preview_hash.rs` + `tests/data/preview-hash-vectors.json` (byte copy of pi-core's) |
| Drawing revision as pi-core sees it (moved from the app runner) | `crates/ui-egui/src/ai_draft/revision.rs`, `CadApp::drawing_revision` |
| Draft on the AI turn (`AiTurn::draft`), decisions, bar, save/close/exit question, UI commands `ui.aidraft.apply` / `ui.aidraft.reject` | `crates/ui-egui/src/ai_draft.rs` (+ `closing.rs`, `menus.rs`, `canvas.rs`, `assistant/review.rs`) |
| Frames (`hello.draft`, `req.draft`, `res.replayed`, `draft_pending` / `stale_revision`, `turn_end.draft`, `draft_decide`, `draft`, `draft_decided`) | `apps/cadcraft/src/picore/protocol.rs`, `socket.rs` |
| Gate, ledger record, proposals, decisions | `apps/cadcraft/src/picore/runner/draft.rs`, wired in `runner.rs` and `mod.rs` |
| Ledger and audit files | `apps/cadcraft/src/picore/drafts.rs` |

## Behaviour

- **hello**: protocol 4+ says `"draft": 1`.
- **Turn and run**: a draft is the app's AI turn on a tab, keyed as before by the root chat (`req.turn`), and named to
  pi-core by the root chat's run (`req.draft.turn`). `turn_end` names the chat; the app maps it to the run it saw. A
  check (`req.check`) never drafts.
- **Gate** (a write: `command_line`, `script`, an `execute` that records undo): (a) `idem` in the drawing's ledger →
  the recorded `res` with this request's id and `replayed: true`, nothing runs; (b) another run's draft of this
  drawing that changed something is undecided (also for a write without `draft`) → `draft_pending`; (c) `base` given
  and not the drawing's revision now → `stale_revision`. Refusals carry the numeric `revision` now. Reads are never
  refused. Only writes that ran are recorded.
- **Revision**: every reply to a request with `draft` carries the numeric `revision` (protocol 4 and 5 too).
- **turn_end with `draft: 1`**: the turn's undo group closes as before; for each drawing the run wrote, a `draft`
  frame: `{turn, model: <tab id>, empty: true}` or `{turn, model, base_revision, revision, counts, ids (≤ 200 each,
  sorted), truncated, preview_hash, summary}` (revisions as decimal strings). The draft then waits on the person.
  Without `draft: 1` the turn ends exactly as before (Keep / Discard card, legacy `discarded`).
- **A lost turn_end**: another run of the same chat writing on the drawing ends the earlier run's turn and proposes its
  draft; the new write is refused `draft_pending`. A dropped link ends open turns; the reconnect proposes the drafts
  pi-core has not seen as they are; the same run may go on writing into its draft.
- **Decide in the window**: the bar over the drawing ("Bản nháp AI · N thay đổi", Áp dụng / Từ chối), the assistant
  panel's turn card, or the question before Save / Save As / Close / Close All / Exit. All run `ui.aidraft.apply` /
  `ui.aidraft.reject {tab?}` (UI commands; pi-core can never run them). Apply: the turn stays the ordinary undo step it
  is. Reject: the AI's objects are taken back, the person's edits stay (`ai.discard` semantics). pi-core gets
  `draft_decided {turn, decision, preview_hash, revision, by: "app"}`, preceded by a fresh `draft` frame when the
  person changed the drawing since the last proposal; never the legacy `discarded`.
- **draft_decide** from pi-core: decided (`by: "chat"`) when its `preview_hash` is a draft of that run as it is now;
  otherwise `draft_decided {decision: "stale", draft: <the draft now>}` and nothing changes (AI Draft v2: no such draft,
  or one that cannot be decided now, is `blocked`, below).

## Records on disk

Per drawing, under the drawing key (`doc.agent.key`, kept in the drawing's file):

```
%APPDATA%\UbotCAD\picore\drafts\<drawing key>\ledger.json   (idem -> recorded reply; last 1000 keys or 7 days)
%APPDATA%\UbotCAD\picore\drafts\<drawing key>\audit.jsonl   (append-only, one JSON object per line)
```

The base folder is UbotCAD's settings folder (`CADCRAFT_CONFIG_DIR` when set; `~/Library/Application Support/UbotCAD`
on macOS, `$XDG_CONFIG_HOME/ubotcad` elsewhere). The ledger is written whole through a temporary file; a reply over
8 KiB is kept as a note that the call ran. Audit lines: `{ts, kind, turn, idem?, tool?, outcome?, preview_hash?,
decision?, by?, prev}` with `kind` `command` (outcome `ok`, `tool_error`, `replayed`, `draft_pending`,
`stale_revision`), `draft.proposed`, `draft.applied`, `draft.rejected`, `draft.stale`; `ts` in ms since 1970; `prev` the
SHA-256 hex of the previous line as written (`""` for the first). No call parameters are written.

## AI Draft v2 (V3-2)

pi-core's `docs/superpowers/specs/2026-12-12-v3-ai-draft-ux-design.md` (ADR-V3-02) §1–§2. Every new field is optional:
a Live Draft v1 peer reads the frames as before; `preview_hash` and its golden vectors are unchanged.

### Wire

- `draft_decide` may carry `model` (the tab id of the `draft` frame). A draft of that run on another tab, or a `model`
  that is not a string, is no draft: `blocked` / `no_draft`.
- `draft_decided` answering a `draft_decide` echoes its `id` (every decision: apply, reject, stale, blocked).
- `applied {added, changed, removed}` after "Áp dụng phần đã chọn" in the window: the changes that reached the drawing,
  what the dependency closure kept included. A whole apply or reject has none.
- `decision: "blocked"` with `reason`, nothing changed and the draft as it was (audit `draft.blocked`, outcome the
  reason): `no_draft` (no undecided draft of that run, on that tab; v1 answered `stale` without `draft`), `busy` (the
  run still writes into it: no `turn_end` since; a reject while a command or routine runs on that tab, the Block Editor
  holds its drawing or another AI turn draws there), `person_edited` (a reject when the person changed one of the AI's
  objects after it: the window asks first, the chat cannot, so the person decides in the window). Applying is never
  `person_edited`: it changes nothing.
- `stale` (with `draft`) is a hash mismatch only.
- No `quantities`: UbotCAD drafts (the ADR's n/a).
- Audit `draft.applied` of a partial apply has outcome `partial`.

### Scope (partial apply)

`engine::live_draft::scope`: each model-space object the draft added, changed or removed is an `Item` (handle, mark,
entity type). What binds objects in the engine's model: an associative dimension's definition points (`DimAssoc`, and
the other line of an intersection) and an associative hatch's boundary objects (`HatchLoop::sources`). One relation,
"keeping X needs keeping Y": an added or changed dimension or hatch needs the draft's addition or change of what it is
bound to; a changed binding and its changed geometry go together both ways; keeping the removal of geometry keeps the
removal or change of what was bound to it. The panel checks what a checked change needs and unchecks what needs an
unchecked one, and says how many it moved; applying closes the kept set again (`Scope::close`) and the status line says
what the closure kept. `Session::ai_turn_apply_part` takes the rest back as one undo step "Apply Part of AI Draft"
(an added object removed, a changed or removed one put back as the turn found it; the person's own edits stay). Block
definitions, layers in use, styles and other tables stay as the draft left them, so a kept insert always has its block;
a group follows its members (those taken back leave it, those put back return, a group the draft made and left empty
goes). Keeping all is Apply, none Reject.

### Window

- Marks (`canvas/ai_draft_marks.rs`) on the tab in view once the turn ended: added in green with a solid line, changed
  amber dashed, removed a faint red dashed ghost from the draft's base; each with a badge carrying its sign (+ ~ −, at
  most 400) and a legend in words at the lower left (`Tokens::draft_*`, darker on a light drawing area). The v1 turn
  highlight leaves such a draft to them.
- Panel "Bản nháp AI" (`ai_draft/panel.rs`) at the right of the drawing, under the ViewCube: counts, Trước / Sau, a check
  box per kind of object (entity nouns through the catalogue, with + ~ − counts) and per change, all on; "Áp dụng phần
  đã chọn" and Từ chối. ✕ closes it for that draft; the bar's "Chi tiết" opens it again. A row's click selects its object
  (the tab's own selection: a selection on the canvas lights the rows of the same handles) and zooms to it
  (`drawing.goto`); a removed object's row stays lit and the view zooms to its ghost.
- Trước / Sau: `Session::draft_before` names the tab; the canvas draws the draft's base (`TurnLedger::base`) in its
  place. Every content-changing command, grip edit and undo / redo on that tab is refused meanwhile (the edit gate,
  `licence::BEFORE_SHOWN`). Every decision, the window's or the chat's, goes back to Sau.
- UI commands: `ui.aidraft.apply_selected {tab?, keep?: [hex]}`, `ui.aidraft.before {tab?, on?}`,
  `ui.aidraft.panel {tab?, open?}` (pi-core can never run them).
