use thiserror::Error as ThisError;

/// The one error type of the core and its ports.
#[derive(Debug, Clone, PartialEq, Eq, ThisError)]
pub enum Error {
    /// A feature that a later phase will build.
    #[error("not implemented yet: {0}")]
    NotImplemented(&'static str),
    /// Settings or input that break a rule (for example an empty crop rect).
    #[error("invalid input: {0}")]
    Invalid(String),
    /// An adapter failed (capture, input, disk, ...).
    #[error("{0}")]
    Port(String),
}

impl Error {
    /// Stable code for the UI, which translates it.
    pub fn code(&self) -> &'static str {
        match self {
            Error::NotImplemented(_) => "not_implemented",
            Error::Invalid(_) => "invalid",
            Error::Port(_) => "port",
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;
