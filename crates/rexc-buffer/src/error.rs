use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorData {
    pub code: String,
    pub message: String,
}

/// A failure with a code, the same on every side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(Box<ErrorData>);

const _: () = assert!(std::mem::size_of::<Error>() == std::mem::size_of::<usize>());
const _: () = assert!(std::mem::size_of::<std::result::Result<usize, Error>>() == 2 * std::mem::size_of::<usize>());

impl std::ops::Deref for Error {
    type Target = ErrorData;

    #[inline]
    fn deref(&self) -> &ErrorData {
        &self.0
    }
}

impl std::ops::DerefMut for Error {
    #[inline]
    fn deref_mut(&mut self) -> &mut ErrorData {
        &mut self.0
    }
}

impl Error {
    #[cold]
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Error(Box::new(ErrorData { code: code.to_string(), message: message.into() }))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for Error {}

pub const ERR_CLOSED: &str = "ERR_REXC_BUFFER_CLOSED";
pub const ERR_LAYOUT_DRIFT: &str = "ERR_REXC_LAYOUT_DRIFT";
pub const ERR_TOO_SMALL: &str = "ERR_REXC_BUFFER_TOO_SMALL";
pub const ERR_MISALIGNED: &str = "ERR_REXC_BUFFER_MISALIGNED";
pub const ERR_RANGE: &str = "ERR_REXC_BUFFER_RANGE";
