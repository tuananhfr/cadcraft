//! The UbotBuild apps the assistant sends the user to when a drawing needs a calculation UbotCAD does not make:
//! PI Sàn (UbotSlab, flat slabs) and PI Kết cấu (UbotStructure, frames).
//!
//! The assistant writes a link `ubot-app://ubotslab` or `ubot-app://ubotstructure`; the panel shows it as a button. The
//! button starts the app installed on this computer (found from the folder its installer keeps under
//! `HKLM\Software\<App>\InstallFolder`, then the default Program Files folder; only a local program of the app's own name
//! is ever started, with no arguments), else opens the app's page on ubotbuild.com in the browser.
use std::path::PathBuf;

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

    /// Start the installed app, else open its page in the browser.
    pub fn open(self, ctx: &egui::Context) {
        if let Some(exe) = self.installed() {
            match std::process::Command::new(&exe).spawn() {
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
    fn without_an_install_the_web_page_is_on_ubotbuild() {
        for app in [UbotApp::Slab, UbotApp::Structure] {
            assert!(app.web().starts_with("https://ubotbuild.com/"));
        }
    }
}
