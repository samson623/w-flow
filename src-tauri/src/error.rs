use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("storage error: {0}")]
    Storage(String),
    #[error("secure storage error: {0}")]
    Secret(String),
    #[error("audio error: {0}")]
    Audio(String),
    #[error("model error: {0}")]
    Model(String),
    #[error("transcription error: {0}")]
    Transcription(String),
    #[error("cleanup error: {0}")]
    Cleanup(String),
    #[error("platform error: {0}")]
    Platform(String),
    #[error("permission required: {0}")]
    Permission(String),
    #[error("workflow error: {0}")]
    Workflow(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

impl From<rusqlite::Error> for AppError {
    fn from(value: rusqlite::Error) -> Self {
        Self::Storage(value.to_string())
    }
}

impl From<reqwest::Error> for AppError {
    fn from(value: reqwest::Error) -> Self {
        Self::Model(value.to_string())
    }
}

pub type AppResult<T> = Result<T, AppError>;
