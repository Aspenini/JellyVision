/// Why a request failed, split by what the app does about it.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ApiError {
    /// The server can't be reached or took too long: keep showing cached data and try again later.
    #[error("The server can't be reached")]
    Offline,
    /// The token was revoked or the password is wrong: ask the user to sign in.
    #[error("Not signed in")]
    Unauthorized,
    #[error("The server answered with an error ({0})")]
    Status(u16),
    #[error("The server's answer couldn't be read: {0}")]
    Decode(String),
    #[error("That isn't a valid server address")]
    BadUrl,
}

impl ApiError {
    /// Whether the same request may work later without anything changing on this side.
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Offline => true,
            Self::Status(code) => *code >= 500 || *code == 429,
            _ => false,
        }
    }
}

impl From<reqwest::Error> for ApiError {
    fn from(e: reqwest::Error) -> Self {
        if let Some(status) = e.status() {
            return match status.as_u16() {
                401 => Self::Unauthorized,
                code => Self::Status(code),
            };
        }
        if e.is_builder() {
            Self::BadUrl
        } else if e.is_decode() {
            // `without_url` keeps server addresses and query strings out of messages.
            Self::Decode(e.without_url().to_string())
        } else {
            Self::Offline
        }
    }
}
