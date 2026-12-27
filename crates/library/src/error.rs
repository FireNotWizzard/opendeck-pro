#[derive(Debug, thiserror::Error)]
pub enum LibError {
    #[error("base de données : {0}")]
    Db(#[from] rusqlite::Error),
    #[error("fichier : {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Rejected(String),
    #[error("introuvable : {0}")]
    NotFound(String),
    #[error("format invalide : {0}")]
    Format(String),
    #[error("opération annulée")]
    Cancelled,
}

pub type Result<T> = std::result::Result<T, LibError>;

impl From<serde_json::Error> for LibError {
    fn from(e: serde_json::Error) -> Self {
        Self::Format(e.to_string())
    }
}

/// Un fichier piégé peut faire paniquer un lecteur de tags tiers : la panne reste limitée à ce fichier.
pub(crate) fn contained<T>(f: impl FnOnce() -> T) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).ok()
}

pub(crate) fn reject<T>(m: impl Into<String>) -> Result<T> {
    Err(LibError::Rejected(m.into()))
}
