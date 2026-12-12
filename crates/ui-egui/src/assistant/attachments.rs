//! The files added to the next message, one chip each above the input: a picture's thumbnail or
//! the file's name and size, how its upload goes, a button that places a picture as an underlay
//! or imports a PDF's lines, and one that takes it off the message.

use std::collections::HashMap;

use egui::load::SizedTexture;
use egui::{Margin, RichText, vec2};

use super::model::UploadStatus;
use super::panel::{DraftFile, THUMBNAIL_MAX_BYTES, size_text};

const THUMBNAIL_HEIGHT: f32 = 48.0;
/// The chips' list scrolls past this height.
pub(super) const CHIPS_MAX_HEIGHT: f32 = 140.0;
/// A panorama would push the remove button out of a narrow panel.
const THUMBNAIL_MAX_WIDTH: f32 = 160.0;
const PICTURES: [&str; 4] = ["png", "jpg", "jpeg", "webp"];

/// What the user did with a chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChipAction {
    Remove(u64),
    /// "Đặt làm ảnh nền": UNDERLAY with the picture.
    Underlay(u64),
    /// "Nhập nét PDF": PDFIMPORT with the PDF.
    PdfImport(u64),
}

/// Where a draft's thumbnail is kept among the panel's decoded images.
pub(super) fn thumbnail_key(key: u64) -> String {
    format!("draft:{key}")
}

fn is_picture(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    PICTURES.iter().any(|extension| lower.rsplit_once('.').is_some_and(|(_, ext)| ext == *extension))
}

/// Draws the chips of `drafts` (with their `statuses`, `None` while the host has not reported, and the bytes pi-core
/// has of each); returns what the user did with one of them.
pub(super) fn row(
    ui: &mut egui::Ui,
    drafts: &[DraftFile],
    statuses: &[Option<UploadStatus>],
    sent: &[u64],
    thumbnails: &mut HashMap<String, Option<egui::TextureHandle>>,
) -> Option<ChipAction> {
    if drafts.is_empty() {
        return None;
    }
    let mut action = None;
    // Many files scroll in a short list, so the message box stays on screen.
    egui::ScrollArea::vertical().id_salt("assistant_chips").max_height(CHIPS_MAX_HEIGHT).auto_shrink([false, true]).show(ui, |ui| {
        // One chip a line: a chip placed after another in a narrow panel would be squeezed and push its buttons out.
        ui.vertical(|ui| {
            for (index, (draft, status)) in drafts.iter().zip(statuses).enumerate() {
                let upload_sent = sent.get(index).copied().unwrap_or(0);
                if let Some(chosen) = chip(ui, draft, status.as_ref(), upload_sent, thumbnails) {
                    action = Some(chosen);
                }
            }
        });
    });
    action
}

fn is_pdf(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".pdf")
}

/// What a chip says of a file going up: the share pi-core has once it has some.
pub(super) fn uploading_text(sent: u64, size: u64) -> String {
    if sent > 0 && size > 0 {
        crate::tf!("Đang tải lên {percent}%", percent = (sent.saturating_mul(100) / size).min(99))
    } else {
        crate::tl!("Đang tải lên…").to_owned()
    }
}

fn chip(
    ui: &mut egui::Ui,
    draft: &DraftFile,
    status: Option<&UploadStatus>,
    upload_sent: u64,
    thumbnails: &mut HashMap<String, Option<egui::TextureHandle>>,
) -> Option<ChipAction> {
    let t = crate::theme::Tokens::get();
    egui::Frame::NONE
        .fill(t.control)
        .corner_radius(9.0)
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            // A chip is never wider than the panel: a long name is cut short, a failure wraps below.
            ui.set_max_width(ui.available_width());
            ui.spacing_mut().item_spacing.x = 4.0;
            let progress = match status {
                None => Some((crate::tl!("Đang tải lên…").to_owned(), t.text_dim)),
                Some(UploadStatus::Uploading) => Some((uploading_text(upload_sent, draft.size), t.text_dim)),
                Some(UploadStatus::Processing) => Some((crate::tl!("Đang xử lý…").to_owned(), t.text_dim)),
                Some(UploadStatus::Failed(reason)) => {
                    Some((format!("{} · {}", crate::tf!("Lỗi: {reason}", reason = reason), crate::tl!("Không gửi kèm tệp này")), t.warn))
                }
                Some(UploadStatus::Ready(_) | UploadStatus::Unsupported) => None,
            };
            let action = ui
                .horizontal(|ui| {
                    match thumbnail(ui.ctx(), draft, thumbnails) {
                        Some(texture) => {
                            let size = texture.size_vec2();
                            let width = (size.x * THUMBNAIL_HEIGHT / size.y.max(1.0)).min(THUMBNAIL_MAX_WIDTH);
                            ui.add(egui::Image::from_texture(SizedTexture::from_handle(&texture)).fit_to_exact_size(vec2(width, THUMBNAIL_HEIGHT)))
                                .on_hover_text(&draft.name);
                        }
                        None => {
                            let name = format!("{} · {}", draft.name, size_text(draft.size));
                            ui.add(egui::Label::new(RichText::new(name).small().color(t.text)).truncate()).on_hover_text(&draft.name);
                        }
                    }
                    let mut action = None;
                    // UNDERLAY reads PNG and JPEG only.
                    if crate::image_attach::is_image_name(&draft.name) && ui.small_button(crate::tl!("Đặt làm ảnh nền")).clicked() {
                        action = Some(ChipAction::Underlay(draft.key));
                    }
                    if is_pdf(&draft.name) && ui.small_button(crate::tl!("Nhập nét PDF")).clicked() {
                        action = Some(ChipAction::PdfImport(draft.key));
                    }
                    if ui.small_button("×").on_hover_text(crate::tl!("Bỏ tệp này")).clicked() {
                        action = Some(ChipAction::Remove(draft.key));
                    }
                    action
                })
                .inner;
            if let Some((text, color)) = progress {
                ui.add(egui::Label::new(RichText::new(text).small().color(color)).wrap());
            }
            action
        })
        .inner
}

fn thumbnail(ctx: &egui::Context, draft: &DraftFile, thumbnails: &mut HashMap<String, Option<egui::TextureHandle>>) -> Option<egui::TextureHandle> {
    if !is_picture(&draft.name) {
        return None;
    }
    let key = thumbnail_key(draft.key);
    thumbnails
        .entry(key.clone())
        .or_insert_with(|| {
            let bytes = draft.read(THUMBNAIL_MAX_BYTES).ok()?;
            crate::canvas::images::decode(&bytes).map(|image| ctx.load_texture(format!("assistant-{key}"), image, egui::TextureOptions::LINEAR))
        })
        .clone()
}
