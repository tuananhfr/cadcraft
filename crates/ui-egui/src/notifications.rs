//! Dismissible status messages remain available without covering the command line.

use crate::CadApp;
use crate::popup::Centered as _;

#[derive(Clone, Debug)]
pub struct Notice {
    pub message: String,
    pub count: u32,
}

#[derive(Default)]
pub struct Center {
    pub entries: Vec<Notice>,
}

impl Center {
    const LIMIT: usize = 100;
    const MESSAGE_BYTES: usize = 8192;

    pub fn push(&mut self, message: &str) {
        if message.trim().is_empty() {
            return;
        }
        let mut end = message.len().min(Self::MESSAGE_BYTES);
        while !message.is_char_boundary(end) {
            end = end.saturating_sub(1);
        }
        let message = &message[..end];
        if let Some(last) = self.entries.last_mut()
            && last.message == message
        {
            last.count = last.count.saturating_add(1);
            return;
        }
        if self.entries.len() >= Self::LIMIT {
            self.entries.remove(0);
        }
        self.entries.push(Notice { message: message.to_string(), count: 1 });
    }
}

pub fn dialog(app: &mut CadApp, ctx: &egui::Context, open: &mut bool) {
    let mut close = false;
    egui::Window::new(crate::tl!("Notifications")).id(egui::Id::new("notifications")).open(open).default_width(520.0).centered(ctx).show(ctx, |ui| {
        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
            if app.notifications.entries.is_empty() {
                ui.label(crate::tl!("No notifications"));
            }
            for entry in app.notifications.entries.iter().rev() {
                ui.label(&entry.message);
                if entry.count > 1 {
                    ui.weak(format!("×{}", entry.count));
                }
                ui.separator();
            }
        });
        ui.horizontal(|ui| {
            if ui.button(crate::tl!("Clear history")).clicked() {
                app.notifications.entries.clear();
            }
            close = ui.button(crate::tl!("Close")).clicked();
        });
    });
    if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        *open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dismissed_save_errors_remain_bounded_and_repeated_messages_coalesce() {
        let mut app = CadApp::new(cadcraft_engine::Session::new(), crate::Services::default());
        app.set_status("Save failed: permission denied");
        app.status = None;
        assert_eq!(app.notifications.entries[0].message, "Save failed: permission denied");
        app.set_status("Save failed: permission denied");
        assert_eq!(app.notifications.entries[0].count, 2);
        for i in 0..200 {
            app.set_status(format!("message {i}"));
        }
        assert_eq!(app.notifications.entries.len(), 100);
        app.set_status("ệ".repeat(10_000));
        let last = app.notifications.entries.last().unwrap();
        assert!(last.message.len() <= Center::MESSAGE_BYTES);
        assert!(last.message.ends_with('ệ'));
    }
}
