//! The MCP backend for pi-core requests: control methods run in this app, always as pi-core's
//! (`mcpInput` and `remoteInput`), so the engine's MCP rules and file boundary apply.

use cadcraft_engine::remote::{REFUSAL, refusal};
use cadcraft_ui_egui::CadApp;
use cadcraft_ui_egui::control::{ControlRequest, Outcome, RenderJob, handle};
use serde_json::{Value, json};

/// Methods a pi-core request may reach (spec §5.1). Checked here as well as in `control`, so a
/// method a later version adds there is still refused until it is listed here.
fn allowed(method: &str, params: &Value) -> bool {
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    match method {
        "cmdline.input" | "cmdline.script" | "cmdline.state" | "engine.execute" | "engine.commands" | "drawing.inspect" => true,
        "cmdline.key" => text("key").is_some_and(|key| ["escape", "esc", "enter"].contains(&key.to_ascii_lowercase().as_str())),
        "ui.render" => params.get("path").is_none_or(Value::is_null),
        _ => false,
    }
}

/// Commands pi-core may not run are left out of the catalog, so the model does not try them.
fn remote_catalog(commands: Value) -> Value {
    let Value::Array(items) = commands else { return commands };
    Value::Array(
        items
            .into_iter()
            .filter(|item| {
                let id = item.get("id").and_then(Value::as_str).unwrap_or("");
                item.get("ui").and_then(Value::as_bool) != Some(true) && !id.is_empty() && refusal(id, &json!({})).is_none()
            })
            .collect(),
    )
}

const USER_INPUT_KEYS: &[&str] = &["history", "buffer", "historyExpanded"];

fn without_user_input(mut result: Value) -> Value {
    if let Some(object) = result.as_object_mut() {
        for key in USER_INPUT_KEYS {
            object.remove(*key);
        }
        if let Some(state) = object.get_mut("state").and_then(Value::as_object_mut) {
            for key in USER_INPUT_KEYS {
                state.remove(*key);
            }
        }
    }
    result
}

pub struct AppBackend<'a> {
    pub app: &'a mut CadApp,
    pub ctx: &'a egui::Context,
    /// A `ui.render` left for a worker thread: its call answers `null`, and the reply is sent
    /// once the job has run.
    pub render: Option<RenderJob>,
}

impl cadcraft_mcp::Backend for AppBackend<'_> {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let mut params = if params.is_object() { params } else { json!({}) };
        if !allowed(method, &params) {
            self.app.session.echo(REFUSAL.to_owned());
            return Err(REFUSAL.to_owned());
        }
        if let Some(object) = params.as_object_mut() {
            object.insert("mcpInput".into(), json!(true));
            object.insert("remoteInput".into(), json!(true));
        }
        let (request, _reply) = ControlRequest::new(method, params);
        let reply = match handle(self.app, self.ctx, &request) {
            Outcome::Done(reply) => reply,
            Outcome::Screenshot { .. } => return Err(REFUSAL.to_owned()),
            Outcome::Render(job) => {
                self.render = Some(*job);
                return Ok(Value::Null);
            }
        };
        if reply.get("ok").and_then(Value::as_bool) != Some(true) {
            return Err(reply.get("error").and_then(Value::as_str).unwrap_or("error").to_owned());
        }
        // Another tab's commands and what the user typed are not pi-core's.
        let result = without_user_input(reply.get("result").cloned().unwrap_or(Value::Null));
        Ok(if method == "engine.commands" { remote_catalog(result) } else { result })
    }
    /// No screenshots or clicks from pi-core.
    fn has_ui(&self) -> bool {
        false
    }
    fn describe(&self) -> String {
        "the user's UbotCAD app (pi-core)".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_drawing_methods_are_allowed() {
        for (method, params) in [
            ("cmdline.input", json!({"text": "circle 0,0 5"})),
            ("cmdline.key", json!({"key": "escape"})),
            ("cmdline.key", json!({"key": "Enter"})),
            ("engine.execute", json!({"command": "line"})),
            ("ui.render", json!({"width": 64})),
            ("ui.render", json!({"path": null})),
        ] {
            assert!(allowed(method, &params), "{method} {params}");
        }
        for (method, params) in [
            ("cmdline.key", json!({"key": "tab"})),
            ("cmdline.key", json!({})),
            ("ui.render", json!({"path": "x.png"})),
            ("ui.pointer", json!({"x": 0, "y": 0})),
            ("ui.screenshot", json!({})),
            ("app.open", json!({"path": "x.dxf"})),
            ("app.save", json!({})),
            ("control.methods", json!({})),
            ("ui.some.future.method", json!({})),
        ] {
            assert!(!allowed(method, &params), "{method} {params}");
        }
    }

    #[test]
    fn the_catalog_leaves_out_refused_and_ui_commands() {
        let catalog = json!([{"id": "circle"}, {"id": "saveas"}, {"id": "ui.open", "ui": true}, {"id": "x", "ui": true}, {"label": "no id"}]);
        assert_eq!(remote_catalog(catalog), json!([{"id": "circle"}]));
        assert_eq!(remote_catalog(json!({"not": "a list"})), json!({"not": "a list"}));
    }

    #[test]
    fn pi_core_never_sees_history_or_buffer() {
        let want = json!({
            "output": ["Command: circle 0,0 5"],
            "prompt": "Command:",
            "running": null,
            "state": {"prompt": "Command:", "keywords": [], "output": ["x"]},
        });
        let mut result = want.clone();
        for (key, value) in
            [("history", json!(["Command: circle 500,500 7"])), ("buffer", json!("typed by the user")), ("historyExpanded", json!(true))]
        {
            result[key] = value.clone();
            result["state"][key] = value;
        }
        assert_eq!(without_user_input(result), want);
        assert_eq!(without_user_input(json!(["not", "an object"])), json!(["not", "an object"]));
    }
}
