use std::sync::Arc;

use async_trait::async_trait;
use rand::RngCore;

use crate::error::{AppError, AppResult};

const SERVICE: &str = "com.darrenmoore.voiceflowdesktop";
#[cfg(feature = "acceptance-harness")]
const DATABASE_KEY_NAME: &str = "database-key-acceptance-target-v2";
#[cfg(not(feature = "acceptance-harness"))]
const DATABASE_KEY_NAME: &str = "database-key-v7";
const OPENAI_KEY_NAME: &str = "openai-api-key";

#[async_trait]
pub trait SecretStore: Send + Sync {
    async fn put(&self, name: &str, value: &str) -> AppResult<()>;
    async fn get(&self, name: &str) -> AppResult<Option<String>>;
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "used by the pending secure credential reset command"
        )
    )]
    async fn delete(&self, name: &str) -> AppResult<()>;
}

#[derive(Default)]
pub struct NativeSecretStore;

#[async_trait]
impl SecretStore for NativeSecretStore {
    async fn put(&self, name: &str, value: &str) -> AppResult<()> {
        let entry = keyring::Entry::new(SERVICE, name)
            .map_err(|error| AppError::Secret(error.to_string()))?;
        entry
            .set_password(value)
            .map_err(|error| AppError::Secret(error.to_string()))
    }

    async fn get(&self, name: &str) -> AppResult<Option<String>> {
        let entry = keyring::Entry::new(SERVICE, name)
            .map_err(|error| AppError::Secret(error.to_string()))?;
        match entry.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(AppError::Secret(error.to_string())),
        }
    }

    async fn delete(&self, name: &str) -> AppResult<()> {
        let entry = keyring::Entry::new(SERVICE, name)
            .map_err(|error| AppError::Secret(error.to_string()))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(AppError::Secret(error.to_string())),
        }
    }
}

pub async fn get_or_create_database_key(store: Arc<dyn SecretStore>) -> AppResult<String> {
    if let Some(key) = store.get(DATABASE_KEY_NAME).await? {
        if key.len() == 64 && key.chars().all(|character| character.is_ascii_hexdigit()) {
            return Ok(key);
        }
        return Err(AppError::Secret(
            "database key exists but has an invalid format; refusing to overwrite it".into(),
        ));
    }

    let mut bytes = [0_u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    let key = hex::encode(bytes);
    store.put(DATABASE_KEY_NAME, &key).await?;
    Ok(key)
}

pub async fn save_openai_key(store: Arc<dyn SecretStore>, key: &str) -> AppResult<()> {
    let trimmed = key.trim();
    if trimmed.len() < 20 || !trimmed.starts_with("sk-") {
        return Err(AppError::InvalidInput(
            "the OpenAI API key format is not valid".into(),
        ));
    }
    store.put(OPENAI_KEY_NAME, trimmed).await
}

pub async fn openai_key(store: Arc<dyn SecretStore>) -> AppResult<Option<String>> {
    store.get(OPENAI_KEY_NAME).await
}

#[cfg(test)]
pub mod tests_support {
    use super::*;
    use std::{collections::HashMap, sync::Mutex};

    #[derive(Default)]
    pub struct MemorySecretStore(pub Mutex<HashMap<String, String>>);

    #[async_trait]
    impl SecretStore for MemorySecretStore {
        async fn put(&self, name: &str, value: &str) -> AppResult<()> {
            self.0.lock().unwrap().insert(name.into(), value.into());
            Ok(())
        }
        async fn get(&self, name: &str) -> AppResult<Option<String>> {
            Ok(self.0.lock().unwrap().get(name).cloned())
        }
        async fn delete(&self, name: &str) -> AppResult<()> {
            self.0.lock().unwrap().remove(name);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DATABASE_KEY_NAME, SecretStore, get_or_create_database_key,
        tests_support::MemorySecretStore,
    };
    use std::sync::Arc;

    #[tokio::test]
    async fn database_key_is_stable_and_can_be_removed() {
        let store = Arc::new(MemorySecretStore::default());
        let first = get_or_create_database_key(store.clone()).await.unwrap();
        let second = get_or_create_database_key(store.clone()).await.unwrap();
        assert_eq!(first, second);
        assert_eq!(first.len(), 64);

        store.delete(DATABASE_KEY_NAME).await.unwrap();
        assert!(store.get(DATABASE_KEY_NAME).await.unwrap().is_none());
    }
}
