//! Account dialog for hosts that gate the app behind a sign-in; the host implements [`AccountHost`].

use crate::popup::Centered as _;
use std::rc::Rc;

use serde_json::{Value, json};

use crate::CadApp;

pub const DIALOG: &str = "account";
pub const COMMAND: &str = "ui.account";
pub const SIGN_IN: &str = "ui.account.signin";
pub const CANCEL: &str = "ui.account.cancel";

/// What the dialog shows; the host builds it from cached state and must not block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountSummary {
    pub signed_in: bool,
    pub signing_in: bool,
    pub user: Option<String>,
    pub plan: String,
    pub offline_until: Option<String>,
    pub notice: Option<String>,
    /// Active organisation's display name; `None` is the personal context.
    pub org: Option<String>,
    /// Active organisation's id, to mark it among `orgs` (names need not be unique).
    pub active_org_id: Option<String>,
    /// Organisations the user may choose; PI licenses through an organisation only.
    pub orgs: Vec<OrgChoice>,
    /// Why drawing edits are refused now; `None` when they are allowed.
    pub refused: Option<String>,
    /// Whether [`AccountHost::retry`] may lift the refusal.
    pub can_retry: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OrgChoice {
    pub id: String,
    pub name: String,
}

pub trait AccountHost {
    fn summary(&self) -> AccountSummary;
    fn sign_in(&self);
    fn sign_out(&self);
    fn cancel_sign_in(&self) {}
    /// Native hosts restore cached credentials before automatic first connection.
    fn ready(&self) -> bool {
        true
    }
    /// Enter organisation `org_id`; hosts without organisations keep the default.
    fn choose_org(&self, _org_id: &str) {}
    /// Check the licence again now, after the user fixed what [`AccountSummary::refused`] named.
    fn retry(&self) {}
}

#[derive(Default)]
pub struct State {
    /// Last notice posted to the status line, so an unchanged one is not posted every frame.
    posted_notice: Option<String>,
    connect_on_ready: bool,
    show_connected_account: bool,
}

impl State {
    /// Explicit web launches show an existing account; first-run SSO leaves it alone.
    pub fn connect_when_ready(&mut self, explicit: bool) {
        self.connect_on_ready = true;
        self.show_connected_account = explicit;
    }
}

pub fn enabled(app: &CadApp) -> bool {
    app.services.account.is_some()
}

pub fn route(app: &mut CadApp, id: &str, _params: &Value) -> Option<Result<Value, String>> {
    if !matches!(id, COMMAND | SIGN_IN | CANCEL) {
        return None;
    }
    if !enabled(app) {
        return Some(Err("no account service in this build".into()));
    }
    app.ui.dialog = Some(DIALOG.to_string());
    if let Some(host) = app.services.account.clone() {
        match id {
            SIGN_IN => {
                let summary = host.summary();
                if !summary.signed_in && !summary.signing_in {
                    host.sign_in();
                }
            }
            CANCEL => host.cancel_sign_in(),
            _ => {}
        }
    }
    Some(Ok(json!(null)))
}

/// Forward the host's notice to the status line once per distinct content.
pub fn poll(app: &mut CadApp) {
    let Some(host) = app.services.account.clone() else { return };
    // Runs from `logic`, outside the draw's language scope, and hosts translate their notices.
    let summary = crate::i18n::with_language(app.language(), || host.summary());
    if app.account.connect_on_ready && host.ready() && (app.ui.dialog.is_none() || app.ui.dialog.as_deref() == Some(DIALOG)) {
        app.account.connect_on_ready = false;
        if !summary.signed_in || app.account.show_connected_account {
            let id = if summary.signed_in || summary.signing_in { COMMAND } else { SIGN_IN };
            if let Err(error) = app.run(id, Value::Null) {
                app.set_status(error);
            }
        }
        app.account.show_connected_account = false;
    }
    let notice = summary.notice;
    if notice == app.account.posted_notice {
        return;
    }
    if let Some(text) = &notice {
        app.set_status(text.clone());
    }
    app.account.posted_notice = notice;
}

/// Persistent, discoverable account entry in the title row. No network calls here.
pub fn toolbar_button(app: &mut CadApp, ui: &mut egui::Ui) {
    let Some(host) = app.services.account.clone() else { return };
    let summary = host.summary();
    let label = if summary.signing_in {
        crate::tl!("Connecting account...")
    } else if summary.signed_in {
        crate::tl!("Account")
    } else {
        crate::tl!("Sign in")
    };
    let response = ui.button(label);
    let clicked = response.clicked();
    if let Some(user) = summary.user {
        response.on_hover_text(user);
    }
    if clicked {
        let id = if summary.signed_in || summary.signing_in { COMMAND } else { SIGN_IN };
        if let Err(error) = app.run(id, Value::Null) {
            app.set_status(error);
        }
    }
}

pub fn choose_org(host: &Rc<dyn AccountHost>, org_id: &str) {
    host.choose_org(org_id);
}

pub fn dialog(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) {
    let Some(host) = app.services.account.clone() else {
        *open = false;
        return;
    };
    let summary = host.summary();
    egui::Window::new(crate::tl!("Account")).id(egui::Id::new(DIALOG)).open(open).resizable(false).centered(ctx).show(ctx, |ui| {
        if !summary.signed_in {
            ui.heading(crate::tl!("Connect your UbotBuild account"));
            ui.label(crate::tl!("Your browser opens ubotbuild.com. If you are already signed in there, just confirm UbotCAD."));
        }
        match (&summary.user, summary.signed_in) {
            (Some(user), true) => ui.label(crate::tf!("Signed in as {user}", user = user)),
            _ => ui.label(crate::tl!("Not signed in")),
        };
        if let Some(org) = &summary.org {
            ui.label(crate::tf!("Organisation: {org}", org = org));
        }
        if summary.signed_in && !summary.orgs.is_empty() {
            ui.label(crate::tl!("Choose organisation"));
            for choice in &summary.orgs {
                let active = summary.active_org_id.as_deref() == Some(choice.id.as_str());
                if ui.selectable_label(active, choice.name.as_str()).clicked() && !active {
                    choose_org(&host, &choice.id);
                }
            }
        }
        ui.label(crate::tf!("Plan: {plan}", plan = summary.plan));
        if let Some(until) = &summary.offline_until {
            ui.label(crate::tf!("Offline until {date}", date = until));
        }
        // The status line shows these for a few seconds only; here they stay while they apply.
        if let Some(reason) = &summary.refused {
            ui.colored_label(crate::theme::Tokens::get().warn, reason.as_str());
        }
        if let Some(notice) = &summary.notice {
            ui.label(notice.as_str());
        }
        ui.separator();
        ui.horizontal(|ui| {
            if summary.signed_in {
                if ui.button(crate::tl!("Sign out")).clicked() {
                    host.sign_out();
                }
            } else if summary.signing_in {
                if ui.button(crate::tl!("Cancel sign-in")).clicked() {
                    let _ = app.run(CANCEL, Value::Null);
                }
            } else if ui.button(crate::tl!("Sign in with UbotBuild")).clicked() {
                let _ = app.run(SIGN_IN, Value::Null);
            }
            if summary.can_retry && ui.button(crate::tl!("Retry")).clicked() {
                host.retry();
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use cadcraft_engine::Session;
    use serde_json::Value;

    use super::{AccountHost, AccountSummary};
    use crate::menus::Entry;
    use crate::{CadApp, Services};

    #[derive(Default)]
    struct Fake {
        summary: RefCell<AccountSummary>,
        chosen: RefCell<Vec<String>>,
        signs: Cell<usize>,
        cancels: Cell<usize>,
        ready: Cell<bool>,
    }

    impl AccountHost for Fake {
        fn summary(&self) -> AccountSummary {
            self.summary.borrow().clone()
        }
        fn sign_in(&self) {
            self.signs.set(self.signs.get() + 1);
            self.summary.borrow_mut().signing_in = true;
        }
        fn sign_out(&self) {}
        fn ready(&self) -> bool {
            self.ready.get()
        }
        fn cancel_sign_in(&self) {
            self.cancels.set(self.cancels.get() + 1);
            self.summary.borrow_mut().signing_in = false;
        }
        fn choose_org(&self, org_id: &str) {
            self.chosen.borrow_mut().push(org_id.to_string());
        }
    }

    fn app_with(fake: &Rc<Fake>) -> CadApp {
        let host: Rc<dyn AccountHost> = fake.clone();
        CadApp::new(Session::empty(), Services { account: Some(host), ..Services::default() })
    }

    fn account_enabled(app: &CadApp) -> Option<bool> {
        let tree = crate::menus::tree(app);
        let (_, help) = tree.iter().find(|(m, _)| m == "Help")?;
        help.iter().find_map(|e| match e {
            Entry::Item { id, enabled, .. } if id == super::COMMAND => Some(*enabled),
            _ => None,
        })
    }

    #[test]
    fn account_command_hidden_without_host() {
        let mut app = CadApp::new(Session::empty(), Services::default());
        assert_eq!(account_enabled(&app), None, "the web and ungated builds have no Account item");
        assert!(app.run("ui.account", Value::Null).is_err());
        assert_eq!(app.ui.dialog, None);
    }

    #[test]
    fn account_command_opens_dialog() {
        let fake = Rc::new(Fake::default());
        let mut app = app_with(&fake);
        assert_eq!(account_enabled(&app), Some(true));
        app.run("ui.account", Value::Null).unwrap();
        assert_eq!(app.ui.dialog.as_deref(), Some("account"));
    }

    #[test]
    fn first_connection_waits_for_restore_and_never_retries_automatically() {
        let fake = Rc::new(Fake::default());
        let mut app = app_with(&fake);
        app.account.connect_when_ready(false);
        super::poll(&mut app);
        assert_eq!(fake.signs.get(), 0);
        fake.ready.set(true);
        super::poll(&mut app);
        super::poll(&mut app);
        assert_eq!(fake.signs.get(), 1);
        assert_eq!(app.ui.dialog.as_deref(), Some(super::DIALOG));
        app.run(super::CANCEL, Value::Null).unwrap();
        super::poll(&mut app);
        assert_eq!(fake.cancels.get(), 1);
        assert_eq!(fake.signs.get(), 1);
    }

    #[test]
    fn a_restored_session_is_reused_and_explicit_connect_shows_account() {
        let fake = Rc::new(Fake::default());
        fake.ready.set(true);
        fake.summary.borrow_mut().signed_in = true;
        let mut app = app_with(&fake);
        app.account.connect_when_ready(false);
        super::poll(&mut app);
        assert_eq!(app.ui.dialog, None);
        app.account.connect_when_ready(true);
        super::poll(&mut app);
        assert_eq!(app.ui.dialog.as_deref(), Some(super::DIALOG));
        assert_eq!(fake.signs.get(), 0);
    }

    #[test]
    fn automatic_connection_does_not_replace_another_open_dialog() {
        let fake = Rc::new(Fake::default());
        fake.ready.set(true);
        let mut app = app_with(&fake);
        app.ui.dialog = Some("workspace_picker".to_string());
        app.account.connect_when_ready(false);
        super::poll(&mut app);
        assert_eq!(app.ui.dialog.as_deref(), Some("workspace_picker"));
        assert_eq!(fake.signs.get(), 0);
        app.ui.dialog = None;
        super::poll(&mut app);
        assert_eq!(fake.signs.get(), 1);
    }

    #[test]
    fn account_entry_stays_visible_with_hidden_quick_access_and_connects() {
        use egui_kittest::{Harness, kittest::Queryable};
        for width in [900.0, 1366.0] {
            let fake = Rc::new(Fake::default());
            let mut app = app_with(&fake);
            app.skip_first_run_picker = true;
            app.ws.effective.layout.quick_access.clear();
            let mut h = Harness::builder().with_size(egui::vec2(width, 768.0)).build_ui_state(
                |ui, app: &mut CadApp| {
                    app.logic(&ui.ctx().clone());
                    app.ui(ui);
                },
                app,
            );
            h.run_steps(4);
            h.get_by_label("Sign in").click();
            h.run_steps(3);
            assert_eq!(fake.signs.get(), 1);
            assert!(h.query_by_label("Connecting account...").is_some());
            assert!(h.query_by_label("Connect your UbotBuild account").is_some());
            h.get_by_label("Connecting account...").click();
            h.run_steps(2);
            assert_eq!(fake.signs.get(), 1, "opening the account panel must not queue another sign-in");
            if let Ok(path) = std::env::var("UBOTCAD_ACCOUNT_SHOT") {
                h.render().unwrap().save(path).unwrap();
            }
            h.get_by_label("Cancel sign-in").click();
            h.run_steps(3);
            assert_eq!(fake.cancels.get(), 1);
            assert!(h.query_by_label("Sign in").is_some());
        }
    }

    #[test]
    fn account_notice_goes_to_status() {
        let fake = Rc::new(Fake::default());
        fake.summary.borrow_mut().notice = Some("Licence expired".into());
        let mut app = app_with(&fake);
        super::poll(&mut app);
        assert_eq!(app.status.as_ref().map(|s| s.0.as_str()), Some("Licence expired"));

        app.status = None;
        super::poll(&mut app);
        assert!(app.status.is_none(), "an unchanged notice is not posted again");

        fake.summary.borrow_mut().notice = Some("Signed out".into());
        super::poll(&mut app);
        assert_eq!(app.status.as_ref().map(|s| s.0.as_str()), Some("Signed out"));
    }

    /// A host that translates its notice when asked, as the desktop host does.
    struct Translating;

    impl AccountHost for Translating {
        fn summary(&self) -> AccountSummary {
            AccountSummary { notice: Some(crate::i18n::t("Sign out").to_owned()), ..AccountSummary::default() }
        }
        fn sign_in(&self) {}
        fn sign_out(&self) {}
    }

    #[test]
    fn account_notice_is_translated_into_the_interface_language() {
        let host: Rc<dyn AccountHost> = Rc::new(Translating);
        let mut app = CadApp::new(Session::empty(), Services { account: Some(host), ..Services::default() });
        app.ui.interface_language = crate::i18n::Preference::parse("vi").unwrap();
        super::poll(&mut app);
        assert_eq!(app.status.as_ref().map(|s| s.0.as_str()), Some("Đăng xuất"));
    }

    #[test]
    fn account_choose_org_calls_host() {
        let fake = Rc::new(Fake::default());
        fake.summary.borrow_mut().orgs = vec![super::OrgChoice { id: "org-a".into(), name: "Acme".into() }];
        let app = app_with(&fake);
        let host = app.services.account.clone().unwrap();
        super::choose_org(&host, "org-a");
        assert_eq!(*fake.chosen.borrow(), ["org-a"]);
    }
}
