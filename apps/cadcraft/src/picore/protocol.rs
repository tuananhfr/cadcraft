//! Frames of the pi-core device protocol `picore: 1`: one JSON object per WebSocket text frame.

use serde::Serialize;
use serde_json::Value;

pub const PROTOCOL: u32 = 1;

/// Exact model-facing texts of the pi-core contract.
pub const TIMEOUT_MESSAGE: &str = "The command took longer than 60 s; it may or may not have been applied. Inspect the drawing first.";
pub const NO_DRAWING_MESSAGE: &str = "No drawing is open. Call cad_new or cad_open first.";
pub const BUSY_MESSAGE: &str = "The user is in the middle of a command in UbotCAD; try again in a moment.";
pub const TOO_MANY_MESSAGE: &str = "UbotCAD has too many pi-core requests waiting; try again in a moment.";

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
    },
    State {
        #[serde(rename = "canEdit")]
        can_edit: bool,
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
    },
}

fn encode(frame: &AppFrame) -> String {
    serde_json::to_string(frame).unwrap_or_default()
}

pub fn hello(app: &str, can_edit: bool, name: &str) -> String {
    encode(&AppFrame::Hello { protocol: PROTOCOL, app, can_edit, name })
}

pub fn state(can_edit: bool) -> String {
    encode(&AppFrame::State { can_edit })
}

pub fn res(id: &str, reply: &Reply) -> String {
    encode(&match reply {
        Reply::Done { result, file } => AppFrame::Res { id, ok: true, result: Some(result), file: file.as_ref(), error: None, message: None },
        Reply::Refused { error, message } => AppFrame::Res { id, ok: false, result: None, file: None, error: Some(*error), message: Some(message) },
    })
}

/// A `req` from pi-core.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub id: String,
    pub session: String,
    pub tool: String,
    pub arguments: Value,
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
    /// Not JSON, an unknown `t`, or a `req` without an id: nothing to answer.
    Ignored,
}

pub fn parse(text: &str) -> ServerFrame {
    let Ok(Value::Object(frame)) = serde_json::from_str::<Value>(text) else { return ServerFrame::Ignored };
    match frame.get("t").and_then(Value::as_str) {
        Some("bye") => ServerFrame::Bye { replaced: frame.get("reason").and_then(Value::as_str) == Some("replaced") },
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
            ServerFrame::Request(Request { id, session, tool, arguments })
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
        assert_eq!(value(&hello("0.10.8", true, "PC-1")), json!({"t": "hello", "protocol": 1, "app": "0.10.8", "canEdit": true, "name": "PC-1"}));
        assert_eq!(value(&state(false)), json!({"t": "state", "canEdit": false}));
        let done = Reply::Done { result: json!({"content": []}), file: None };
        assert_eq!(value(&res("a", &done)), json!({"t": "res", "id": "a", "ok": true, "result": {"content": []}}));
        let saved = Reply::Done { result: json!({"content": []}), file: Some(SavedFile { name: "a.pdf".into(), data: "QQ==".into() }) };
        assert_eq!(value(&res("b", &saved))["file"], json!({"name": "a.pdf", "data": "QQ=="}));
        let refused = Reply::refused(ErrorCode::OtherTab, "m");
        assert_eq!(value(&res("c", &refused)), json!({"t": "res", "id": "c", "ok": false, "error": "other_tab", "message": "m"}));
        assert_eq!(value(&res("d", &Reply::refused(ErrorCode::NoDrawing, "")))["error"], "no_drawing");
        assert_eq!(value(&res("e", &Reply::refused(ErrorCode::BadRequest, "")))["error"], "bad_request");
    }

    #[test]
    fn server_frames_are_parsed_defensively() {
        let req = parse(r#"{"t":"req","id":"1","session":"s","tool":"render","arguments":{"width":64}}"#);
        assert_eq!(
            req,
            ServerFrame::Request(Request { id: "1".into(), session: "s".into(), tool: "render".into(), arguments: json!({"width": 64}) })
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
