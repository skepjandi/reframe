//! The secret a program needs to reach the project that is open in the app. It keeps out web pages
//! and other users of this computer, not programs of the same user, which can read its file.

use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;

const BYTES: usize = 32;
const FILE: &str = "mcp-token";

#[derive(Clone, PartialEq, Eq)]
pub struct Token(String);

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Token(..)")
    }
}

impl Token {
    /// One that is kept nowhere.
    pub fn random() -> io::Result<Token> {
        let mut bytes = [0; BYTES];
        getrandom::fill(&mut bytes).map_err(io::Error::other)?;
        Ok(Token(bytes.iter().map(|b| format!("{b:02x}")).collect()))
    }

    /// The token kept in `folder`; a new one if there is none.
    pub fn load(folder: &Path) -> io::Result<Token> {
        let mut text = String::new();
        let read = fs::File::open(folder.join(FILE));
        let read = read.and_then(|file| file.take(256).read_to_string(&mut text));
        let known = text.trim();
        let whole = known.len() == BYTES * 2 && known.bytes().all(|b| b.is_ascii_hexdigit());
        if read.is_ok() && whole {
            return Ok(Token(known.to_owned()));
        }
        Token::renew(folder)
    }

    /// A new token. Programs that know the old one are locked out.
    pub fn renew(folder: &Path) -> io::Result<Token> {
        let token = Token::random()?;
        fs::create_dir_all(folder)?;
        let part = folder.join(format!("{FILE}.part"));
        // One that is left over could have been made by somebody else, with other rights.
        match fs::remove_file(&part) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&part)?;
        file.write_all(token.0.as_bytes())?;
        file.sync_all()?;
        fs::rename(&part, folder.join(FILE))?;
        Ok(token)
    }

    /// For showing it to the user.
    pub fn reveal(&self) -> &str {
        &self.0
    }

    /// Takes as long for a wrong token as for the right one.
    pub(crate) fn matches(&self, given: &str) -> bool {
        let (known, given) = (self.0.as_bytes(), given.as_bytes());
        let different = known.iter().zip(given).fold(0, |all, (a, b)| all | (a ^ b));
        std::hint::black_box(different) == 0 && known.len() == given.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_kept_until_it_is_renewed() {
        let folder = tempfile::tempdir().unwrap();
        let first = Token::load(folder.path()).unwrap();
        assert_eq!(Token::load(folder.path()).unwrap(), first);
        let second = Token::renew(folder.path()).unwrap();
        assert_ne!(first, second);
        assert_eq!(Token::load(folder.path()).unwrap(), second);
        assert!(second.matches(second.reveal()));
        for wrong in ["", first.reveal(), &second.reveal()[1..], "é"] {
            assert!(!second.matches(wrong));
        }
        assert!(!format!("{second:?}").contains(second.reveal()));
    }

    #[test]
    fn a_damaged_token_is_replaced() {
        let folder = tempfile::tempdir().unwrap();
        for damaged in ["", "short", &"g".repeat(64)] {
            fs::write(folder.path().join(FILE), damaged).unwrap();
            assert_eq!(Token::load(folder.path()).unwrap().reveal().len(), 64);
        }
    }

    #[cfg(unix)]
    #[test]
    fn only_the_user_can_read_it() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        Token::load(folder.path()).unwrap();
        let mode = fs::metadata(folder.path().join(FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
