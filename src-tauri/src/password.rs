//! The app lock: a password that has to be typed before the window shows any data.
//!
//! Only a hash is stored, never the password itself, and the hint is whatever the user chose
//! to write — nothing is derived from the password to build it.

use argon2::password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;

pub fn hash(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|e| format!("לא ניתן לשמור את הסיסמה: {e}"))
}

pub fn verify(password: &str, stored: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(stored) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

/// A password short enough to guess is not a lock. Four characters is the floor; the rest is
/// the user's business.
pub fn validate(password: &str) -> Result<(), String> {
    if password.chars().count() < 4 {
        return Err("הסיסמה צריכה להכיל לפחות 4 תווים".into());
    }
    if password.chars().count() > 200 {
        return Err("הסיסמה ארוכה מדי (עד 200 תווים)".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_verifies_only_against_its_own_hash() {
        let hash = hash("סוד-1234").expect("hash");
        assert!(verify("סוד-1234", &hash));
        assert!(!verify("סוד-1235", &hash));
        assert!(!verify("", &hash));
    }

    #[test]
    fn the_hash_does_not_contain_the_password() {
        let hash = hash("correct horse").expect("hash");
        assert!(!hash.contains("correct horse"));
        assert!(hash.starts_with("$argon2"));
    }

    #[test]
    fn a_garbage_hash_never_unlocks() {
        assert!(!verify("anything", "not-a-hash"));
        assert!(!verify("anything", ""));
    }

    #[test]
    fn short_passwords_are_refused() {
        assert!(validate("123").is_err());
        assert!(validate("1234").is_ok());
        assert!(validate(&"x".repeat(201)).is_err());
    }
}
