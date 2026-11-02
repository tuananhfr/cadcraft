//! Where the desktop app finds PI and which keys verify its leases.

use erpcons_account::{Config, Product};

/// Production PI issuer, exactly as its OIDC discovery reports it (`iss` must match).
pub const PI_ISSUER: Option<&str> = Some("https://platform.pih.vn");

// A release that cannot verify a lease would lock every user out of editing.
#[cfg(all(feature = "licensing", not(debug_assertions)))]
const _: () = assert!(!erpcons_account::PLATFORM_KEYS.is_empty() && PI_ISSUER.is_some());

/// The account configuration of this build, `None` when no PI issuer is known.
///
/// Debug builds read `UBOTCAD_PI_ISSUER` and `UBOTCAD_PI_DEV_LEASE_KEY` (`kid:hex32`) to run
/// against pi-mock; release builds compile neither in.
pub fn pi_config(client_version: &str) -> Option<Config> {
    #[cfg(debug_assertions)]
    {
        let issuer = env_var("UBOTCAD_PI_ISSUER").or_else(|| PI_ISSUER.map(str::to_owned))?;
        let mut config = config_for(&issuer, client_version);
        if let Some(value) = env_var("UBOTCAD_PI_DEV_LEASE_KEY") {
            match parse_dev_lease_key(&value) {
                Some(key) => config.platform_keys.push(key),
                None => log::warn!("UBOTCAD_PI_DEV_LEASE_KEY is not kid:<64 hex digits>; ignored"),
            }
        }
        Some(config)
    }
    #[cfg(not(debug_assertions))]
    {
        PI_ISSUER.map(|issuer| config_for(issuer, client_version))
    }
}

pub(super) fn config_for(issuer: &str, client_version: &str) -> Config {
    let mut config = Config::new(issuer, Product::UbotBuild, client_version);
    // Leases come from PI's device protocol (ADR 0012).
    config.offline_licensing = true;
    config.callback_success_html = callback_page(true);
    config.callback_failure_html = callback_page(false);
    config
}

/// This response acknowledges the callback, before token exchange and licence activation.
/// A system-browser tab may refuse `close()`, so keep the manual exit visible.
fn callback_page(received: bool) -> String {
    let (heading, message, close) = if received {
        ("Đã nhận phản hồi đăng nhập", "Quay lại UbotCAD để xem kết quả đăng nhập và quyền sử dụng. Tab này sẽ thử tự đóng.", "true")
    } else {
        ("Chưa hoàn tất đăng nhập", "Quay lại UbotCAD để xem thông báo và bấm Đăng nhập để thử lại. Bạn có thể đóng tab này.", "false")
    };
    format!(
        r#"<!doctype html><html lang="vi"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="referrer" content="no-referrer"><title>Quay lại UbotCAD</title>
<style>
:root {{ color-scheme: light dark; font-family: system-ui, sans-serif; }}
body {{ margin: 0; min-height: 100vh; display: grid; place-items: center; background: #101827; color: #ecf2ff; }}
main {{ box-sizing: border-box; max-width: 520px; margin: 24px; padding: 32px; border: 1px solid #40516c; border-radius: 16px; background: #1b273c; }}
.brand {{ color: #9cbeff; font-weight: 700; }} h1 {{ font-size: 1.5rem; }}
p {{ line-height: 1.6; }} button {{ padding: 12px 24px; border: 0; border-radius: 8px; background: #9cbeff; color: #101827; font: inherit; font-weight: 700; cursor: pointer; }}
button:focus-visible {{ outline: 3px solid #fff; outline-offset: 4px; }} .hint {{ color: #c3cfe2; font-size: .9rem; }}
</style></head><body><main data-auto-close="{close}">
<div class="brand">UbotCAD · PI ID</div><h1>{heading}</h1><p>{message}</p>
<button type="button" id="close-tab">Đóng tab này</button>
<p class="hint">Nếu trình duyệt giữ tab mở, nhấn <kbd>Ctrl+W</kbd> hoặc nút × trên tab, rồi quay lại cửa sổ UbotCAD.</p>
<noscript><p>Trình duyệt đang tắt JavaScript. Bạn có thể đóng tab này bằng Ctrl+W.</p></noscript>
</main><script>
try {{ history.replaceState(null, '', '/callback'); }} catch (_) {{}}
document.getElementById('close-tab').addEventListener('click', function () {{ window.close(); }});
if (document.querySelector('main').dataset.autoClose === 'true') {{ setTimeout(function () {{ window.close(); }}, 1200); }}
</script></body></html>"#
    )
}

#[cfg(debug_assertions)]
fn env_var(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

/// `kid:hex32`: a lease-signing key id and its Ed25519 public key in 64 hex digits.
#[cfg(debug_assertions)]
pub(super) fn parse_dev_lease_key(value: &str) -> Option<erpcons_account::PinnedKey> {
    let (kid, hex) = value.split_once(':')?;
    // `from_str_radix` alone would accept a leading `+`.
    if kid.is_empty() || hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut key = [0u8; 32];
    for (byte, pair) in key.iter_mut().zip(hex.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(erpcons_account::PinnedKey { kid: kid.to_owned(), key })
}
