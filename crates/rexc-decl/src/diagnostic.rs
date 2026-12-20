use proc_macro2::Span;
use std::fmt;

/// What is wrong with a declaration, and where: the macro reports it at the span, rexc-codegen as `file:line:column`.
/// Every diagnostic has a stable code ([`crate::codes`]).
#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub code: &'static str,
    /// The declaration it is about, `Counter::add`, `Counter` or `Tick.count`, which the text names first.
    pub place: Option<String>,
    pub message: String,
    /// How to fix it, when there is one obvious way.
    pub help: Option<String>,
    pub span: Span,
}

impl Diagnostic {
    pub fn new(code: &'static str, span: Span, message: impl Into<String>) -> Self {
        Diagnostic { code, place: None, message: message.into(), help: None, span }
    }

    /// Names the declaration the error is about, unless a narrower one is named already.
    pub fn within(mut self, place: impl Into<String>) -> Self {
        if self.place.is_none() {
            self.place = Some(place.into());
        }
        self
    }

    /// The message after the declaration it is about: `` `Counter::add`: message ``.
    pub fn located(&self) -> String {
        match &self.place {
            Some(place) => format!("`{place}`: {}", self.message),
            None => self.message.clone(),
        }
    }

    pub fn help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    /// The 1-based line and column the declaration starts at (outside a macro; inside one, the macro's own span).
    #[cfg(feature = "codegen")]
    pub fn line_column(&self) -> (usize, usize) {
        let start = self.span.start();
        (start.line, start.column + 1)
    }

    /// The message as the macro reports it: `` [REXC0102] `Counter::add`: message ``, then `= help: ...` on its own
    /// line.
    pub fn text(&self) -> String {
        match &self.help {
            Some(help) => format!("[{}] {}\n= help: {help}", self.code, self.located()),
            None => format!("[{}] {}", self.code, self.located()),
        }
    }

    /// `error[REXC0102]: message` and `  --> file:line:column`, as rustc writes an error.
    #[cfg(feature = "codegen")]
    pub fn in_file(&self, file: &str) -> String {
        let (line, column) = self.line_column();
        let mut out = format!("error[{}]: {}\n  --> {file}:{line}:{column}", self.code, self.located());
        if let Some(help) = &self.help {
            out.push_str(&format!("\n   = help: {help}"));
        }
        out
    }

    /// The error a macro returns, pointing at the declaration.
    pub fn to_syn(&self) -> syn::Error {
        syn::Error::new(self.span, self.text())
    }
}

/// `line:column: [CODE] message` (with `codegen` feature), or `[CODE] message`.
impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        #[cfg(feature = "codegen")]
        {
            let (line, column) = self.line_column();
            write!(f, "{line}:{column}: {}", self.text())
        }
        #[cfg(not(feature = "codegen"))]
        {
            f.write_str(&self.text())
        }
    }
}

/// Rust that does not parse.
impl From<syn::Error> for Diagnostic {
    fn from(error: syn::Error) -> Self {
        Diagnostic::new(crate::codes::SYNTAX, error.span(), error.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Diagnostic>;
