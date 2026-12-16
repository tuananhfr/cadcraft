//! pi-core's errors as the panel shows them: in Vietnamese, whichever language pi-core wrote them in.

pub const NO_AGENT: &str = "Chưa có agent nào bật công cụ UbotCAD.";
pub const RUN_FAILED: &str = "Lượt trả lời bị lỗi.";
pub const FORM_NOT_FOUND: &str = "Không tìm thấy biểu mẫu này.";
pub const FORM_ANSWER_UNKNOWN: &str = "pi-core trả lời biểu mẫu không rõ.";

/// The letters Vietnamese adds to the Latin alphabet, and its vowels with a tone mark (precomposed).
const VIETNAMESE_LETTERS: &str = "ăâđêôơưàáảãạằắẳẵặầấẩẫậèéẻẽẹềếểễệìíỉĩịòóỏõọồốổỗộờớởỡợùúủũụừứửữựỳýỷỹỵ";

/// Whether `text` has a Vietnamese letter; decomposed tone marks count too.
fn vietnamese(text: &str) -> bool {
    text.chars()
        .flat_map(char::to_lowercase)
        .any(|c| VIETNAMESE_LETTERS.contains(c) || matches!(c, '\u{0300}' | '\u{0301}' | '\u{0303}' | '\u{0309}' | '\u{0323}'))
}

/// The text the panel shows for pi-core's error `code` with `message`: pi-core's own Vietnamese
/// messages (quota, agents) are kept; its English ones are replaced.
pub fn shown(code: &str, message: &str) -> String {
    if vietnamese(message) {
        return message.to_owned();
    }
    let fixed = match code {
        "internal" => "pi-core gặp lỗi. Thử lại sau.",
        "not_found" => "Không tìm thấy cuộc trò chuyện hoặc tệp này.",
        "bad_request" => return format!("Yêu cầu không hợp lệ: {message}"),
        "unauthorized" => "Máy này chưa được liên kết lại với pi-core.",
        "owner_unavailable" => "pi-core đang chuyển máy chủ cho cuộc trò chuyện này. Thử lại sau giây lát.",
        "missing_credentials" => "Trợ lý chưa có tài khoản mô hình. Nhờ quản trị kiểm tra.",
        "too_large" => "Tệp lớn hơn 50 MB.",
        "unsupported_type" => "Loại tệp này chưa được hỗ trợ.",
        "form_not_pending" => "Biểu mẫu này đã được gửi hoặc đã hủy.",
        "timeout" => "pi-core trả lời quá lâu. Thử lại.",
        _ if message.is_empty() => "pi-core báo lỗi.",
        _ => return format!("pi-core báo lỗi: {message}"),
    };
    fixed.to_owned()
}

/// The text the panel shows when pi-core refuses `drafts.save` with `code` and `message`.
pub fn save_refused(code: &str, message: &str) -> String {
    let fixed = match code {
        "bad_request" if message.starts_with("NO_PROJECT:") => "Chat chưa gắn dự án.",
        // UbotBuild refused the version (no access, too large, link down): its reason follows the code.
        "bad_request" if message.starts_with("CDE_REFUSED:") => {
            return format!("UbotBuild không nhận bản lưu: {}", message.trim_start_matches("CDE_REFUSED:").trim());
        }
        "bad_request" if message.starts_with("NOT_LIVE:") => "Bản vẽ không mở trên UbotCAD này.",
        "forbidden" => "Bạn chưa có quyền vẽ trong dự án này.",
        "conflict" => "Bản vẽ đã duyệt hoặc phát hành; trưởng nhóm CAD phải trả về bản nháp trước.",
        _ => return shown(code, message),
    };
    fixed.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_codes_read_in_vietnamese() {
        assert_eq!(shown("internal", "Internal server error"), "pi-core gặp lỗi. Thử lại sau.");
        assert_eq!(shown("too_large", "File is larger than 50 MiB"), "Tệp lớn hơn 50 MB.");
    }

    #[test]
    fn a_vietnamese_message_is_kept() {
        assert_eq!(shown("quota_exceeded", "Đã hết hạn mức hôm nay."), "Đã hết hạn mức hôm nay.");
        assert_eq!(shown("internal", "LỖI MÁY CHỦ"), "LỖI MÁY CHỦ", "upper case counts");
    }

    #[test]
    fn an_unknown_english_message_is_wrapped() {
        assert_eq!(shown("weird", "Boom"), "pi-core báo lỗi: Boom");
        assert_eq!(shown("weird", ""), "pi-core báo lỗi.");
    }

    #[test]
    fn bad_request_keeps_the_detail() {
        assert_eq!(shown("bad_request", "Malformed frame"), "Yêu cầu không hợp lệ: Malformed frame");
    }
}
