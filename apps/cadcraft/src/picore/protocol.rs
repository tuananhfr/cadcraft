//! Frames of the pi-core device protocol (`picore: 1` to `picore: 4`): one JSON object per
//! WebSocket text frame. Protocol 2 adds the tab in view (`state.view`), a target tab per request
//! (`req.drawing`), the tab a request ran on (`res.drawing`) and the `list_drawings` tool.
//! Protocol 3 adds `turn_end` (an agent turn ended) and tabs opened in the background
//! (`req.background`). Protocol 4 names the window (`hello.window`), says whether it has the focus
//! (`state.active`), and which drawing is in view and what AI drew in it (`view.drawing`, `view.ai`),
//! the chat a request's turn belongs to (`req.turn`), what the user approved for a request
//! (`req.confirm`), how a turn ended (`turn_end.status`), and the user's discard of an AI turn
//! (`discarded`).

use cadcraft_ui_egui::AiDiscard;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const PROTOCOL_1: u32 = 1;
pub const PROTOCOL_2: u32 = 2;
pub const PROTOCOL_3: u32 = 3;
pub const PROTOCOL_4: u32 = 4;
pub const PROTOCOL_LATEST: u32 = PROTOCOL_4;

/// Exact model-facing texts of the pi-core contract.
pub const TIMEOUT_MESSAGE: &str = "The command took longer than 60 s; it may or may not have been applied. Inspect the drawing first.";
pub const NO_DRAWING_MESSAGE: &str = "No drawing is open. Call cad_new or cad_open first.";
pub const BUSY_MESSAGE: &str = "The user is in the middle of a command in UbotCAD; try again in a moment.";
pub const TOO_MANY_MESSAGE: &str = "UbotCAD has too many pi-core requests waiting; try again in a moment.";
pub const BACKGROUND_PROMPT_MESSAGE: &str =
    "The command stopped at a prompt on a drawing the user is not looking at, so it was cancelled. Send the whole command in one cad_command.";

/// The tab the user is looking at: its `DocState::uid` in decimal and its title; from protocol 4
/// also its drawing and what AI drew in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct View {
    pub id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drawing: Option<DrawingRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ai: Option<AiSummary>,
}

impl View {
    /// The view as protocols 2 and 3 know it.
    pub fn without_drawing(&self) -> View {
        View { id: self.id.clone(), title: self.title.clone(), drawing: None, ai: None }
    }
}

/// The drawing in a tab: its key, whether the key is in its file yet, and its file's path hash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DrawingRef {
    pub key: String,
    pub saved: bool,
    #[serde(rename = "pathHash", skip_serializing_if = "Option::is_none")]
    pub path_hash: Option<String>,
}

/// How many objects AI drew in a drawing, and its region names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AiSummary {
    pub objects: usize,
    pub regions: Vec<String>,
}

/// The `error` of a refused request; pi-core maps each to an HTTP-like status.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    NoDrawing,
    OtherTab,
    Busy,
    Timeout,
    BadRequest,
    Internal,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SavedFile {
    pub name: String,
    pub data: String,
}

/// What the app answers to one `req`.
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    /// An MCP `tools/call` result (`{content, isError?}`), with the file of a `save`.
    Done {
        result: Value,
        file: Option<SavedFile>,
    },
    Refused {
        error: ErrorCode,
        message: String,
    },
}

impl Reply {
    pub fn refused(error: ErrorCode, message: impl Into<String>) -> Self {
        Reply::Refused { error, message: message.into() }
    }
}

#[derive(Serialize)]
#[serde(tag = "t", rename_all = "lowercase")]
enum AppFrame<'a> {
    Hello {
        protocol: u32,
        app: &'a str,
        #[serde(rename = "canEdit")]
        can_edit: bool,
        name: &'a str,
        /// Protocol 4 only.
        #[serde(skip_serializing_if = "Option::is_none")]
        window: Option<&'a str>,
    },
    State {
        #[serde(rename = "canEdit")]
        can_edit: bool,
        /// Protocol 4 only.
        #[serde(skip_serializing_if = "Option::is_none")]
        active: Option<bool>,
        /// Absent in protocol 1, `null` in protocol 2 when no drawing is open.
        #[serde(skip_serializing_if = "Option::is_none")]
        view: Option<Option<&'a View>>,
    },
    Res {
        id: &'a str,
        ok: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        result: Option<&'a Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        file: Option<&'a SavedFile>,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<ErrorCode>,
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<&'a str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        drawing: Option<&'a str>,
    },
    /// Protocol 4 only.
    Discarded { session: &'a str, drawing: &'a str, objects: usize, partial: bool },
}

fn encode(frame: &AppFrame) -> String {
    serde_json::to_string(frame).unwrap_or_default()
}

/// `window` goes out only from protocol 4: an older pi-core refuses fields it does not know.
pub fn hello(protocol: u32, app: &str, can_edit: bool, name: &str, window: Option<&str>) -> String {
    encode(&AppFrame::Hello { protocol, app, can_edit, name, window: window.filter(|_| protocol >= PROTOCOL_4) })
}

pub fn state(protocol: u32, can_edit: bool, active: bool, view: Option<&View>) -> String {
    if protocol >= PROTOCOL_4 {
        return encode(&AppFrame::State { can_edit, active: Some(active), view: Some(view) });
    }
    let view = view.map(View::without_drawing);
    encode(&AppFrame::State { can_edit, active: None, view: (protocol >= PROTOCOL_2).then_some(view.as_ref()) })
}

/// `drawing` is the tab the request ran on; only an `ok` reply carries it.
pub fn res(id: &str, reply: &Reply, drawing: Option<&str>) -> String {
    encode(&match reply {
        Reply::Done { result, file } => {
            AppFrame::Res { id, ok: true, result: Some(result), file: file.as_ref(), error: None, message: None, drawing }
        }
        Reply::Refused { error, message } => {
            AppFrame::Res { id, ok: false, result: None, file: None, error: Some(*error), message: Some(message), drawing: None }
        }
    })
}

pub fn discarded(d: &AiDiscard) -> String {
    encode(&AppFrame::Discarded { session: &d.session, drawing: &d.drawing, objects: d.objects, partial: d.partial })
}

/// How a protocol-4 `turn_end` says the run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TurnStatus {
    Completed,
    Aborted,
    Error,
}

/// Characters a `req.turn` may have, as a chat session id from pi-core.
const TURN_CHARS: usize = 128;

/// A `req` from pi-core.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub id: String,
    pub session: String,
    pub tool: String,
    pub arguments: Value,
    /// Protocol 2: the target tab's id; absent means the active tab.
    pub drawing: Option<String>,
    /// Protocol 3, `new_drawing` and `open`: the new tab does not become the active tab.
    pub background: bool,
    /// Protocol 4: the chat the user talks to, whose turn this request is part of (a delegate's
    /// parent); absent means `session`'s own.
    pub turn: Option<String>,
    /// Protocol 4: actions the user approved for this request, e.g. "erase".
    pub confirm: Vec<String>,
}

/// What a server frame asks for.
#[derive(Debug, PartialEq)]
pub enum ServerFrame {
    Request(Request),
    /// A `req` whose id can be answered but whose fields cannot be used.
    BadRequest {
        id: String,
        message: String,
    },
    /// pi-core ends the link: the device was removed, or another window connected with the same token.
    Bye {
        replaced: bool,
    },
    /// Protocol 3: a run of the chat session `session` ended; from protocol 4 with its status.
    TurnEnd {
        session: String,
        status: Option<TurnStatus>,
    },
    /// Not JSON, an unknown `t`, or a `req` without an id: nothing to answer.
    Ignored,
}

pub fn parse(text: &str) -> ServerFrame {
    let Ok(Value::Object(frame)) = serde_json::from_str::<Value>(text) else { return ServerFrame::Ignored };
    match frame.get("t").and_then(Value::as_str) {
        Some("bye") => ServerFrame::Bye { replaced: frame.get("reason").and_then(Value::as_str) == Some("replaced") },
        Some("turn_end") => match frame.get("session").and_then(Value::as_str) {
            // A status this app does not know still ends the turn.
            Some(session) => ServerFrame::TurnEnd {
                session: session.to_owned(),
                status: frame.get("status").and_then(|status| TurnStatus::deserialize(status).ok()),
            },
            None => ServerFrame::Ignored,
        },
        Some("req") => {
            let Some(id) = frame.get("id").and_then(Value::as_str).filter(|id| !id.is_empty()).map(str::to_owned) else {
                return ServerFrame::Ignored;
            };
            let text = |key: &str| frame.get(key).and_then(Value::as_str).map(str::to_owned);
            let (Some(session), Some(tool)) = (text("session"), text("tool")) else {
                return ServerFrame::BadRequest { id, message: "A request needs `session` and `tool`.".into() };
            };
            let arguments = match frame.get("arguments") {
                None | Some(Value::Null) => Value::Object(serde_json::Map::new()),
                Some(arguments @ Value::Object(_)) => arguments.clone(),
                Some(_) => return ServerFrame::BadRequest { id, message: "`arguments` must be an object.".into() },
            };
            let drawing = match frame.get("drawing") {
                None | Some(Value::Null) => None,
                Some(Value::String(drawing)) => Some(drawing.clone()),
                Some(_) => return ServerFrame::BadRequest { id, message: "`drawing` must be a string.".into() },
            };
            let background = match frame.get("background") {
                None | Some(Value::Null) => false,
                Some(Value::Bool(background)) => *background,
                Some(_) => return ServerFrame::BadRequest { id, message: "`background` must be true or false.".into() },
            };
            let turn = match frame.get("turn") {
                None | Some(Value::Null) => None,
                Some(Value::String(turn)) if turn.chars().count() <= TURN_CHARS => Some(turn.clone()),
                Some(_) => return ServerFrame::BadRequest { id, message: "`turn` must be a string of at most 128 characters.".into() },
            };
            // Unknown approvals are kept but grant nothing, so a newer pi-core's are not refused.
            let confirm = match frame.get("confirm") {
                None | Some(Value::Null) => Vec::new(),
                Some(Value::Array(items)) if items.iter().all(Value::is_string) => {
                    items.iter().filter_map(Value::as_str).map(str::to_owned).collect()
                }
                Some(_) => return ServerFrame::BadRequest { id, message: "confirm must be a list of strings".into() },
            };
            ServerFrame::Request(Request { id, session, tool, arguments, drawing, background, turn, confirm })
        }
        _ => ServerFrame::Ignored,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn value(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn frames_match_the_contract() {
        assert_eq!(
            value(&hello(1, "0.10.8", true, "PC-1", None)),
            json!({"t": "hello", "protocol": 1, "app": "0.10.8", "canEdit": true, "name": "PC-1"})
        );
        assert_eq!(value(&state(1, false, false, None)), json!({"t": "state", "canEdit": false}));
        let done = Reply::Done { result: json!({"content": []}), file: None };
        assert_eq!(value(&res("a", &done, None)), json!({"t": "res", "id": "a", "ok": true, "result": {"content": []}}));
        let saved = Reply::Done { result: json!({"content": []}), file: Some(SavedFile { name: "a.pdf".into(), data: "QQ==".into() }) };
        assert_eq!(value(&res("b", &saved, None))["file"], json!({"name": "a.pdf", "data": "QQ=="}));
        let refused = Reply::refused(ErrorCode::OtherTab, "m");
        assert_eq!(value(&res("c", &refused, None)), json!({"t": "res", "id": "c", "ok": false, "error": "other_tab", "message": "m"}));
        assert_eq!(value(&res("d", &Reply::refused(ErrorCode::NoDrawing, ""), None))["error"], "no_drawing");
        assert_eq!(value(&res("e", &Reply::refused(ErrorCode::BadRequest, ""), None))["error"], "bad_request");
    }

    fn plain_view(id: &str, title: &str) -> View {
        View { id: id.into(), title: title.into(), drawing: None, ai: None }
    }

    #[test]
    fn hello_says_the_latest_protocol() {
        assert_eq!(PROTOCOL_LATEST, 4);
        let hello = value(&hello(PROTOCOL_3, "0.10.21", false, "PC", None));
        assert_eq!(hello, json!({"t": "hello", "protocol": 3, "app": "0.10.21", "canEdit": false, "name": "PC"}));
        let view = plain_view("7", "A");
        assert_eq!(value(&state(3, true, false, Some(&view)))["view"], json!({"id": "7", "title": "A"}), "protocol 3 keeps the view");
    }

    const WINDOW: &str = "ab12cd34ef56ab12cd34ef56ab12cd34";
    const KEY: &str = "0123456789abcdef0123456789abcdef";
    const PATH: &str = "fedcba9876543210fedcba9876543210";

    #[test]
    fn hello_says_protocol_4_with_the_window() {
        assert_eq!(
            value(&hello(4, "0.10.31", true, "PC", Some(WINDOW))),
            json!({"t": "hello", "protocol": 4, "app": "0.10.31", "canEdit": true, "name": "PC", "window": WINDOW})
        );
        assert_eq!(
            value(&hello(3, "0.10.31", true, "PC", Some(WINDOW))),
            json!({"t": "hello", "protocol": 3, "app": "0.10.31", "canEdit": true, "name": "PC"}),
            "protocol 3 has no window"
        );
    }

    #[test]
    fn state_4_carries_drawing_ai_and_active() {
        let full = View {
            id: "7".into(),
            title: "Nhà A.dwg".into(),
            drawing: Some(DrawingRef { key: KEY.into(), saved: true, path_hash: Some(PATH.into()) }),
            ai: Some(AiSummary { objects: 142, regions: vec!["T1".into(), "T2".into()] }),
        };
        assert_eq!(
            value(&state(4, true, true, Some(&full))),
            json!({"t": "state", "canEdit": true, "active": true,
                   "view": {"id": "7", "title": "Nhà A.dwg",
                            "drawing": {"key": KEY, "saved": true, "pathHash": PATH},
                            "ai": {"objects": 142, "regions": ["T1", "T2"]}}})
        );
        let bare = View { ai: None, drawing: Some(DrawingRef { key: KEY.into(), saved: false, path_hash: None }), ..full.clone() };
        assert_eq!(
            value(&state(4, false, false, Some(&bare))),
            json!({"t": "state", "canEdit": false, "active": false,
                   "view": {"id": "7", "title": "Nhà A.dwg", "drawing": {"key": KEY, "saved": false}}})
        );
        assert_eq!(value(&state(4, true, false, None)), json!({"t": "state", "canEdit": true, "active": false, "view": null}));
        assert_eq!(value(&state(3, true, true, Some(&full))), json!({"t": "state", "canEdit": true, "view": {"id": "7", "title": "Nhà A.dwg"}}));
    }

    #[test]
    fn turn_end_names_its_session() {
        assert_eq!(parse(r#"{"t":"turn_end","session":"s1"}"#), ServerFrame::TurnEnd { session: "s1".into(), status: None });
        for junk in [r#"{"t":"turn_end"}"#, r#"{"t":"turn_end","session":1}"#] {
            assert_eq!(parse(junk), ServerFrame::Ignored, "{junk}");
        }
    }

    #[test]
    fn req_reads_turn() {
        let turn = |text: &str| match parse(text) {
            ServerFrame::Request(request) => request.turn,
            other => panic!("not a request: {other:?}"),
        };
        assert_eq!(turn(r#"{"t":"req","id":"1","session":"s","tool":"t","turn":"root-1"}"#).as_deref(), Some("root-1"));
        assert_eq!(turn(r#"{"t":"req","id":"1","session":"s","tool":"t"}"#), None);
    }

    const REQ: &str = r#"{"t":"req","id":"1","session":"s","tool":"execute","arguments":{}"#;

    #[test]
    fn req_with_confirm_parses() {
        let ServerFrame::Request(request) = parse(&format!(r#"{REQ},"confirm":["erase"]}}"#)) else { panic!("not a request") };
        assert_eq!(request.confirm, vec!["erase"]);
    }

    #[test]
    fn req_without_confirm_has_none() {
        let ServerFrame::Request(request) = parse(&format!("{REQ}}}")) else { panic!("not a request") };
        assert!(request.confirm.is_empty());
    }

    #[test]
    fn bad_confirm_is_a_bad_request() {
        assert_eq!(
            parse(&format!(r#"{REQ},"confirm":"erase"}}"#)),
            ServerFrame::BadRequest { id: "1".into(), message: "confirm must be a list of strings".into() }
        );
    }

    #[test]
    fn req_refuses_a_long_turn() {
        let frame = |turn: String| json!({"t": "req", "id": "1", "session": "s", "tool": "t", "turn": turn}).to_string();
        assert!(matches!(parse(&frame("a".repeat(129))), ServerFrame::BadRequest { .. }));
        assert!(matches!(parse(&frame("a".repeat(128))), ServerFrame::Request(_)));
    }

    #[test]
    fn turn_end_reads_status() {
        let turn_end = |status| ServerFrame::TurnEnd { session: "s".into(), status };
        assert_eq!(parse(r#"{"t":"turn_end","session":"s","status":"aborted"}"#), turn_end(Some(TurnStatus::Aborted)));
        assert_eq!(parse(r#"{"t":"turn_end","session":"s"}"#), turn_end(None));
        assert_eq!(parse(r#"{"t":"turn_end","session":"s","status":"x"}"#), turn_end(None), "an unknown status is ignored");
    }

    #[test]
    fn discarded_frame_is_exact() {
        let discard = AiDiscard { session: "s1".into(), drawing: "7".into(), objects: 25, partial: false };
        assert_eq!(discarded(&discard), r#"{"t":"discarded","session":"s1","drawing":"7","objects":25,"partial":false}"#);
    }

    #[test]
    fn requests_may_open_in_the_background() {
        let background = |text: &str| match parse(text) {
            ServerFrame::Request(request) => Some(request.background),
            _ => None,
        };
        assert_eq!(background(r#"{"t":"req","id":"1","session":"s","tool":"new_drawing","background":true}"#), Some(true));
        assert_eq!(background(r#"{"t":"req","id":"1","session":"s","tool":"new_drawing","background":false}"#), Some(false));
        assert_eq!(background(r#"{"t":"req","id":"1","session":"s","tool":"new_drawing","background":null}"#), Some(false));
        assert_eq!(background(r#"{"t":"req","id":"1","session":"s","tool":"new_drawing"}"#), Some(false));
        assert!(matches!(parse(r#"{"t":"req","id":"1","session":"s","tool":"open","background":"yes"}"#), ServerFrame::BadRequest { .. }));
    }

    #[test]
    fn state_frame_carries_the_view() {
        let view = plain_view("7", "Mặt bằng.dwg");
        assert_eq!(value(&state(2, true, false, Some(&view))), json!({"t": "state", "canEdit": true, "view": {"id": "7", "title": "Mặt bằng.dwg"}}));
        assert_eq!(value(&state(2, true, false, None)), json!({"t": "state", "canEdit": true, "view": null}));
        assert_eq!(value(&state(1, true, false, Some(&view))), json!({"t": "state", "canEdit": true}), "protocol 1 never sends view");
    }

    #[test]
    fn res_carries_the_tab_it_ran_on() {
        let done = Reply::Done { result: json!({"content": []}), file: None };
        assert_eq!(value(&res("a", &done, Some("7"))), json!({"t": "res", "id": "a", "ok": true, "result": {"content": []}, "drawing": "7"}));
        let refused = Reply::refused(ErrorCode::Busy, "m");
        assert!(value(&res("b", &refused, Some("7"))).get("drawing").is_none(), "only an ok reply names its tab");
    }

    #[test]
    fn requests_may_name_a_drawing() {
        let ServerFrame::Request(request) = parse(r#"{"t":"req","id":"1","session":"s","tool":"render","drawing":"12"}"#) else {
            panic!("not a request")
        };
        assert_eq!(request.drawing.as_deref(), Some("12"));
        let ServerFrame::Request(request) = parse(r#"{"t":"req","id":"1","session":"s","tool":"render","drawing":null}"#) else {
            panic!("not a request")
        };
        assert_eq!(request.drawing, None);
        assert!(matches!(parse(r#"{"t":"req","id":"1","session":"s","tool":"t","drawing":12}"#), ServerFrame::BadRequest { .. }));
    }

    #[test]
    fn server_frames_are_parsed_defensively() {
        let req = parse(r#"{"t":"req","id":"1","session":"s","tool":"render","arguments":{"width":64}}"#);
        assert_eq!(
            req,
            ServerFrame::Request(Request {
                id: "1".into(),
                session: "s".into(),
                tool: "render".into(),
                arguments: json!({"width": 64}),
                drawing: None,
                background: false,
                turn: None,
                confirm: Vec::new()
            })
        );
        assert!(matches!(parse(r#"{"t":"req","id":"1","session":"s","tool":"t"}"#), ServerFrame::Request(r) if r.arguments == json!({})));
        assert!(matches!(parse(r#"{"t":"req","id":"1","session":"s","tool":"t","arguments":[1]}"#), ServerFrame::BadRequest { .. }));
        assert!(matches!(parse(r#"{"t":"req","id":"1","tool":"t"}"#), ServerFrame::BadRequest { .. }));
        assert_eq!(parse(r#"{"t":"req","session":"s","tool":"t"}"#), ServerFrame::Ignored);
        for junk in ["", "[]", "nope", r#"{"t":"other"}"#, "{\"t\":1}"] {
            assert_eq!(parse(junk), ServerFrame::Ignored, "{junk}");
        }
    }

    #[test]
    fn bye_says_whether_another_window_took_over() {
        assert_eq!(parse(r#"{"t":"bye","reason":"replaced"}"#), ServerFrame::Bye { replaced: true });
        for other in [r#"{"t":"bye","reason":"revoked"}"#, r#"{"t":"bye","reason":"other"}"#, r#"{"t":"bye","reason":1}"#, r#"{"t":"bye"}"#] {
            assert_eq!(parse(other), ServerFrame::Bye { replaced: false }, "{other}");
        }
    }
}
