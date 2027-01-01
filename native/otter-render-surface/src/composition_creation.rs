//! Admission evidence for candidates whose creation failed; separate original errors from HWND association state, without guessing from HRESULTs/error strings.
use windows::core::Error;

#[derive(Debug)]
pub struct Failure {
    error: Error,
    fallback_allowed: bool,
}
pub type Result<T> = std::result::Result<T, Failure>;

impl Failure {
    pub fn with_context(self, context: impl std::fmt::Display) -> Self {
        Self {
            error: Error::new(self.error.code(), format!("{context}; {}", self.error)),
            fallback_allowed: self.fallback_allowed,
        }
    }
    /// Once association has been attempted, even starting asynchronous retirement cannot directly authorize the next candidate to take over.
    pub fn attached(error: Error) -> Self {
        Self {
            error,
            fallback_allowed: false,
        }
    }
    pub fn fallback_allowed(&self) -> bool {
        self.fallback_allowed
    }
    pub fn into_error(self) -> Error {
        self.error
    }
}
impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self {
            error,
            fallback_allowed: true,
        }
    }
}
