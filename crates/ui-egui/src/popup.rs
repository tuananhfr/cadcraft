//! Where dialogs open: in the middle of the app window, the first time they show in a session
//! (the user can still drag them; egui keeps that place until the app closes).

pub trait Centered {
    /// Open in the middle of the app window.
    fn centered(self, ctx: &egui::Context) -> Self;
}

impl Centered for egui::Window<'_> {
    fn centered(self, ctx: &egui::Context) -> Self {
        self.pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center())
    }
}

#[cfg(test)]
mod tests {
    use super::Centered as _;
    use egui::{Pos2, Rect, vec2};

    #[test]
    fn a_centered_dialog_opens_in_the_middle_of_the_window() {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 900.0));
        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        for _ in 0..3 {
            let mut output = ctx.run_ui(input.clone(), |ui| {
                egui::Window::new("Units").id(egui::Id::new("units")).resizable(false).centered(ui.ctx()).show(ui.ctx(), |ui| {
                    ui.allocate_space(vec2(300.0, 200.0));
                });
            });
            output.textures_delta.clear();
        }
        let rect = ctx.memory(|m| m.area_rect(egui::Id::new("units"))).expect("the dialog was shown");
        assert!((rect.center() - screen.center()).length() < 2.0, "{rect:?} is not centred in {screen:?}");
    }

    /// Every dialog opens in the middle of the window: a new `Window` must say where it goes
    /// (`.centered(ctx)`, or its own place for palettes beside the drawing).
    #[test]
    fn every_window_says_where_it_opens() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = vec![src];
        let mut unplaced = Vec::new();
        while let Some(path) = files.pop() {
            if path.is_dir() {
                files.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
                continue;
            }
            let name = path.to_string_lossy().replace('\\', "/");
            if !name.ends_with(".rs") || name.ends_with("tests.rs") || name.ends_with("/popup.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for (at, _) in text.match_indices("Window::new(") {
                let Some(end) = text[at..].find(".show(") else { continue };
                let chain = &text[at..at + end];
                let placed = [".centered(", ".anchor(", ".default_pos(", ".current_pos(", ".fixed_pos(", ".fixed_rect(", ".default_rect("]
                    .iter()
                    .any(|p| chain.contains(p));
                if !placed {
                    unplaced.push(format!("{name}:{}", text[..at].lines().count() + 1));
                }
            }
        }
        assert!(unplaced.is_empty(), "windows without a place (add .centered(ctx)): {unplaced:#?}");
    }
}
