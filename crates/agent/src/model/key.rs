//! The user's key, kept from being printed or saved by accident.

use std::fmt;

use zeroize::Zeroizing;

use super::ModelError;

/// An API key. It has no `Display`, no `Serialize` and an empty `Debug`, and its memory is cleared.
#[derive(Clone)]
pub struct ApiKey(Zeroizing<String>);

impl ApiKey {
    /// # Errors
    /// [`ModelError::BadKey`] for a key no provider could have issued: empty, longer than 4 KiB, or
    /// holding a space, a control character or anything else that is not visible ASCII.
    pub fn new(key: impl Into<String>) -> Result<ApiKey, ModelError> {
        let key = Zeroizing::new(key.into());
        let trimmed = key.trim();
        let valid = !trimmed.is_empty()
            && trimmed.len() <= 4096
            && trimmed.bytes().all(|b| b.is_ascii_graphic());
        if valid {
            Ok(ApiKey(Zeroizing::new(trimmed.to_owned())))
        } else {
            Err(ModelError::BadKey)
        }
    }

    /// The key itself, only for a request header.
    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey(..)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_trimmed_checked_and_never_printed() {
        let key = ApiKey::new("  sk-secret-123\n").unwrap();
        assert_eq!(key.expose(), "sk-secret-123");
        assert_eq!(format!("{key:?}"), "ApiKey(..)");
        for bad in [
            "",
            "   ",
            "two words",
            "line\nbreak",
            "ключ",
            &"k".repeat(4097),
        ] {
            assert_eq!(ApiKey::new(bad).unwrap_err(), ModelError::BadKey);
        }
    }
}
