//! The signed 24-hour lease ubotbuild.com issues to one UbotCAD device (as for UbotBIM).
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::{Signature, VerifyingKey};
use serde_json::Value;

pub const MAX_OFFLINE: i64 = 86_400;

/// ubotbuild.com's desktop lease key (Drupal state `ubotbim.signing_public_key`), shared by UbotBIM and UbotCAD;
/// the audience keeps their leases apart.
pub const PUBLIC_KEY: &str = "a10c0e6e8c593957d8764559f282b4d0467563a8b9269d7400d6d27b225fa86a";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lease {
    pub sub: String,
    pub device: String,
    pub name: String,
    pub iat: i64,
    pub nbf: i64,
    pub exp: i64,
}

pub fn public_key() -> Result<[u8; 32], &'static str> {
    let text = PUBLIC_KEY.trim();
    let mut key = [0u8; 32];
    if text.len() != 64 {
        return Err("invalid key");
    }
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(i * 2..i * 2 + 2).ok_or("invalid key")?, 16).map_err(|_| "invalid key")?;
    }
    Ok(key)
}

pub fn verify(token: &str, device: &str, key: &[u8; 32]) -> Result<Lease, &'static str> {
    if token.len() > 4096 {
        return Err("invalid lease");
    }
    let parts: Vec<_> = token.split('.').collect();
    let [header, payload, signature] = parts.as_slice() else { return Err("invalid lease") };
    let decode = |s: &str| URL_SAFE_NO_PAD.decode(s).map_err(|_| "invalid lease");
    let signature = Signature::from_slice(&decode(signature)?).map_err(|_| "invalid lease signature")?;
    let key = VerifyingKey::from_bytes(key).map_err(|_| "invalid key")?;
    key.verify_strict(format!("{header}.{payload}").as_bytes(), &signature).map_err(|_| "invalid lease signature")?;
    let header: Value = serde_json::from_slice(&decode(header)?).map_err(|_| "invalid lease header")?;
    if header["alg"] != "EdDSA" || header["typ"] != "ubotcad-lease+jwt" || header["kid"] != "ubotbim-2026-11" {
        return Err("invalid lease header");
    }
    let claims: Value = serde_json::from_slice(&decode(payload)?).map_err(|_| "invalid lease claims")?;
    let text = |name: &str| claims.get(name).and_then(Value::as_str).map(str::to_owned);
    let number = |name: &str| claims.get(name).and_then(Value::as_i64);
    let (Some(sub), Some(lease_device), Some(name), Some(iat), Some(nbf), Some(exp)) =
        (text("sub"), text("device"), text("name"), number("iat"), number("nbf"), number("exp"))
    else {
        return Err("invalid lease claims");
    };
    if claims["iss"] != "https://ubotbuild.com"
        || claims["aud"] != "ubotcad-desktop"
        || sub.is_empty()
        || lease_device != device
        || iat <= 0
        || nbf != iat
        || exp.checked_sub(iat).is_none_or(|ttl| ttl <= 0 || ttl > MAX_OFFLINE)
    {
        return Err("invalid lease claims");
    }
    Ok(Lease { sub, device: lease_device, name, iat, nbf, exp })
}

impl Lease {
    /// Monotonic elapsed time and an OS-protected high-water mark keep a clock turned back from extending a lease.
    pub fn permits(&self, wall: i64, floor: i64, elapsed: u64) -> bool {
        let Ok(elapsed) = i64::try_from(elapsed) else { return false };
        let Some(trusted) = floor.checked_add(elapsed) else { return false };
        let effective = wall.max(trusted);
        wall.saturating_add(60) >= floor && effective >= self.nbf && effective < self.exp
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use serde_json::json;

    pub(crate) const DEVICE: &str = "0123456789abcdef0123456789abcdef";

    pub(crate) fn signing_key() -> SigningKey {
        SigningKey::from_bytes(&[7; 32])
    }

    pub(crate) fn token(key: &SigningKey, typ: &str, claims: &Value) -> String {
        let header = URL_SAFE_NO_PAD.encode(json!({"alg":"EdDSA","typ":typ,"kid":"ubotbim-2026-11"}).to_string());
        let payload = URL_SAFE_NO_PAD.encode(claims.to_string());
        let signature = key.sign(format!("{header}.{payload}").as_bytes());
        format!("{header}.{payload}.{}", URL_SAFE_NO_PAD.encode(signature.to_bytes()))
    }

    pub(crate) fn claims(iat: i64, ttl: i64) -> Value {
        json!({"iss":"https://ubotbuild.com","aud":"ubotcad-desktop","sub":"pi-user","device":DEVICE,"name":"Nguyễn Văn A","iat":iat,"nbf":iat,"exp":iat+ttl})
    }

    #[test]
    fn the_pinned_key_is_ubotbuilds_desktop_key() {
        assert_eq!(public_key().unwrap()[0], 0xa1);
    }

    #[test]
    fn accepts_only_a_ubotcad_lease_for_this_device() {
        let key = signing_key();
        let public = key.verifying_key().to_bytes();
        let lease = verify(&token(&key, "ubotcad-lease+jwt", &claims(1000, 86_400)), DEVICE, &public).unwrap();
        assert_eq!((lease.name.as_str(), lease.exp), ("Nguyễn Văn A", 87_400));
        // A UbotBIM lease, another device, a longer lifetime, another signer: all refused.
        let mut bim = claims(1000, 86_400);
        bim["aud"] = json!("ubotbim-desktop");
        assert!(verify(&token(&key, "ubotbim-lease+jwt", &bim), DEVICE, &public).is_err());
        assert!(verify(&token(&key, "ubotcad-lease+jwt", &bim), DEVICE, &public).is_err());
        assert!(verify(&token(&key, "ubotcad-lease+jwt", &claims(1000, 86_400)), &"f".repeat(32), &public).is_err());
        assert!(verify(&token(&key, "ubotcad-lease+jwt", &claims(1000, 86_401)), DEVICE, &public).is_err());
        let other = SigningKey::from_bytes(&[8; 32]);
        assert!(verify(&token(&other, "ubotcad-lease+jwt", &claims(1000, 86_400)), DEVICE, &public).is_err());
    }

    #[test]
    fn a_clock_turned_back_does_not_extend_the_lease() {
        let lease = Lease { sub: "s".into(), device: DEVICE.into(), name: "n".into(), iat: 1000, nbf: 1000, exp: 2000 };
        assert!(lease.permits(1500, 1500, 0));
        assert!(!lease.permits(2000, 1500, 0), "expired");
        assert!(!lease.permits(1200, 1900, 0), "wall clock far behind the high-water mark");
        assert!(!lease.permits(1500, 1500, 600), "monotonic time says it expired");
    }
}
