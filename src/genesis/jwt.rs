//! The engine-API JWT secret shared by a node's EL and CL.

use std::path::Path;

use rand::RngCore;

/// A 32-byte secret, hex-encoded without a `0x` prefix.
///
/// Clients disagree about whether they tolerate the prefix, and the ones that
/// do not fail with an opaque authentication error at the first engine call, so
/// devnetr always writes the bare form.
pub fn generate() -> String {
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    hex::encode(bytes)
}

/// Write a freshly generated secret and return it.
pub fn write(path: &Path) -> anyhow::Result<String> {
    let secret = generate();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, &secret)?;
    Ok(secret)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_is_64_hex_chars_with_no_prefix() {
        let s = generate();
        assert_eq!(s.len(), 64, "{s}");
        assert!(!s.starts_with("0x"), "{s}");
        assert!(s.bytes().all(|b| b.is_ascii_hexdigit()), "{s}");
    }

    #[test]
    fn secrets_differ_between_calls() {
        assert_ne!(generate(), generate());
    }

    #[test]
    fn write_creates_missing_parents() {
        let dir = std::env::temp_dir().join(format!("dn-jwt-{}", std::process::id()));
        let path = dir.join("nested/jwtsecret");
        let secret = write(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), secret);
        std::fs::remove_dir_all(&dir).ok();
    }
}
