use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::{fmt::Display, str::FromStr};

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowState {
    Idle,
    Capturing,
    Transcribing,
    Inserting,
    RecoverableFailure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Created,
    Capturing,
    Captured,
    Transcribing,
    Transcribed,
    Cleaning,
    Cleaned,
    ValidatingTarget,
    Inserting,
    Inserted,
    Canceled,
    RecoverableFailure,
    AmbiguousInsertion,
    Expired,
}

impl JobState {
    pub fn can_transition_to(self, next: Self) -> bool {
        use JobState::*;
        matches!(
            (self, next),
            (Created, Capturing)
                | (Created, RecoverableFailure)
                | (Capturing, Captured)
                | (Capturing, Canceled)
                | (Capturing, RecoverableFailure)
                | (Captured, Transcribing)
                | (Captured, RecoverableFailure)
                | (Transcribing, Transcribed)
                | (Transcribing, RecoverableFailure)
                | (Transcribed, Cleaning)
                | (Transcribed, ValidatingTarget)
                | (Transcribed, RecoverableFailure)
                | (Cleaning, Cleaned)
                | (Cleaning, ValidatingTarget)
                | (Cleaning, RecoverableFailure)
                | (Cleaned, ValidatingTarget)
                | (Cleaned, RecoverableFailure)
                | (ValidatingTarget, Inserting)
                | (ValidatingTarget, RecoverableFailure)
                | (Inserting, Inserted)
                | (Inserting, AmbiguousInsertion)
                | (Inserting, RecoverableFailure)
                | (RecoverableFailure, Transcribing)
                | (RecoverableFailure, Cleaning)
                | (RecoverableFailure, ValidatingTarget)
                | (RecoverableFailure, Expired)
        )
    }
}

impl Display for JobState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let value = serde_json::to_value(self).map_err(|_| std::fmt::Error)?;
        f.write_str(value.as_str().ok_or(std::fmt::Error)?)
    }
}

impl FromStr for JobState {
    type Err = AppError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        serde_json::from_value(serde_json::Value::String(value.to_owned()))
            .map_err(|_| AppError::Storage(format!("unknown job state: {value}")))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanupMode {
    Raw,
    Polish,
    Concise,
    Professional,
}

impl Display for CleanupMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let value = serde_json::to_value(self).map_err(|_| std::fmt::Error)?;
        f.write_str(value.as_str().ok_or(std::fmt::Error)?)
    }
}

impl FromStr for CleanupMode {
    type Err = AppError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        serde_json::from_value(serde_json::Value::String(value.to_owned()))
            .map_err(|_| AppError::InvalidInput(format!("unknown cleanup mode: {value}")))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionState {
    Unknown,
    NotDetermined,
    Granted,
    Denied,
    Restricted,
    NotRequired,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionSnapshot {
    pub microphone: PermissionState,
    pub accessibility: PermissionState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetSnapshot {
    pub target_id: String,
    pub process_id: u32,
    pub application_name: Option<String>,
    pub element_role: Option<String>,
    pub selection_hash: Option<String>,
    pub captured_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InsertionVerification {
    Verified,
    DispatchedUnverified,
    Rejected,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InsertionResult {
    pub strategy: String,
    pub verification: InsertionVerification,
    pub clipboard_restored: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSnapshot {
    pub id: String,
    pub label: String,
    pub bytes: u64,
    pub installed: bool,
    pub recommended: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryItem {
    pub id: String,
    pub created_at: DateTime<Utc>,
    pub state: String,
    pub raw_text: Option<String>,
    pub final_text: Option<String>,
    pub error_code: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSnapshot {
    pub platform: String,
    pub workflow: WorkflowState,
    pub active_job_id: Option<String>,
    pub permissions: PermissionSnapshot,
    pub models: Vec<ModelSnapshot>,
    pub active_model: String,
    pub cleanup_mode: CleanupMode,
    pub has_api_key: bool,
    pub history: Vec<HistoryItem>,
    pub status_message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressEvent {
    pub stage: String,
    pub message: String,
    pub progress: Option<f64>,
}

pub fn require_transition(current: JobState, next: JobState) -> AppResult<()> {
    if current.can_transition_to(next) {
        Ok(())
    } else {
        Err(AppError::Workflow(format!(
            "illegal job transition {current} -> {next}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_path_is_legal() {
        let states = [
            JobState::Created,
            JobState::Capturing,
            JobState::Captured,
            JobState::Transcribing,
            JobState::Transcribed,
            JobState::ValidatingTarget,
            JobState::Inserting,
            JobState::Inserted,
        ];
        for pair in states.windows(2) {
            assert!(pair[0].can_transition_to(pair[1]));
        }
    }

    #[test]
    fn cannot_repeat_insertion() {
        assert!(!JobState::Inserted.can_transition_to(JobState::Inserting));
    }

    #[test]
    fn ambiguous_insertion_is_terminal() {
        assert!(!JobState::AmbiguousInsertion.can_transition_to(JobState::Inserting));
    }
}
