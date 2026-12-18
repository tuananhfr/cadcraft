//! The UbotBuild apps the assistant sends the user to when a drawing needs a calculation UbotCAD does not make:
//! PI Sàn (UbotSlab, flat slabs) and PI Kết cấu (UbotStructure, frames).
//!
//! The assistant writes a link `ubot-app://ubotslab` or `ubot-app://ubotstructure`; the panel shows it as a button. The
//! button starts the app installed on this computer (found from the folder its installer keeps under
//! `HKLM\Software\<App>\InstallFolder`, then the default Program Files folder; only a local program of the app's own name
//! is ever started). When the app is not installed the button says so and opens the app's page on ubotbuild.com: it never
//! looks like a launch that did not happen (UbotSlab × UbotCAD P0, SC-037).
//!
//! PI Sàn is started with the drawing the chat belongs to and the chat asking ([`Launch`]): `--ubotcad-drawing <key>` (the
//! drawing's 32-hex key, the same after save and SAVEAS) and `--ubotcad-chat <id>` (pi-core's session id), so the handoff
//! UbotSlab writes names that task without anyone typing an id. Only a valid key and a plain id are passed, never text.
use std::path::PathBuf;
use std::sync::Mutex;

/// How long an "installed or not" answer is kept: the registry is not read every frame.
const INSTALLED_FOR_MS: f64 = 10_000.0;

/// What an app is opened for: the drawing the chat belongs to and the chat.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launch {
    pub drawing_key: Option<String>,
    pub chat: Option<String>,
}

impl Launch {
    /// Where the panel leaves it for the message buttons of this frame (egui's temporary memory).
    pub fn id() -> egui::Id {
        egui::Id::new("ubotapps_launch")
    }

    /// The arguments for PI Sàn: a valid drawing key and a plain chat id only.
    pub fn args(&self) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(key) = self.drawing_key.as_deref().filter(|k| cadcraft_doc::valid_agent_key(k)) {
            args.extend(["--ubotcad-drawing".to_string(), key.to_string()]);
        }
        if let Some(chat) = self.chat.as_deref().filter(|c| plain_id(c)) {
            args.extend(["--ubotcad-chat".to_string(), chat.to_string()]);
        }
        args
    }
}

/// 1–64 letters, digits, `-` or `_`: an id, never an argument of its own or a path.
fn plain_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && !id.starts_with('-') && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The scheme of an app link in an assistant answer.
pub const SCHEME: &str = "ubot-app://";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UbotApp {
    /// PI Sàn: flat-slab strips from a SAFE model.
    Slab,
    /// PI Kết cấu: frame model, analysis and design checks.
    Structure,
}

impl UbotApp {
    /// The app a link names, when it is an app link.
    pub fn from_link(url: &str) -> Option<Self> {
        let url = url.trim();
        let head = url.get(..SCHEME.len())?;
        if !head.eq_ignore_ascii_case(SCHEME) {
            return None;
        }
        match url.get(SCHEME.len()..)?.trim_end_matches('/').to_ascii_lowercase().as_str() {
            "ubotslab" => Some(UbotApp::Slab),
            "ubotstructure" => Some(UbotApp::Structure),
            _ => None,
        }
    }

    /// The installer's folder name, under Program Files and `HKLM\Software`.
    fn folder(self) -> &'static str {
        match self {
            UbotApp::Slab => "UbotSlab",
            UbotApp::Structure => "UbotStructure",
        }
    }

    fn exe(self) -> &'static str {
        match self {
            UbotApp::Slab => "ubotslab.exe",
            UbotApp::Structure => "ubotstructure.exe",
        }
    }

    /// The app's workspace on the web, opened when it is not installed.
    pub fn web(self) -> &'static str {
        match self {
            UbotApp::Slab => "https://ubotbuild.com/san-phang-ubot",
            UbotApp::Structure => "https://ubotbuild.com/ubotstructure/mo-hinh",
        }
    }

    /// The button's words when the app is not on this computer: what it is, and what clicking does instead.
    pub fn missing_label(self) -> &'static str {
        match self {
            UbotApp::Slab => crate::tl!("PI Sàn is not installed on this computer: open its web page"),
            UbotApp::Structure => crate::tl!("PI Kết cấu is not installed on this computer: open its web page"),
        }
    }

    /// The hover text of the button of an app that is not installed.
    pub fn missing_hover(self) -> &'static str {
        crate::tl!("Install the app to open it from UbotCAD with this drawing; the web page does not receive the drawing")
    }

    /// Whether the app is installed, read at most every few seconds.
    pub fn is_installed(self) -> bool {
        static SEEN: Mutex<[Option<(f64, bool)>; 2]> = Mutex::new([None, None]);
        let slot = self as usize;
        let now = crate::now_ms();
        if let Ok(seen) = SEEN.lock()
            && let Some(Some((at, yes))) = seen.get(slot)
            && (0.0..INSTALLED_FOR_MS).contains(&(now - *at))
        {
            return *yes;
        }
        let yes = self.installed().is_some();
        if let Ok(mut seen) = SEEN.lock()
            && let Some(cell) = seen.get_mut(slot)
        {
            *cell = Some((now, yes));
        }
        yes
    }

    /// The button's hover text.
    pub fn hover(self) -> &'static str {
        match self {
            UbotApp::Slab => crate::tl!("Opens UbotSlab (PI Sàn) on this computer, or its page on ubotbuild.com when it is not installed"),
            UbotApp::Structure => {
                crate::tl!("Opens UbotStructure (PI Kết cấu) on this computer, or its page on ubotbuild.com when it is not installed")
            }
        }
    }

    /// The installed program, when there is one.
    pub fn installed(self) -> Option<PathBuf> {
        let exe = self.exe();
        let mut candidates = Vec::new();
        for key in [format!(r"HKLM\Software\{}", self.folder()), format!(r"HKCU\Software\{}", self.folder())] {
            if let Some(folder) = crate::sheetapp::reg_value(&key, Some("InstallFolder")) {
                candidates.push(PathBuf::from(folder.trim().trim_matches('"')).join(exe));
            }
        }
        for var in ["ProgramW6432", "ProgramFiles"] {
            if let Some(dir) = std::env::var_os(var) {
                candidates.push(PathBuf::from(dir).join(self.folder()).join(exe));
            }
        }
        candidates.into_iter().find(|p| crate::sheetapp::valid(p, exe))
    }

    /// The arguments the app is started with: PI Sàn takes the drawing and the chat; PI Kết cấu takes none.
    pub fn args(self, launch: &Launch) -> Vec<String> {
        match self {
            UbotApp::Slab => launch.args(),
            UbotApp::Structure => Vec::new(),
        }
    }

    /// Start the installed app, else open its page in the browser.
    pub fn open(self, ctx: &egui::Context, launch: &Launch) {
        if let Some(exe) = self.installed() {
            match std::process::Command::new(&exe).args(self.args(launch)).spawn() {
                Ok(_) => return,
                Err(e) => log::warn!("could not start {}: {e}", exe.display()),
            }
        }
        ctx.open_url(egui::OpenUrl::new_tab(self.web()));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn only_the_two_app_links_name_an_app() {
        assert_eq!(UbotApp::from_link("ubot-app://ubotslab"), Some(UbotApp::Slab));
        assert_eq!(UbotApp::from_link(" UBOT-APP://UbotStructure/ "), Some(UbotApp::Structure));
        assert_eq!(UbotApp::from_link("ubot-app://ubotcad"), None);
        assert_eq!(UbotApp::from_link("ubot-app://ubotslab/../x"), None);
        assert_eq!(UbotApp::from_link("https://ubotbuild.com/san-phang-ubot"), None);
        assert_eq!(UbotApp::from_link("ubot-app:"), None);
    }

    #[test]
    fn pi_san_gets_the_drawing_and_the_chat_and_nothing_else() {
        let launch = Launch { drawing_key: Some("0123456789abcdef0123456789abcdef".into()), chat: Some("sess_01J-x".into()) };
        assert_eq!(UbotApp::Slab.args(&launch), ["--ubotcad-drawing", "0123456789abcdef0123456789abcdef", "--ubotcad-chat", "sess_01J-x"]);
        assert!(UbotApp::Structure.args(&launch).is_empty());
        for chat in ["--help", "a b", "x;calc", "..\\x", "", &"a".repeat(65)] {
            let bad = Launch { drawing_key: Some("NOT-A-KEY".into()), chat: Some(chat.to_string()) };
            assert!(UbotApp::Slab.args(&bad).is_empty(), "{chat}");
        }
        assert!(UbotApp::Slab.args(&Launch::default()).is_empty());
    }

    #[test]
    fn a_missing_app_says_so_rather_than_pretending_to_launch() {
        for app in [UbotApp::Slab, UbotApp::Structure] {
            assert!(app.missing_label().contains("not installed"));
        }
    }

    #[test]
    fn without_an_install_the_web_page_is_on_ubotbuild() {
        for app in [UbotApp::Slab, UbotApp::Structure] {
            assert!(app.web().starts_with("https://ubotbuild.com/"));
        }
    }
}
