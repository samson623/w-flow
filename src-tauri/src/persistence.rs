use std::{path::Path, str::FromStr, sync::Mutex};

use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

use crate::{
    domain::{CleanupMode, HistoryItem, JobState, TargetSnapshot, require_transition},
    error::{AppError, AppResult},
};

pub struct Database {
    connection: Mutex<Connection>,
}

impl Database {
    pub fn open(path: &Path, key_hex: &str) -> AppResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let connection = Connection::open(path)?;
        Self::configure(&connection, key_hex)?;
        let database = Self {
            connection: Mutex::new(connection),
        };
        database.migrate()?;
        Ok(database)
    }

    #[cfg(test)]
    fn in_memory() -> AppResult<Self> {
        let connection = Connection::open_in_memory()?;
        Self::configure(
            &connection,
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        )?;
        let database = Self {
            connection: Mutex::new(connection),
        };
        database.migrate()?;
        Ok(database)
    }

    fn configure(connection: &Connection, key_hex: &str) -> AppResult<()> {
        if key_hex.len() != 64
            || !key_hex
                .chars()
                .all(|character| character.is_ascii_hexdigit())
        {
            return Err(AppError::Storage("invalid SQLCipher key".into()));
        }
        connection.execute_batch(&format!(
            "PRAGMA key = \"x'{key_hex}'\";
             PRAGMA cipher_compatibility = 4;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;
             PRAGMA journal_mode = WAL;
             PRAGMA temp_store = MEMORY;
             PRAGMA secure_delete = ON;"
        ))?;
        connection
            .query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))
            .map_err(|error| AppError::Storage(format!("database key rejected: {error}")))?;
        Ok(())
    }

    fn migrate(&self) -> AppResult<()> {
        self.connection.lock().unwrap().execute_batch(
            "CREATE TABLE IF NOT EXISTS jobs (
                id TEXT PRIMARY KEY NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                state TEXT NOT NULL,
                raw_text TEXT,
                final_text TEXT,
                error_code TEXT,
                target_json TEXT,
                audio_path TEXT,
                insertion_json TEXT
            );
            CREATE INDEX IF NOT EXISTS jobs_created_at_idx ON jobs(created_at DESC);
            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY NOT NULL,
                value TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS dictionary_entries (
                id TEXT PRIMARY KEY NOT NULL,
                canonical TEXT NOT NULL UNIQUE,
                spoken_aliases_json TEXT NOT NULL DEFAULT '[]',
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );",
        )?;
        Ok(())
    }

    pub fn create_job(&self, target: &TargetSnapshot, audio_path: &Path) -> AppResult<String> {
        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        self.connection.lock().unwrap().execute(
            "INSERT INTO jobs (id, created_at, updated_at, state, target_json, audio_path)
             VALUES (?1, ?2, ?2, ?3, ?4, ?5)",
            params![
                id,
                now,
                JobState::Created.to_string(),
                serde_json::to_string(target)
                    .map_err(|error| AppError::Storage(error.to_string()))?,
                audio_path.to_string_lossy()
            ],
        )?;
        Ok(id)
    }

    pub fn state(&self, id: &str) -> AppResult<JobState> {
        let value: String = self.connection.lock().unwrap().query_row(
            "SELECT state FROM jobs WHERE id = ?1",
            [id],
            |row| row.get(0),
        )?;
        JobState::from_str(&value)
    }

    pub fn transition(&self, id: &str, next: JobState) -> AppResult<()> {
        let mut connection = self.connection.lock().unwrap();
        let transaction = connection.transaction()?;
        let current_value: String =
            transaction.query_row("SELECT state FROM jobs WHERE id = ?1", [id], |row| {
                row.get(0)
            })?;
        let current = JobState::from_str(&current_value)?;
        require_transition(current, next)?;
        transaction.execute(
            "UPDATE jobs SET state = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, next.to_string(), Utc::now().to_rfc3339()],
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn set_audio_path(&self, id: &str, path: &Path) -> AppResult<()> {
        self.connection.lock().unwrap().execute(
            "UPDATE jobs SET audio_path = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, path.to_string_lossy(), Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn store_raw_transcript(&self, id: &str, text: &str) -> AppResult<()> {
        let mut connection = self.connection.lock().unwrap();
        let transaction = connection.transaction()?;
        let state_value: String =
            transaction.query_row("SELECT state FROM jobs WHERE id = ?1", [id], |row| {
                row.get(0)
            })?;
        let current = JobState::from_str(&state_value)?;
        require_transition(current, JobState::Transcribed)?;
        transaction.execute(
            "UPDATE jobs SET raw_text = ?2, final_text = ?2, state = ?3, updated_at = ?4 WHERE id = ?1",
            params![id, text, JobState::Transcribed.to_string(), Utc::now().to_rfc3339()],
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn store_cleaned_transcript(&self, id: &str, text: &str) -> AppResult<()> {
        let mut connection = self.connection.lock().unwrap();
        let transaction = connection.transaction()?;
        let state_value: String =
            transaction.query_row("SELECT state FROM jobs WHERE id = ?1", [id], |row| {
                row.get(0)
            })?;
        let current = JobState::from_str(&state_value)?;
        require_transition(current, JobState::Cleaned)?;
        transaction.execute(
            "UPDATE jobs SET final_text = ?2, state = ?3, updated_at = ?4 WHERE id = ?1",
            params![
                id,
                text,
                JobState::Cleaned.to_string(),
                Utc::now().to_rfc3339()
            ],
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn store_insertion(&self, id: &str, result: &serde_json::Value) -> AppResult<()> {
        self.connection.lock().unwrap().execute(
            "UPDATE jobs SET insertion_json = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, result.to_string(), Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn fail(&self, id: &str, error_code: &str) -> AppResult<()> {
        let current = self.state(id)?;
        if current == JobState::RecoverableFailure {
            return Ok(());
        }
        require_transition(current, JobState::RecoverableFailure)?;
        self.connection.lock().unwrap().execute(
            "UPDATE jobs SET state = ?2, error_code = ?3, updated_at = ?4 WHERE id = ?1",
            params![
                id,
                JobState::RecoverableFailure.to_string(),
                error_code,
                Utc::now().to_rfc3339()
            ],
        )?;
        Ok(())
    }

    pub fn setting(&self, key: &str) -> AppResult<Option<String>> {
        self.connection
            .lock()
            .unwrap()
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
                row.get(0)
            })
            .optional()
            .map_err(Into::into)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> AppResult<()> {
        self.connection.lock().unwrap().execute(
            "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![key, value, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn active_model(&self) -> AppResult<String> {
        Ok(self
            .setting("active_model")?
            .unwrap_or_else(|| "small.en".into()))
    }

    pub fn cleanup_mode(&self) -> AppResult<CleanupMode> {
        self.setting("cleanup_mode")?
            .map(|value| CleanupMode::from_str(&value))
            .unwrap_or(Ok(CleanupMode::Raw))
    }

    pub fn history(&self, limit: usize) -> AppResult<Vec<HistoryItem>> {
        let connection = self.connection.lock().unwrap();
        let mut statement = connection.prepare(
            "SELECT id, created_at, state, raw_text, final_text, error_code
             FROM jobs ORDER BY created_at DESC LIMIT ?1",
        )?;
        let items = statement
            .query_map([limit as i64], |row| {
                let created: String = row.get(1)?;
                Ok((
                    row.get::<_, String>(0)?,
                    created,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        items
            .into_iter()
            .map(|(id, created, state, raw_text, final_text, error_code)| {
                Ok(HistoryItem {
                    id,
                    created_at: DateTime::parse_from_rfc3339(&created)
                        .map_err(|error| AppError::Storage(error.to_string()))?
                        .with_timezone(&Utc),
                    state,
                    raw_text,
                    final_text,
                    error_code,
                })
            })
            .collect()
    }

    pub fn recover_interrupted_jobs(&self) -> AppResult<usize> {
        let terminal = [
            JobState::Inserted.to_string(),
            JobState::Canceled.to_string(),
            JobState::RecoverableFailure.to_string(),
            JobState::AmbiguousInsertion.to_string(),
            JobState::Expired.to_string(),
        ];
        let changed = self.connection.lock().unwrap().execute(
            "UPDATE jobs
             SET state = ?1, error_code = 'process_interrupted', updated_at = ?2
             WHERE state NOT IN (?3, ?4, ?5, ?6, ?7)",
            params![
                JobState::RecoverableFailure.to_string(),
                Utc::now().to_rfc3339(),
                terminal[0],
                terminal[1],
                terminal[2],
                terminal[3],
                terminal[4]
            ],
        )?;
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> TargetSnapshot {
        TargetSnapshot {
            target_id: "test-target".into(),
            process_id: 42,
            application_name: Some("Test".into()),
            element_role: Some("AXTextArea".into()),
            selection_hash: None,
            captured_at: Utc::now(),
        }
    }

    #[test]
    fn durable_primary_job_path() {
        let db = Database::in_memory().unwrap();
        let id = db.create_job(&target(), Path::new("capture.pcm")).unwrap();
        db.transition(&id, JobState::Capturing).unwrap();
        db.transition(&id, JobState::Captured).unwrap();
        db.transition(&id, JobState::Transcribing).unwrap();
        db.store_raw_transcript(&id, "hello world").unwrap();
        db.transition(&id, JobState::ValidatingTarget).unwrap();
        db.transition(&id, JobState::Inserting).unwrap();
        db.transition(&id, JobState::Inserted).unwrap();
        let history = db.history(10).unwrap();
        assert_eq!(history[0].raw_text.as_deref(), Some("hello world"));
        assert_eq!(history[0].state, "inserted");
    }

    #[test]
    fn raw_and_cleaned_text_are_both_retained() {
        let db = Database::in_memory().unwrap();
        let id = db.create_job(&target(), Path::new("capture.pcm")).unwrap();
        db.transition(&id, JobState::Capturing).unwrap();
        db.transition(&id, JobState::Captured).unwrap();
        db.transition(&id, JobState::Transcribing).unwrap();
        db.store_raw_transcript(&id, "hello comma world").unwrap();
        db.transition(&id, JobState::Cleaning).unwrap();
        db.store_cleaned_transcript(&id, "Hello, world.").unwrap();
        let history = db.history(1).unwrap();
        assert_eq!(history[0].raw_text.as_deref(), Some("hello comma world"));
        assert_eq!(history[0].final_text.as_deref(), Some("Hello, world."));
    }

    #[test]
    fn interrupted_job_is_made_recoverable() {
        let db = Database::in_memory().unwrap();
        let id = db.create_job(&target(), Path::new("capture.pcm")).unwrap();
        db.transition(&id, JobState::Capturing).unwrap();
        assert_eq!(db.recover_interrupted_jobs().unwrap(), 1);
        let history = db.history(1).unwrap();
        assert_eq!(history[0].state, "recoverable_failure");
        assert_eq!(
            history[0].error_code.as_deref(),
            Some("process_interrupted")
        );
    }
}
