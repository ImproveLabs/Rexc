// MARK: - Errors

#[derive(Clone, PartialEq, Eq)]
pub struct ErrorData {
    pub kind: ErrorKind,
    pub code: String,
    pub message: String,
    fields: Vec<u8>,
}

/// A failure of a call: the code that JavaScript would see on the same error (a Swift `CodedError`'s or a Kotlin
/// `CodedException`'s code, else the error's type name) and its message, or one of Rexc's own codes
/// (`ERR_REXC_DRIFT`, `ERR_REXC_DECODE`, ...), which [`Error::kind`] names.
#[derive(Clone, PartialEq, Eq)]
pub struct Error(Box<ErrorData>);

const _: () = assert!(std::mem::size_of::<Error>() == std::mem::size_of::<usize>());
const _: () = assert!(std::mem::size_of::<Result<usize>>() == 2 * std::mem::size_of::<usize>());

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

/// What kind of failure an [`Error`] is. A module's own errors are `Thrown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    /// The module threw (or a Rust closure returned an error).
    Thrown,
    /// `ERR_REXC_CANCELLED` (Kotlin also `ERR_CANCELED`): the call was cancelled.
    Cancelled,
    /// `ERR_REXC_DECODE`: a value didn't decode, so the bindings and the module disagree about it.
    Decode,
    /// `ERR_REXC_DRIFT` (and `ERR_REXC_NO_MEMBER`): the module is not the one the bindings were generated from;
    /// regenerate them.
    Drift,
    /// `ERR_REXC_CLOSURE_DROPPED`: the module called a closure whose Rust owner dropped it.
    ClosureDropped,
    /// `ERR_REXC_PANIC`: a Rust closure panicked.
    Panic,
    /// `ERR_ACTIVITY_GONE` (Android only): the [`ActivityId`](crate::ActivityId) named an activity that has been
    /// destroyed.
    ActivityGone,
}

impl Error {
    /// An error with a code; its kind follows from the code.
    #[cold]
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Error {
        let code = code.into();
        Self::with_kind(kind_of(&code), code, message)
    }

    #[cold]
    pub fn with_kind(kind: ErrorKind, code: impl Into<String>, message: impl Into<String>) -> Error {
        Error(Box::new(ErrorData { kind, code: code.into(), message: message.into(), fields: Vec::new() }))
    }

    #[doc(hidden)]
    pub fn with_fields(mut self, fields: Vec<u8>) -> Self {
        self.0.fields = fields;
        self
    }

    #[doc(hidden)]
    pub fn fields(&self) -> &[u8] {
        &self.0.fields
    }

    /// What an [`AsyncClosure`](crate::AsyncClosure)'s future returns to give up: the module's call waiting on it is
    /// cancelled.
    #[cold]
    pub fn cancelled(message: impl Into<String>) -> Error {
        Error::with_kind(ErrorKind::Cancelled, "ERR_REXC_CANCELLED", message)
    }

    #[inline]
    pub fn kind(&self) -> ErrorKind {
        self.0.kind
    }

    #[cold]
    pub(crate) fn decode(message: impl Into<String>) -> Error {
        Error::with_kind(ErrorKind::Decode, "ERR_REXC_DECODE", message)
    }

    #[cold]
    #[allow(dead_code)]
    pub(crate) fn drift(message: impl Into<String>) -> Error {
        Error::with_kind(ErrorKind::Drift, "ERR_REXC_DRIFT", message)
    }
}

fn kind_of(code: &str) -> ErrorKind {
    match code {
        "ERR_REXC_CANCELLED" | "ERR_CANCELED" | "ERR_CANCELLED" => ErrorKind::Cancelled,
        "ERR_REXC_DECODE" => ErrorKind::Decode,
        "ERR_REXC_DRIFT" | "ERR_REXC_NO_MEMBER" => ErrorKind::Drift,
        "ERR_REXC_CLOSURE_DROPPED" => ErrorKind::ClosureDropped,
        "ERR_REXC_PANIC" => ErrorKind::Panic,
        "ERR_ACTIVITY_GONE" => ErrorKind::ActivityGone,
        _ => ErrorKind::Thrown,
    }
}

impl std::fmt::Debug for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for Error {}

/// A view that failed (`ERR_REXC_BUFFER_CLOSED`, `ERR_REXC_LAYOUT_DRIFT`, ...) as a member's error, so code that returns
/// `rexc::Result`, a mock's member among it, makes a view with `?`.
impl From<rexc_buffer::Error> for Error {
    #[cold]
    fn from(error: rexc_buffer::Error) -> Error {
        Error::new(&*error.code, &*error.message)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[cold]
pub(crate) fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a Rust closure panicked".into())
}

/// What `run` gives, or `ERR_REXC_PANIC` when it panics: for a call from the platform that owes someone an answer.
pub(crate) fn catch_panic<R>(run: impl FnOnce() -> Result<R>) -> Result<R> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
        .unwrap_or_else(|payload| Err(Error::new("ERR_REXC_PANIC", panic_message(&*payload))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kind_follows_the_code() {
        assert_eq!(Error::new("ERR_REXC_DRIFT", "x").kind(), ErrorKind::Drift);
        assert_eq!(Error::new("ERR_CANCELED", "x").kind(), ErrorKind::Cancelled);
        assert_eq!(Error::new("ERR_ACTIVITY_GONE", "x").kind(), ErrorKind::ActivityGone);
        assert_eq!(Error::new("ERR_CLIPBOARD_EMPTY", "x").kind(), ErrorKind::Thrown);
        assert_eq!(format!("{:?}", Error::new("E", "m")), "E: m");
    }
}
