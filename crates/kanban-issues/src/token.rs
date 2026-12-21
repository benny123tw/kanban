use std::fmt;
use std::sync::Arc;

use kanban_core::issues::IssueServer;
use kanban_core::BoardError;

/// A line for `security -i` holds the token as hex, and `security` cuts a line at 4,096 characters.
const MAX_CHARS: usize = 1024;

/// A personal access token. Its `Debug` text leaves the token out.
#[derive(Clone, PartialEq, Eq)]
pub struct Token(String);

impl Token {
    /// Takes visible ASCII only, so that a token fits in a header as it is.
    pub fn parse(text: &str) -> Result<Self, BoardError> {
        let text = text.trim();
        let valid = !text.is_empty()
            && text.len() <= MAX_CHARS
            && text.bytes().all(|b| b.is_ascii_graphic());
        valid.then(|| Self(text.to_owned())).ok_or_else(|| {
            BoardError::Invalid(format!(
                "this isn’t an access token. A token has 1 to {MAX_CHARS} characters without spaces"
            ))
        })
    }

    pub(crate) fn secret(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(hidden)")
    }
}

/// Where tokens are kept. A token belongs to the ID and the address of its server.
pub trait TokenStore: Send + Sync {
    /// None when the store has no token for this ID and this address. The address is in a file that others can edit, and
    /// the token must not follow it to another server.
    fn read(&self, server: &IssueServer) -> Result<Option<Token>, TokenError>;

    /// Ok means that the token can be read back.
    fn write(&self, server: &IssueServer, token: &Token) -> Result<(), TokenError>;

    /// Deletes by the ID alone, so that no token stays behind when the address was edited. Ok when there was none.
    fn delete(&self, server: &IssueServer) -> Result<(), TokenError>;
}

impl<T: TokenStore + ?Sized> TokenStore for Arc<T> {
    fn read(&self, server: &IssueServer) -> Result<Option<Token>, TokenError> {
        (**self).read(server)
    }

    fn write(&self, server: &IssueServer, token: &Token) -> Result<(), TokenError> {
        (**self).write(server, token)
    }

    fn delete(&self, server: &IssueServer) -> Result<(), TokenError> {
        (**self).delete(server)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenError {
    /// macOS would ask for the password in a dialog, so Kanban did not try.
    Locked,
    /// A sandbox can block the keychain. So can a session without one, such as over SSH.
    Unreachable,
    /// The exit status of `security`, or None when it was stopped
    Refused(Option<i32>),
}

impl fmt::Display for TokenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Locked => f.write_str(
                "Your macOS keychain is locked. Unlock it in Keychain Access, then try again.",
            ),
            Self::Unreachable => {
                f.write_str("Kanban can’t reach the macOS keychain, which holds the token.")
            }
            Self::Refused(Some(status)) => write!(
                f,
                "The macOS keychain refused the request (security exited with {status})."
            ),
            Self::Refused(None) => f.write_str("The macOS keychain didn’t answer."),
        }
    }
}

impl std::error::Error for TokenError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_visible_ascii_that_fits_in_a_line() {
        assert_eq!(
            Token::parse(" fake-token\n").unwrap().secret(),
            "fake-token"
        );
        for text in ["", " ", "fake token", "fake\ntoken", "fäke", "fake\u{7f}"] {
            assert!(Token::parse(text).is_err(), "{text:?}");
        }
        assert!(Token::parse(&"x".repeat(MAX_CHARS)).is_ok());
        assert!(Token::parse(&"x".repeat(MAX_CHARS + 1)).is_err());
    }

    #[test]
    fn a_token_never_prints_itself() {
        let token = Token::parse("fake-token").unwrap();
        assert_eq!(
            format!("{token:?} {token:#?}"),
            "Token(hidden) Token(hidden)"
        );
        let error = Token::parse("fake token").unwrap_err();
        assert!(!format!("{error} {error:?}").contains("fake"));
    }
}
