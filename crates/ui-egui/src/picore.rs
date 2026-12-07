//! Help ▸ Connect to pi-core…: the user's pi-core assistant draws in a tab of this app. The host
//! pairs and holds the connection ([`PicoreHost`]); the portable UI never makes network requests.

use crate::popup::Centered as _;
use serde_json::{Value, json};

use crate::CadApp;

pub const COMMAND: &str = "ui.picore";
pub const DIALOG: &str = "picore";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Off,
    /// The browser is open on pi-core, waiting for the user to confirm this computer.
    Pairing,
    Connecting,
    Connected {
        account: String,
    },
    /// pi-core no longer accepts this computer's token: the user removed it there, or paired another app.
    Revoked,
    /// Another UbotCAD window connected with this computer's key; this one stopped and keeps the key.
    Replaced,
    Failed(Problem),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Not `https://`; plain `http://` is only for this computer.
    Address,
    NoPort,
    NoBrowser,
    /// The browser did not hand the link back in time.
    TimedOut,
    /// pi-core refused the code or could not be reached.
    Denied,
    /// The token could not be kept on this computer.
    Store,
    /// The connection dropped or could not be made, as the network reported it; the host keeps trying.
    Connection(String),
}

pub trait PicoreHost {
    /// Cached state only: must never block the UI thread.
    fn status(&self) -> Status;
    /// The pi-core address in use, or the one to offer.
    fn server(&self) -> String;
    /// Pairs with `server` through the browser in the background, then connects.
    fn connect(&self, server: &str);
    /// Forgets this computer's token and closes the connection; the device stays listed in pi-core until removed there.
    fn disconnect(&self);
}

/// How long the panel says what the AI waits for after the app last refused it as busy; pi-core
/// asks again every second while it waits.
const WAITING_MS: f64 = 3000.0;

#[derive(Default)]
pub struct State {
    /// The address being edited; `None` until the dialog first shows the host's.
    address: Option<String>,
    /// The user's command that last made the app refuse pi-core as busy, and when (ms).
    waiting: Option<(String, f64)>,
}

pub fn enabled(app: &CadApp) -> bool {
    app.services.picore.is_some()
}

pub fn route(app: &mut CadApp, id: &str) -> Option<Result<Value, String>> {
    if id != COMMAND {
        return None;
    }
    if !enabled(app) {
        return Some(Err(crate::tl!("pi-core is not available in this build.").into()));
    }
    app.picore.address = None;
    app.ui.dialog = Some(DIALOG.into());
    Some(Ok(json!(null)))
}

/// Shown after each pi-core request, naming the tab it ran on (`DocState::uid`) while that tab is
/// open; requests run on this thread, so no frame is drawn while one runs.
pub fn drawing(app: &mut CadApp, tab: Option<u64>) {
    let title = tab.and_then(|uid| app.session.docs.iter().find(|doc| doc.uid == uid)).map(|doc| doc.title.clone());
    let text = crate::i18n::with_language(app.language(), || match title {
        Some(title) => crate::tf!("AI (pi-core) is drawing in {drawing}…", drawing = title),
        None => crate::tl!("AI (pi-core) is drawing…").to_owned(),
    });
    app.set_status(text);
}

fn waiting_text(agent: &str, command: &str) -> String {
    crate::tf!("{agent} đang chờ bạn xong lệnh {command}. Làm xong lệnh hoặc nhấn Esc để {agent} vẽ tiếp.", agent = agent, command = command)
}

/// pi-core's request was refused because the user's `command` (or `LISP`) is in progress: the
/// status bar says so, and the assistant panel while the refusals go on ([`waiting_banner`]).
pub fn waiting(app: &mut CadApp, command: &str) {
    app.picore.waiting = Some((command.to_owned(), crate::now_ms()));
    let agent = crate::assistant::name::name(app);
    let text = crate::i18n::with_language(app.language(), || waiting_text(&agent, command));
    app.set_status(text);
}

/// What the panel's header says at `now_ms`: the AI waits for the user's command, while the last
/// refusal is recent and the user is still in a command or routine.
pub fn waiting_banner(app: &CadApp, now_ms: f64) -> Option<String> {
    let (command, at) = app.picore.waiting.as_ref()?;
    let users_work = app.session.prompting() || app.session.lisp_running();
    (users_work && now_ms - at < WAITING_MS).then(|| waiting_text(&crate::assistant::name::name(app), command))
}

/// How long the banner of [`waiting_banner`] still shows from `now_ms`, to redraw when it goes.
pub(crate) fn waiting_left_ms(app: &CadApp, now_ms: f64) -> Option<f64> {
    app.picore.waiting.as_ref().map(|(_, at)| WAITING_MS - (now_ms - at)).filter(|left| *left > 0.0)
}

/// Pairing again replaces the connection, so it is offered only when there is none.
fn linked(status: &Status) -> bool {
    matches!(status, Status::Pairing | Status::Connecting | Status::Connected { .. } | Status::Failed(Problem::Connection(_)))
}

fn status_text(status: &Status) -> String {
    match status {
        Status::Off => crate::tl!("Not connected.").into(),
        Status::Pairing => crate::tl!("Confirm this computer in your browser.").into(),
        Status::Connecting => crate::tl!("Connecting to pi-core…").into(),
        Status::Connected { account } => crate::tf!("Connected as {account}.", account = account),
        Status::Revoked => crate::tl!("pi-core removed this computer. Press Connect to link it again.").into(),
        Status::Replaced => crate::tl!("Another UbotCAD window is now connected to pi-core. Press Connect to use this one.").into(),
        Status::Failed(Problem::Address) => crate::tl!("The address must start with https://.").into(),
        Status::Failed(Problem::NoPort) => crate::tl!("Could not open a port on this computer for the browser.").into(),
        Status::Failed(Problem::NoBrowser) => crate::tl!("Could not open the browser.").into(),
        Status::Failed(Problem::TimedOut) => crate::tl!("The link was not confirmed in time. Press Connect to try again.").into(),
        Status::Failed(Problem::Denied) => crate::tl!("pi-core did not accept the link or could not be reached. Try again.").into(),
        Status::Failed(Problem::Store) => crate::tl!("Could not keep the pi-core key on this computer.").into(),
        Status::Failed(Problem::Connection(reason)) => crate::tf!("Can't reach pi-core ({reason}). Trying again…", reason = reason),
    }
}

pub fn dialog(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) {
    let Some(host) = app.services.picore.clone() else {
        *open = false;
        return;
    };
    let status = host.status();
    let linked = linked(&status);
    // Named as pi-core names the agent ([`crate::assistant::name`]).
    let agent = crate::assistant::name::name(app);
    let address = app.picore.address.get_or_insert_with(|| host.server());
    egui::Window::new(agent.as_str())
        .id(egui::Id::new(DIALOG))
        .open(open)
        .default_width(420.0)
        .collapsible(false)
        .centered(ctx)
        .show(ctx, |ui| {
            ui.label(crate::tf!("{agent} can draw in a tab of UbotCAD. Your browser opens pi-core to confirm this computer.", agent = agent));
            ui.label(crate::tl!("Server address"));
            ui.add_enabled(!linked, egui::TextEdit::singleline(address).desired_width(f32::INFINITY));
            ui.label(status_text(&status));
            ui.separator();
            if linked {
                if ui.button(crate::tl!("Disconnect")).clicked() {
                    host.disconnect();
                }
            } else if ui.add_enabled(!address.trim().is_empty(), egui::Button::new(crate::tl!("Connect"))).clicked() {
                host.connect(address.trim());
            }
        });
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use cadcraft_engine::Session;
    use egui_kittest::{Harness, kittest::Queryable};
    use serde_json::Value;

    use super::*;
    use crate::Services;
    use crate::menus::Entry;

    #[derive(Default)]
    struct Fake {
        status: RefCell<Status>,
        server: String,
        connects: RefCell<Vec<String>>,
        disconnects: Cell<usize>,
    }

    impl PicoreHost for Fake {
        fn status(&self) -> Status {
            self.status.borrow().clone()
        }
        fn server(&self) -> String {
            self.server.clone()
        }
        fn connect(&self, server: &str) {
            self.connects.borrow_mut().push(server.to_owned());
            *self.status.borrow_mut() = Status::Pairing;
        }
        fn disconnect(&self) {
            self.disconnects.set(self.disconnects.get() + 1);
            *self.status.borrow_mut() = Status::Off;
        }
    }

    fn app_with(fake: &Rc<Fake>) -> CadApp {
        let host: Rc<dyn PicoreHost> = fake.clone();
        CadApp::new(Session::empty(), Services { picore: Some(host), ..Services::default() })
    }

    fn help_item(app: &CadApp) -> Option<bool> {
        let tree = crate::menus::tree(app);
        let (_, help) = tree.iter().find(|(menu, _)| menu == "Help")?;
        help.iter().find_map(|entry| match entry {
            Entry::Item { id, enabled, .. } if id == COMMAND => Some(*enabled),
            _ => None,
        })
    }

    fn harness(app: CadApp) -> Harness<'static, CadApp> {
        Harness::builder().with_size(egui::vec2(800.0, 600.0)).build_ui_state(|ui, app: &mut CadApp| dialog(app, ui.ctx(), &mut true), app)
    }

    #[test]
    fn picore_menu_hidden_without_host() {
        let mut app = CadApp::new(Session::empty(), Services::default());
        assert_eq!(help_item(&app), None, "the web and builds without pi-core have no item");
        assert!(app.run(COMMAND, Value::Null).is_err());
        assert_eq!(app.ui.dialog, None);
    }

    #[test]
    fn the_menu_opens_the_dialog_and_connect_pairs_with_the_shown_address() {
        let fake = Rc::new(Fake { server: "https://pi-core.example".into(), ..Fake::default() });
        let mut app = app_with(&fake);
        assert_eq!(help_item(&app), Some(true));
        app.run(COMMAND, Value::Null).unwrap();
        assert_eq!(app.ui.dialog.as_deref(), Some(DIALOG));
        let mut h = harness(app);
        h.run_steps(3);
        assert!(h.query_by_label("Not connected.").is_some());
        h.get_by_label("Connect").click();
        h.run_steps(2);
        assert_eq!(*fake.connects.borrow(), ["https://pi-core.example"]);
        assert!(h.query_by_label("Confirm this computer in your browser.").is_some());
    }

    #[test]
    fn a_connected_app_shows_the_account_and_disconnects() {
        let fake = Rc::new(Fake { server: "https://pi-core.example".into(), ..Fake::default() });
        *fake.status.borrow_mut() = Status::Connected { account: "an@example.com".into() };
        let mut h = harness(app_with(&fake));
        h.run_steps(3);
        assert!(h.query_by_label("Connected as an@example.com.").is_some());
        assert!(h.query_by_label("Connect").is_none(), "pairing again needs a disconnect first");
        h.get_by_label("Disconnect").click();
        h.run_steps(2);
        assert_eq!(fake.disconnects.get(), 1);
    }

    #[test]
    fn a_replaced_app_says_another_window_took_over() {
        let fake = Rc::new(Fake { server: "https://pi-core.example".into(), ..Fake::default() });
        *fake.status.borrow_mut() = Status::Replaced;
        let mut h = harness(app_with(&fake));
        h.run_steps(3);
        assert!(h.query_by_label("Another UbotCAD window is now connected to pi-core. Press Connect to use this one.").is_some());
        assert!(h.query_by_label("Connect").is_some(), "this window can take the link back");
    }

    #[test]
    fn a_request_from_pi_core_shows_in_the_status_bar() {
        let mut app = CadApp::new(Session::empty(), Services::default());
        drawing(&mut app, None);
        assert_eq!(app.status.as_ref().map(|s| s.0.as_str()), Some("AI (pi-core) is drawing…"));
    }

    #[test]
    fn drawing_note_names_the_tab() {
        let mut app = CadApp::new(Session::new(), Services::default());
        app.session.new_drawing(true);
        app.session.docs[1].title = "Mặt bằng tầng 1.dwg".into();
        let background = app.session.docs[1].uid;
        app.session.execute("document.switch", &serde_json::json!({"index": 0})).unwrap();
        drawing(&mut app, Some(background));
        assert_eq!(
            app.status.as_ref().map(|s| s.0.as_str()),
            Some("AI (pi-core) is drawing in Mặt bằng tầng 1.dwg…"),
            "the tab it ran on, not the one in view"
        );
        drawing(&mut app, Some(background.wrapping_add(1000)));
        assert_eq!(app.status.as_ref().map(|s| s.0.as_str()), Some("AI (pi-core) is drawing…"), "a tab closed meanwhile");
        let vietnamese = crate::i18n::with_language("vi", || crate::tf!("AI (pi-core) is drawing in {drawing}…", drawing = "A.dwg"));
        assert_eq!(vietnamese, "AI (pi-core) đang vẽ trong A.dwg…");
    }

    const WAITING_LINE: &str = "PI CAD đang chờ bạn xong lệnh LINE. Làm xong lệnh hoặc nhấn Esc để PI CAD vẽ tiếp.";

    /// A drawing with the user's LINE waiting for a point.
    fn user_in_line() -> CadApp {
        let mut app = CadApp::new(Session::new(), Services::default());
        app.session.new_drawing(true);
        assert!(app.cmdline("line").is_none());
        assert!(app.session.prompting());
        app
    }

    #[test]
    fn the_banner_lasts_three_seconds_while_the_command_runs() {
        let mut app = user_in_line();
        let t = crate::now_ms();
        waiting(&mut app, "LINE");
        assert_eq!(waiting_banner(&app, t + 1000.0).as_deref(), Some(WAITING_LINE));
        assert_eq!(app.status.as_ref().map(|s| s.0.as_str()), Some(WAITING_LINE), "the status bar says it too");
        assert_eq!(waiting_banner(&app, t + 3100.0), None);
    }

    #[test]
    fn the_banner_goes_when_the_command_ends() {
        let mut app = user_in_line();
        waiting(&mut app, "LINE");
        assert!(waiting_banner(&app, crate::now_ms()).is_some());
        app.session.cancel();
        assert_eq!(waiting_banner(&app, crate::now_ms()), None);
    }
}
