//! Opening drawings without freezing the window (#694). A file is read and decoded on a worker
//! thread (the slow part of OPEN, which needs no session); the UI shows an "Opening ..." card with
//! a spinner and the elapsed time and keeps painting. The finished drawing is added to the session
//! on the UI thread. The web build has no threads and opens synchronously.

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use cadcraft_engine::cmd::file::{ReadFile, read_file};

use crate::theme::Tokens;

type Outcome = Result<ReadFile, String>;

/// Whether `a` and `b` name the same file: the same resolved path when both exist, else the same
/// spelling (separators and, on Windows, letter case aside).
pub fn same_file(a: &str, b: &str) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    if let (Ok(x), Ok(y)) = (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        return x == y;
    }
    let norm = |s: &str| {
        let s = s.trim().replace('\\', "/");
        if cfg!(windows) { s.to_lowercase() } else { s }
    };
    !a.trim().is_empty() && norm(a) == norm(b)
}

struct Job {
    path: String,
    started: Instant,
    rx: Receiver<Outcome>,
}

/// The files being read in the background, oldest first.
#[derive(Default)]
pub struct Opening {
    jobs: Vec<Job>,
}

impl Opening {
    /// Start reading `path` on a worker thread.
    pub fn start(&mut self, path: &str) {
        let (tx, rx) = channel();
        let p = path.to_string();
        let spawned = std::thread::Builder::new().name("cadcraft-open".into()).spawn(move || {
            let _ = tx.send(read_file(&p));
        });
        if spawned.is_err() {
            // No thread to read on: report it like any other failed open.
            let (tx, rx2) = channel();
            let _ = tx.send(Err(format!("open: {path}: could not start a reader thread")));
            self.jobs.push(Job { path: path.to_string(), started: Instant::now(), rx: rx2 });
            return;
        }
        self.jobs.push(Job { path: path.to_string(), started: Instant::now(), rx });
    }

    /// Whether `path` is being read now.
    pub fn reading(&self, path: &str) -> bool {
        self.jobs.iter().any(|j| same_file(&j.path, path))
    }

    /// Whether any file is still being read.
    pub fn busy(&self) -> bool {
        !self.jobs.is_empty()
    }

    /// The finished reads, as (path, result). A reader that died without answering is an error.
    pub fn poll(&mut self) -> Vec<(String, Outcome)> {
        let mut done = Vec::new();
        self.jobs.retain(|j| match j.rx.try_recv() {
            Ok(r) => {
                done.push((j.path.clone(), r));
                false
            }
            Err(TryRecvError::Empty) => true,
            Err(TryRecvError::Disconnected) => {
                done.push((j.path.clone(), Err(format!("open: {}: the file could not be read", j.path))));
                false
            }
        });
        done
    }

    /// The text of the card: the file and how long it has taken, or how many files are queued.
    fn label(&self) -> Option<String> {
        let first = self.jobs.first()?;
        let name = std::path::Path::new(&first.path).file_name().map_or_else(|| first.path.clone(), |n| n.to_string_lossy().to_string());
        let secs = first.started.elapsed().as_secs_f32();
        let more = self.jobs.len() - 1;
        Some(if more == 0 { format!("Opening {name}... {secs:.0} s") } else { format!("Opening {name} and {more} more... {secs:.0} s") })
    }

    /// Paint the card in the middle of the window and keep frames coming while files load.
    pub fn show(&self, ctx: &egui::Context) {
        let Some(label) = self.label() else { return };
        let t = Tokens::get();
        egui::Area::new(egui::Id::new("cc_opening"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(t.panel)
                    .stroke(egui::Stroke::new(1.0, t.accent))
                    .corner_radius(6.0)
                    .inner_margin(egui::Margin::symmetric(18, 12))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().color(t.accent));
                            ui.label(egui::RichText::new(label).color(t.text));
                        });
                    });
            });
        ctx.request_repaint_after(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use cadcraft_engine::Session;

    use crate::{CadApp, Services};

    /// Opening starts in the background (the UI is not blocked), shows the card, and a file that
    /// cannot be read is reported like a failed OPEN without adding a drawing.
    #[test]
    fn open_path_reads_in_the_background_and_reports_failure() {
        let mut app = CadApp::new(Session::new(), Services { pick_open: None, pick_save: None, ..Services::default() });
        let before = app.session.docs.len();
        let missing = std::env::temp_dir().join(format!("cadcraft-missing-{}.dxf", std::process::id()));
        let p = missing.to_string_lossy().to_string();
        app.open_path(&p);
        assert!(app.opening.busy() || app.status.is_some(), "the read starts in the background");
        let t = Instant::now();
        while app.opening.busy() && t.elapsed() < Duration::from_secs(10) {
            app.finish_opening();
            std::thread::sleep(Duration::from_millis(5));
        }
        app.finish_opening();
        assert!(!app.opening.busy());
        assert_eq!(app.session.docs.len(), before);
        let (msg, _) = app.status.clone().unwrap_or_default();
        assert!(msg.contains(&p), "status reports the file: {msg}");
        assert!(app.session.log.iter().any(|l| l.contains(&p)));
    }

    /// Góp ý 16/11 mục 11: opening a drawing that is open already brings its tab forward instead
    /// of a second, independent copy.
    #[test]
    fn opening_an_open_drawing_switches_to_it() {
        let mut app = CadApp::new(Session::new(), Services { pick_open: None, pick_save: None, ..Services::default() });
        let p = std::env::temp_dir().join(format!("cadcraft-open-twice-{}.dxf", std::process::id())).to_string_lossy().to_string();
        app.session.new_drawing(false);
        let n = app.session.docs.len();
        assert!(n >= 2);
        if let Some(d) = app.session.docs.first_mut() {
            d.path = Some(p.clone());
        }
        app.session.active = n - 1;
        app.open_path(&p.replace('/', "\\"));
        assert_eq!(app.session.active, 0);
        assert_eq!(app.session.docs.len(), n, "no second copy");
        assert!(!app.opening.busy(), "nothing is read again");
    }

    #[test]
    fn same_file_ignores_separators_and_windows_case() {
        assert!(super::same_file("C:/a/B.dwg", "C:\\a\\B.dwg"));
        assert!(!super::same_file("C:/a/B.dwg", "C:/a/C.dwg"));
        assert!(!super::same_file("", ""));
        if cfg!(windows) {
            assert!(super::same_file("c:/A/b.DWG", "C:\\a\\B.dwg"));
        }
    }

    #[test]
    fn card_text_names_the_file_and_counts_queued_ones() {
        let mut o = super::Opening::default();
        assert!(o.label().is_none());
        o.start("/nonexistent/dir/a.dxf");
        o.start("/nonexistent/dir/b.dxf");
        let l = o.label().unwrap_or_default();
        assert!(l.starts_with("Opening a.dxf and 1 more"), "{l}");
    }
}
