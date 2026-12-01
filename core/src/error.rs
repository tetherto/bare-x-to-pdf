use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Failed,
    Limit,
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct Error {
    message: String,
    kind: Kind,
}

impl Error {
    pub fn new(message: impl Into<String>) -> Self {
        Error {
            message: message.into(),
            kind: Kind::Failed,
        }
    }

    pub fn limit(message: impl Into<String>) -> Self {
        Error {
            message: message.into(),
            kind: Kind::Limit,
        }
    }

    pub fn cancelled() -> Self {
        Error {
            message: "conversion cancelled".to_string(),
            kind: Kind::Cancelled,
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn is_limit(&self) -> bool {
        self.kind == Kind::Limit
    }

    pub fn is_cancelled(&self) -> bool {
        self.kind == Kind::Cancelled
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::new(format!("io: {e}"))
    }
}

impl From<zip::result::ZipError> for Error {
    fn from(e: zip::result::ZipError) -> Self {
        Error::new(format!("zip: {e}"))
    }
}

impl From<quick_xml::Error> for Error {
    fn from(e: quick_xml::Error) -> Self {
        Error::new(format!("xml: {e}"))
    }
}
