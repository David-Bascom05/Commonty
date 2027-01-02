//! What can go wrong reading a PDF. None of these is a crash: a caller shows
//! what it could read, or the file card.
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Not a PDF at all (no header within the first kilobyte)
    NotPdf,
    /// A limit was passed (`Limits`): which one
    Limit(&'static str),
    /// The caller stopped it (`Cancel`)
    Cancelled,
    /// Bytes that are not what the syntax asks for, and where
    Syntax { at: usize, what: &'static str },
    /// An object that is not in the file (or only as free)
    Missing(crate::ObjId),
    /// A reference that leads back to itself
    Cycle(crate::ObjId),
    /// What a file asks of a reader that this one does not do (yet): named
    Unsupported(&'static str),
    /// Encrypted, and the password given (none: the empty one) does not open it
    Encrypted,
    /// Encrypted in a way this does not read
    Cipher,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotPdf => write!(f, "not a PDF file"),
            Error::Limit(what) => write!(f, "past a limit: {what}"),
            Error::Cancelled => write!(f, "stopped"),
            Error::Syntax { at, what } => write!(f, "{what} at byte {at}"),
            Error::Missing(id) => write!(f, "object {} {} is not in the file", id.num, id.gen),
            Error::Cycle(id) => write!(f, "object {} {} refers to itself", id.num, id.gen),
            Error::Unsupported(what) => write!(f, "not supported: {what}"),
            Error::Encrypted => write!(f, "the file is encrypted"),
            Error::Cipher => write!(f, "it is encrypted in a way Commonty does not know"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;
