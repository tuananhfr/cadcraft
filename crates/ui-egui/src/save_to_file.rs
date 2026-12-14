//! "Save to the drawing's own file every N minutes" (Options ▸ Open and Save; off by default).
//!
//! SAVETIME keeps recovery copies elsewhere and never touches the drawing's file; this saves the
//! drawings with unsaved changes back to the file they were opened from or saved to, as QSAVE does.
//! Only drawings that can be saved without asking anything are saved: on the desktop those with a
//! path, on the web those whose file the browser already lets the app write
//! ([`crate::Services::saves_in_place`]). Nothing is saved while a command runs, a close prompt is
//! open or a LISP routine is busy; the next frame after that tries again.

use serde_json::{Value, json};

use crate::CadApp;

/// The longest period the option takes, in minutes.
pub const MAX_MINUTES: u32 = 600;

/// Every frame: save when the period is up.
pub fn tick(app: &mut CadApp, ctx: &egui::Context) {
    let minutes = app.ui.save_to_file_minutes;
    if minutes == 0 {
        app.save_to_file_due = None;
        return;
    }
    let now = crate::now_ms();
    let period = f64::from(minutes) * 60_000.0;
    let due = *app.save_to_file_due.get_or_insert(now + period);
    if now < due {
        ctx.request_repaint_after(std::time::Duration::from_millis((due - now).clamp(1000.0, 60_000.0) as u64));
        return;
    }
    if app.session.current_prompt().is_some() || app.close_prompt().is_some() || app.session.lisp_busy() {
        return;
    }
    app.save_to_file_due = Some(now + period);
    let saved = save_now(app);
    if saved > 0 {
        app.set_status(crate::tf!("Saved {n} drawing(s) to their files", n = saved));
    }
}

/// Whether drawing `i` would be saved now: it has unsaved changes and a file it can be written to
/// without asking.
fn saves(app: &CadApp, i: usize) -> bool {
    let Some(d) = app.session.docs.get(i) else { return false };
    let Some(path) = d.path.as_deref().filter(|_| d.is_dirty()) else { return false };
    // The Block Editor's open changes are the user's to save (BSAVE) first.
    if d.block_edit.is_some() || app.drawing_save_pending(d) {
        return false;
    }
    app.services.saves_in_place.as_ref().is_none_or(|f| f(path))
}

/// Save every drawing [`saves`] picks to its file; the active drawing stays active. Returns how
/// many were saved.
pub fn save_now(app: &mut CadApp) -> usize {
    let active = app.session.active;
    let mut saved = 0;
    for i in 0..app.session.docs.len() {
        if !saves(app, i) {
            continue;
        }
        if app.session.active != i {
            let _ = app.run("document.switch", json!({ "index": i }));
        }
        match app.run("qsave", Value::Null) {
            Ok(_) => saved += 1,
            Err(e) => {
                let title = app.session.docs.get(i).map(|d| d.title.clone()).unwrap_or_default();
                app.session.echo(crate::tf!("{title} was not saved: {e}", title = title, e = e));
            }
        }
    }
    if app.session.active != active && active < app.session.docs.len() {
        let _ = app.run("document.switch", json!({ "index": active }));
    }
    saved
}

#[cfg(test)]
mod tests {
    use cadcraft_engine::Session;
    use cadcraft_engine::cmd::file::{IoHooks, set_io};
    use serde_json::json;

    use super::save_now;
    use crate::{CadApp, Services};

    /// Drawings named `titles`; those in `files` have a file in the temp folder.
    fn app_with(titles: &[&str], files: &[&str]) -> (CadApp, Vec<std::path::PathBuf>) {
        static NEXT_CASE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let case = NEXT_CASE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        set_io(IoHooks { read: |_, _| Err("no reader in tests".into()), write: |d, _| Ok(cadcraft_io::write_dxf(d).into_bytes()), plot: None });
        // QSAVE can request a specific drawing version, as it does on desktop.
        cadcraft_engine::cmd::file::set_write_as(|d, name, o| {
            cadcraft_io::write_with(d, name, &cadcraft_io::SaveOptions { version: o.version, binary: o.binary }).map_err(|e| e.to_string())
        });
        let mut app = CadApp::new(Session::empty(), Services::default());
        let mut paths = Vec::new();
        for t in titles {
            app.session.new_drawing(false);
            let d = app.session.docs.last_mut().unwrap();
            d.title = (*t).to_string();
            if files.contains(t) {
                let path = std::env::temp_dir().join(format!("cadcraft-save-to-file-{}-{case}-{t}.dxf", std::process::id()));
                let _ = std::fs::remove_file(&path);
                d.path = Some(path.to_string_lossy().to_string());
                paths.push(path);
            }
        }
        (app, paths)
    }

    fn dirty(app: &mut CadApp, i: usize) {
        app.session.execute("document.switch", &json!({ "index": i })).unwrap();
        app.session.execute("circle", &json!({ "center": [0, 0], "radius": 1 })).unwrap();
        assert!(app.session.docs[i].is_dirty());
    }

    #[test]
    fn off_by_default() {
        let (app, _) = app_with(&["A"], &[]);
        assert_eq!(app.ui.save_to_file_minutes, 0);
        assert!(!app.prefs_json().contains("saveToFileMinutes"));
    }

    #[test]
    fn saves_dirty_drawings_with_a_file_and_keeps_the_active_one() {
        let (mut app, paths) = app_with(&["A", "B", "C"], &["A", "B"]);
        dirty(&mut app, 0);
        dirty(&mut app, 2);
        assert!(!app.session.docs[1].is_dirty());
        assert_eq!(app.session.active, 2);
        assert_eq!(save_now(&mut app), 1, "only the drawing with a file and changes");
        assert!(!app.session.docs[0].is_dirty());
        assert!(paths[0].exists(), "written to its own file");
        assert!(!paths[1].exists(), "an unchanged drawing is not rewritten");
        assert!(app.session.docs[2].is_dirty(), "a drawing with no file is left for the user");
        assert_eq!(app.session.active, 2);
        for p in paths {
            let _ = std::fs::remove_file(p);
        }
    }

    #[test]
    fn the_host_decides_which_files_can_be_written_silently() {
        let (mut app, paths) = app_with(&["A"], &["A"]);
        dirty(&mut app, 0);
        app.services.saves_in_place = Some(Box::new(|_| false));
        assert_eq!(save_now(&mut app), 0);
        assert!(app.session.docs[0].is_dirty());
        assert!(!paths[0].exists());
    }

    #[test]
    fn the_period_is_kept_only_when_on() {
        let (mut app, _) = app_with(&["A"], &[]);
        app.load_prefs(r#"{"saveToFileMinutes": 5}"#);
        assert_eq!(app.ui.save_to_file_minutes, 5);
        assert!(app.prefs_json().contains(r#""saveToFileMinutes":5"#));
        app.load_prefs(r#"{"saveToFileMinutes": 100000}"#);
        assert_eq!(app.ui.save_to_file_minutes, 5, "out of range is ignored");
    }
}
