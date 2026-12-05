use std::fmt;

#[derive(Debug)]
pub enum Error {
    Http(String),
    Io(std::io::Error),
    Json(serde_json::Error),
    Toml(String),
    Config(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Http(s) => write!(f, "http hatasi: {s}"),
            Error::Io(e) => write!(f, "girdi/cikti hatasi: {e}"),
            Error::Json(e) => write!(f, "json hatasi: {e}"),
            Error::Toml(e) => write!(f, "toml hatasi: {e}"),
            Error::Config(s) => write!(f, "yapilandirma hatasi: {s}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;
