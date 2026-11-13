//! The update window's side of an install: what stage the copy that finishes an update is at, and how far Windows Installer has
//! got, read from its log as it writes it. The copy no longer shows Windows Installer's own grey progress box (`/passive`): it runs
//! the installer with no interface of its own (`/qn`), started with administrator rights through Windows' own permission prompt,
//! and draws UbotCAD's window instead (`update_window.rs`). Everything here is plain logic, so it is tested without Windows.
//! Ported from UbotBIM (`bimcraft/crates/update/src/progress.rs`), so both products' updates look and read the same.

use std::path::Path;
use std::time::Duration;

/// Where the copy is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Waiting for the app to close (it hands over and exits).
    Closing,
    /// Checking the downloaded installer once more.
    Checking,
    /// Windows is asking for permission to install (the UAC prompt is up).
    Permission,
    /// Windows Installer is at work: how far, 0 to 100, and the step it is on.
    Installing { percent: u8, step: Step },
    /// Installed: the new version is being started.
    Done,
    /// It did not go in: why. The old version is still there and runs.
    Failed(Failure),
}

/// What Windows Installer is doing, as the window says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Preparing,
    RemovingOld,
    CopyingFiles,
    Registering,
    Finishing,
}

impl Step {
    /// The step in Vietnamese, for the window.
    pub fn label(self) -> &'static str {
        match self {
            Step::Preparing => "Đang chuẩn bị cài đặt…",
            Step::RemovingOld => "Đang gỡ phiên bản cũ…",
            Step::CopyingFiles => "Đang chép tệp chương trình…",
            Step::Registering => "Đang đăng ký với Windows…",
            Step::Finishing => "Đang hoàn tất…",
        }
    }
}

/// Why an update did not go in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The permission prompt was answered No (or closed).
    Declined,
    /// Another installation is running (Windows Installer 1618).
    Busy,
    /// The downloaded file is not the one that was checked, or not an update's file.
    Invalid,
    /// Windows Installer could not be started: the reason.
    NotStarted(String),
    /// Windows Installer exited with this code.
    Installer(i32),
}

impl Failure {
    /// The reason in Vietnamese, for the window: `name` is the product, `version` the one still installed.
    pub fn message(&self, name: &str, version: &str) -> String {
        let kept = format!("{name} vẫn giữ bản {version}, dữ liệu của bạn không bị ảnh hưởng.");
        match self {
            Failure::Declined => format!("Windows chưa được cho phép cài đặt. {kept}"),
            Failure::Busy => format!("Windows đang chạy một bộ cài khác. Hãy đợi bộ cài đó xong rồi bấm Thử lại. {kept}"),
            Failure::Invalid => format!("Gói cập nhật đã tải không còn nguyên vẹn. Hãy mở lại {name} và tải lại bản cập nhật. {kept}"),
            Failure::NotStarted(why) => format!("Không khởi động được trình cài đặt của Windows ({why}). {kept}"),
            Failure::Installer(1603) => {
                format!("Trình cài đặt của Windows báo lỗi khi cài (mã 1603). Hãy thử lại; nếu vẫn lỗi, tải bộ cài trên ubotbuild.com. {kept}")
            }
            Failure::Installer(1638) => {
                format!("Máy đã có một bản {name} khác cài theo cách khác. Hãy gỡ bản đó trong Cài đặt Windows rồi cài lại. {kept}")
            }
            Failure::Installer(code) => format!("Trình cài đặt của Windows dừng với mã {code}. {kept}"),
        }
    }

    /// Whether trying again could help (the prompt declined, another installer running, an installer error).
    pub fn retryable(&self) -> bool {
        !matches!(self, Failure::Invalid)
    }

    /// What UbotCAD, opened again, is told (`--update-failed <code>`): Windows Installer's exit code, `start` when it could not
    /// be started (as before the update window), `checksum` for a file that is not the one downloaded (as a download says it).
    pub fn code(&self) -> String {
        match self {
            Failure::Declined => "1223".into(),
            Failure::Busy => "1618".into(),
            Failure::Invalid => "checksum".into(),
            Failure::NotStarted(_) => "start".into(),
            Failure::Installer(code) => code.to_string(),
        }
    }
}

/// What Windows Installer's exit code means: success (restart requested or started included), or why not.
pub fn outcome(code: i32) -> Result<(), Failure> {
    match code {
        0 | 1641 | 3010 => Ok(()),
        1223 | 1602 => Err(Failure::Declined),
        1618 => Err(Failure::Busy),
        1619 | 1620 => Err(Failure::Invalid),
        other => Err(Failure::Installer(other)),
    }
}

/// The version an update's installer is for, from its name (`UbotCAD-<version>.msi`, see `self_update::installer_path`): none for
/// another name.
pub fn version_of(msi: &Path) -> Option<String> {
    let name = msi.file_name()?.to_str()?;
    let version = name.strip_prefix("UbotCAD-")?.strip_suffix(".msi")?;
    let number = |part: &str| !part.is_empty() && part.len() <= 9 && part.bytes().all(|b| b.is_ascii_digit());
    let parts: Vec<&str> = version.split('.').collect();
    (parts.len() == 3 && parts.iter().all(|p| number(p))).then(|| version.to_owned())
}

/// Turns Windows Installer's verbose log, read as it grows, into a percentage that only goes up. The actions a package runs
/// are known landmarks; between them, and while the install script runs (`InstallFinalize`, where the files are really
/// copied), the bar creeps on with time and with every operation the log lists, so it never sits still while work is done and
/// never reaches the end before the installer does.
#[derive(Clone, Debug)]
pub struct LogProgress {
    percent: f32,
    /// The landmark reached and the next one: the bar creeps from one towards the other.
    floor: f32,
    ceiling: f32,
    step: Step,
    /// What was read of the log that ended mid-line, kept for the next read.
    partial: String,
}

impl Default for LogProgress {
    fn default() -> Self {
        LogProgress { percent: 2.0, floor: 2.0, ceiling: 15.0, step: Step::Preparing, partial: String::new() }
    }
}

/// Actions Windows Installer logs (`Action start hh:mm:ss: Name.`), where they put the bar, and the next landmark's place.
const LANDMARKS: [(&str, f32, f32, Step); 12] = [
    ("FindRelatedProducts", 4.0, 10.0, Step::Preparing),
    ("CostFinalize", 8.0, 14.0, Step::Preparing),
    ("InstallValidate", 12.0, 20.0, Step::Preparing),
    ("InstallInitialize", 16.0, 24.0, Step::Preparing),
    ("RemoveExistingProducts", 20.0, 40.0, Step::RemovingOld),
    ("RemoveFiles", 40.0, 46.0, Step::CopyingFiles),
    ("InstallFiles", 46.0, 56.0, Step::CopyingFiles),
    ("CreateShortcuts", 56.0, 60.0, Step::Registering),
    ("WriteRegistryValues", 58.0, 62.0, Step::Registering),
    ("RegisterProduct", 60.0, 64.0, Step::Registering),
    ("PublishProduct", 62.0, 66.0, Step::Registering),
    ("InstallFinalize", 66.0, 97.0, Step::Finishing),
];

impl LogProgress {
    /// Reads more of the log (`text`, as it came: it may end mid-line).
    pub fn feed(&mut self, text: &str) {
        self.partial.push_str(text);
        let Some(end) = self.partial.rfind('\n') else { return };
        let complete: String = self.partial.drain(..=end).collect();
        for line in complete.lines() {
            self.line(line);
        }
    }

    fn line(&mut self, line: &str) {
        if let Some(rest) = line.find("Action start ").map(|i| &line[i + "Action start ".len()..]) {
            let action = rest.split_once(": ").map_or("", |(_, a)| a).trim().trim_end_matches('.');
            if let Some(&(_, at, next, step)) = LANDMARKS.iter().find(|(name, ..)| *name == action)
                && at >= self.floor
            {
                self.floor = at;
                self.ceiling = next;
                self.step = step;
                self.percent = self.percent.max(at);
            }
        } else if line.contains("Executing op: ") && self.step != Step::Preparing {
            // Each operation of the install script: a small step towards the next landmark.
            self.percent += (self.ceiling - self.percent) * 0.02;
        }
    }

    /// Lets time move the bar: `elapsed` since the last call. Halfway to the next landmark every few seconds, never past it.
    pub fn tick(&mut self, elapsed: Duration) {
        let share = 1.0 - (-elapsed.as_secs_f32() / 6.0).exp();
        self.percent = (self.percent + (self.ceiling - self.percent) * share).max(self.floor);
    }

    pub fn percent(&self) -> u8 {
        self.percent.clamp(0.0, 99.0) as u8
    }

    /// The step alone (the window reads it from [`Self::stage`]).
    #[cfg(test)]
    pub fn step(&self) -> Step {
        self.step
    }

    pub fn stage(&self) -> Stage {
        Stage::Installing { percent: self.percent(), step: self.step }
    }
}

/// Text of Windows Installer's log as read from disk: UTF-16 (with its byte-order mark) or the system code page (read as UTF-8,
/// lossily: only the ASCII action names matter).
pub fn decode(bytes: &[u8], utf16: bool) -> String {
    if utf16 {
        let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|p| u16::from_le_bytes(*p)).collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn the_version_comes_from_the_installer_s_name() {
        assert_eq!(version_of(&PathBuf::from("C:/Users/An/AppData/Local/Temp/UbotCAD-update/UbotCAD-0.10.24.msi")).as_deref(), Some("0.10.24"));
        assert_eq!(version_of(&PathBuf::from("UbotCAD-1.0.0.msi")).as_deref(), Some("1.0.0"));
        assert_eq!(version_of(&PathBuf::from("thesis.docx")), None);
        assert_eq!(version_of(&PathBuf::from("UbotCAD-x.y.msi")), None);
        assert_eq!(version_of(&PathBuf::from("UbotCAD-0.10.msi")), None);
        assert_eq!(version_of(&PathBuf::from("UbotCAD-0.10.24.1.msi")), None);
        assert_eq!(version_of(&PathBuf::from("UbotCAD-0.10.24.log")), None);
    }

    #[test]
    fn the_next_start_is_told_a_short_code() {
        assert_eq!(Failure::Declined.code(), "1223");
        assert_eq!(Failure::Busy.code(), "1618");
        assert_eq!(Failure::Invalid.code(), "checksum");
        assert_eq!(Failure::NotStarted("x".into()).code(), "start");
        assert_eq!(Failure::Installer(1603).code(), "1603");
    }

    #[test]
    fn exit_codes_say_what_happened() {
        assert_eq!(outcome(0), Ok(()));
        assert_eq!(outcome(3010), Ok(()));
        assert_eq!(outcome(1641), Ok(()));
        assert_eq!(outcome(1223), Err(Failure::Declined));
        assert_eq!(outcome(1602), Err(Failure::Declined));
        assert_eq!(outcome(1618), Err(Failure::Busy));
        assert_eq!(outcome(1620), Err(Failure::Invalid));
        assert_eq!(outcome(1603), Err(Failure::Installer(1603)));
        assert!(!Failure::Invalid.retryable() && Failure::Busy.retryable());
    }

    #[test]
    fn every_failure_says_the_old_version_stays() {
        for failure in
            [Failure::Declined, Failure::Busy, Failure::Invalid, Failure::NotStarted("x".into()), Failure::Installer(1603), Failure::Installer(5)]
        {
            let text = failure.message("UbotCAD", "0.1.5");
            assert!(text.contains("vẫn giữ bản 0.1.5"), "{text}");
        }
    }

    #[test]
    fn the_bar_follows_the_installer_s_actions_and_only_goes_up() {
        let mut p = LogProgress::default();
        let start = p.percent();
        p.feed("MSI (c) (1C:20) [10:00:00:000]: Doing action: INSTALL\nAction start 10:00:01: FindRelatedProducts.\n");
        assert!(p.percent() >= 4 && p.percent() > start);
        p.feed("Action start 10:00:02: RemoveExistingProducts.\nAction start 10:00:03: InstallFi");
        assert_eq!(p.step(), Step::RemovingOld);
        p.feed("les.\n");
        assert_eq!(p.step(), Step::CopyingFiles);
        let before = p.percent();
        // An earlier landmark seen again (the old version's removal logs its own actions) does not move the bar back.
        p.feed("Action start 10:00:04: CostFinalize.\n");
        assert_eq!(p.percent(), before);
        assert_eq!(p.step(), Step::CopyingFiles);
        p.feed("Action start 10:00:05: InstallFinalize.\n");
        let at = p.percent();
        for _ in 0..50 {
            p.feed("MSI (s) (A0:B4) [10:00:06:000]: Executing op: FileCopy(SourceName=x)\n");
        }
        assert!(p.percent() > at);
        p.tick(Duration::from_secs(600));
        assert!(p.percent() <= 97, "never at the end before the installer is: {}", p.percent());
    }

    #[test]
    fn time_moves_the_bar_but_not_past_the_next_landmark() {
        let mut p = LogProgress::default();
        p.tick(Duration::from_secs(3));
        let moved = p.percent();
        assert!(moved > 2);
        p.tick(Duration::from_secs(1000));
        assert!(p.percent() <= 15);
    }

    #[test]
    fn a_utf16_log_reads_as_text() {
        let bytes: Vec<u8> = "Action start 1: InstallFiles.\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut p = LogProgress::default();
        p.feed(&decode(&bytes, true));
        assert_eq!(p.step(), Step::CopyingFiles);
    }
}
