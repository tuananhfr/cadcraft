//! Licence gate (feature `licensing`): drawing edits need a signed lease from ubotbuild.com, which the
//! user gets by signing in there (PI ID) and confirming UbotCAD on this device, as for UbotBIM.
//!
//! The account's network calls run on a worker thread ([`account`]); the edit policy and the Account
//! dialog read only its cached state, so the UI never waits for the network. Administrators revoke
//! access at ubotbuild.com/backend/admin/people/ubotcad.

mod account;
mod lease;
mod onboarding;

use std::rc::Rc;
use std::sync::Arc;

use cadcraft_engine::EditPolicy;
use cadcraft_ui_egui::CadApp;
use cadcraft_ui_egui::account::{AccountHost, AccountSummary};
use cadcraft_ui_egui::i18n;

use account::Account;

// English i18n keys, like the account messages (`ui-egui/src/i18n/vi.tsv`).
pub const VIEW_ONLY: &str = "UbotCAD is view only: sign in with your UbotBuild account (Help > Account) to edit drawings";
pub const UNAVAILABLE: &str = "Signing in is unavailable on this machine; edits are disabled";

/// Refuses edits while the account's cached lease does not permit them; never blocks.
struct LeasePolicy(Arc<Account>);

impl EditPolicy for LeasePolicy {
    fn check(&self) -> Result<(), String> {
        let view = self.0.view();
        if view.allowed { Ok(()) } else { Err(if view.signed_in { view.message } else { VIEW_ONLY }.to_owned()) }
    }
}

/// The Account dialog's view of the account; runs on the UI thread every frame.
struct Host(Arc<Account>);

impl AccountHost for Host {
    fn summary(&self) -> AccountSummary {
        summary(&self.0.view())
    }
    fn sign_in(&self) {
        self.0.sign_in();
    }
    fn sign_out(&self) {
        self.0.sign_out();
    }
    fn cancel_sign_in(&self) {
        self.0.cancel_sign_in();
    }
    fn ready(&self) -> bool {
        self.0.view().ready
    }
    fn retry(&self) {
        self.0.refresh();
    }
}

fn summary(view: &account::View) -> AccountSummary {
    let signing_in = view.busy && view.message == account::WAITING;
    AccountSummary {
        signed_in: view.signed_in,
        signing_in,
        user: view.name.clone(),
        plan: if view.allowed { "UbotCAD".to_owned() } else { i18n::t("View only").to_owned() },
        offline_until: view.until.and_then(vietnam_time),
        notice: (view.message != account::CHECKING).then(|| i18n::t(view.message).to_owned()),
        refused: (!view.allowed && view.signed_in).then(|| i18n::t(view.message).to_owned()),
        can_retry: view.signed_in && !view.allowed && !view.busy,
        ..AccountSummary::default()
    }
}

/// `dd/mm/yyyy HH:MM` in Vietnam time (UTC+7, no daylight saving), where UbotCAD's users are.
fn vietnam_time(unix: i64) -> Option<String> {
    let local = unix.checked_add(7 * 3600)?;
    let (days, secs) = (local.div_euclid(86_400), local.rem_euclid(86_400));
    let z = days.checked_add(719_468)?;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = era.checked_mul(400)?.checked_add(yoe)?.checked_add(i64::from(month <= 2))?;
    Some(format!("{day:02}/{month:02}/{year:04} {:02}:{:02}", secs / 3600, secs % 3600 / 60))
}

/// Refuses every edit when the credential store could not be opened at all.
struct Unavailable;

impl EditPolicy for Unavailable {
    fn check(&self) -> Result<(), String> {
        Err(UNAVAILABLE.to_owned())
    }
}

/// Gates `app`'s drawing edits on the ubotbuild.com lease and gives it the Account dialog. On the
/// first start of this version (or when a ubotcad://connect link opened the app) it asks to sign in.
pub fn install(app: &mut CadApp, wake: impl Fn() + Send + Sync + 'static, startup_dir: Option<&std::path::Path>, explicit: bool) {
    #[cfg(windows)]
    let store = account::OsStore::open().map(|s| Box::new(s) as Box<dyn account::Store>);
    #[cfg(not(windows))]
    let store: Result<Box<dyn account::Store>, &str> = Err(UNAVAILABLE);
    let (store, key) = match (store, lease::public_key()) {
        (Ok(store), Ok(key)) => (store, key),
        _ => {
            // Failing open would let anyone unlock editing by breaking the credential store.
            log::error!("licensing: no credential store or lease key; edits are disabled");
            app.session.set_edit_policy(Box::new(Unavailable));
            return;
        }
    };
    let open: account::Opener = Arc::new(|url: &str| open::that(url).map_err(|e| e.to_string()));
    let account = Account::start(store, account::API.to_owned(), key, open, wake);
    app.session.set_edit_policy(Box::new(LeasePolicy(account.clone())));
    app.services.account = Some(Rc::new(Host(account)));
    let first = startup_dir.is_some_and(onboarding::claim);
    if first || explicit {
        app.account.connect_when_ready(explicit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_access_ends_in_vietnam_time() {
        assert_eq!(vietnam_time(0).as_deref(), Some("01/01/1970 07:00"));
        assert_eq!(vietnam_time(1_793_664_000).as_deref(), Some("03/11/2026 07:00"));
        assert!(vietnam_time(i64::MAX).is_none());
    }

    fn view(allowed: bool, signed_in: bool, busy: bool, message: &'static str) -> account::View {
        account::View { allowed, name: signed_in.then(|| "An".to_owned()), until: allowed.then_some(0), message, busy, signed_in, ready: true }
    }

    #[test]
    fn the_dialog_shows_why_editing_is_off_and_offers_a_retry() {
        let s = summary(&view(true, true, false, account::SIGNED_IN));
        assert!(s.signed_in && s.refused.is_none() && s.offline_until.is_some());
        let s = summary(&view(false, true, false, account::REVOKED));
        assert!(s.refused.is_some() && s.can_retry);
        let s = summary(&view(false, false, true, account::WAITING));
        assert!(s.signing_in && !s.signed_in && s.refused.is_none());
        assert!(summary(&view(false, false, false, account::CHECKING)).notice.is_none());
    }

    #[test]
    fn edits_are_refused_until_the_lease_permits_them() {
        let account = Account::start(
            Box::new(account::tests::MemoryStore::default()),
            "http://127.0.0.1:9".into(),
            [0; 32],
            Arc::new(|_: &str| Err("no browser".into())),
            || {},
        );
        assert_eq!(LeasePolicy(account).check(), Err(VIEW_ONLY.to_owned()));
    }
}
