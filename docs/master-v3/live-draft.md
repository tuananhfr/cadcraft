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
  otherwise `draft_decided {decision: "stale", draft: <the draft now>}` and nothing changes.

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
