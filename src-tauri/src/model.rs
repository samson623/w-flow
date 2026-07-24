use std::{
    collections::HashSet,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use tokio::{fs::File as TokioFile, io::AsyncWriteExt};

use crate::{
    domain::ModelSnapshot,
    error::{AppError, AppResult},
};

#[derive(Debug, Clone, Copy)]
pub struct ModelDefinition {
    pub id: &'static str,
    pub label: &'static str,
    pub filename: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
    pub recommended: bool,
}

pub const MODELS: &[ModelDefinition] = &[
    ModelDefinition {
        id: "small.en",
        label: "Small English",
        filename: "ggml-small.en.bin",
        bytes: 487_614_201,
        sha256: "c6138d6d58ecc8322097e0f987c32f1be8bb0a18532a3f88f734d1bbf9c41e5d",
        recommended: true,
    },
    ModelDefinition {
        id: "base.en",
        label: "Base English",
        filename: "ggml-base.en.bin",
        bytes: 147_964_211,
        sha256: "a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002",
        recommended: false,
    },
];

pub struct ModelManager {
    directory: PathBuf,
    client: reqwest::Client,
    verified: Mutex<HashSet<String>>,
}

impl ModelManager {
    pub fn new(directory: PathBuf) -> AppResult<Self> {
        std::fs::create_dir_all(&directory)?;
        let client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(15))
            .timeout(std::time::Duration::from_secs(60 * 30))
            .user_agent("VoiceFlow-Desktop/0.1.0")
            .build()
            .map_err(|error| AppError::Model(error.to_string()))?;
        let manager = Self {
            directory,
            client,
            verified: Mutex::new(HashSet::new()),
        };
        for definition in MODELS {
            let path = manager.directory.join(definition.filename);
            if !path.is_file() {
                continue;
            }
            if manager.validate_file(definition.id, &path).is_ok() {
                manager
                    .verified
                    .lock()
                    .unwrap()
                    .insert(definition.id.into());
            } else {
                let quarantine =
                    path.with_extension(format!("bin.corrupt.{}", uuid::Uuid::new_v4().simple()));
                std::fs::rename(&path, quarantine).map_err(|error| {
                    AppError::Model(format!(
                        "a corrupt model was found but could not be quarantined: {error}"
                    ))
                })?;
            }
        }
        Ok(manager)
    }

    fn definition(id: &str) -> AppResult<&'static ModelDefinition> {
        MODELS
            .iter()
            .find(|model| model.id == id)
            .ok_or_else(|| AppError::InvalidInput(format!("unknown model: {id}")))
    }

    pub fn model_path(&self, id: &str) -> AppResult<PathBuf> {
        Ok(self.directory.join(Self::definition(id)?.filename))
    }

    pub fn is_installed(&self, definition: &ModelDefinition) -> bool {
        self.verified.lock().unwrap().contains(definition.id)
    }

    pub fn snapshots(&self) -> Vec<ModelSnapshot> {
        MODELS
            .iter()
            .map(|model| ModelSnapshot {
                id: model.id.into(),
                label: model.label.into(),
                bytes: model.bytes,
                installed: self.is_installed(model),
                recommended: model.recommended,
            })
            .collect()
    }

    pub async fn download<F>(&self, id: &str, progress: F) -> AppResult<PathBuf>
    where
        F: Fn(u64, u64) + Send + Sync + 'static,
    {
        let definition = *Self::definition(id)?;
        let destination = self.directory.join(definition.filename);
        if self.is_installed(&definition) {
            return Ok(destination);
        }
        let partial = destination.with_extension("bin.partial");
        if partial.exists() {
            tokio::fs::remove_file(&partial).await?;
        }
        let url = format!(
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/{}",
            definition.filename
        );
        let response = self.client.get(url).send().await?.error_for_status()?;
        if let Some(length) = response.content_length()
            && length != definition.bytes
        {
            return Err(AppError::Model(format!(
                "model size mismatch before download: expected {}, server reported {length}",
                definition.bytes
            )));
        }
        let progress = Arc::new(progress);
        let mut file = TokioFile::create(&partial).await?;
        let mut stream = response.bytes_stream();
        let mut downloaded = 0_u64;
        let mut hasher = Sha256::new();
        while let Some(chunk) = stream.next().await {
            let bytes = chunk.map_err(|error| AppError::Model(error.to_string()))?;
            file.write_all(&bytes).await?;
            hasher.update(&bytes);
            downloaded += bytes.len() as u64;
            progress(downloaded, definition.bytes);
        }
        file.flush().await?;
        drop(file);
        if downloaded != definition.bytes {
            let _ = tokio::fs::remove_file(&partial).await;
            return Err(AppError::Model(format!(
                "model download incomplete: expected {}, received {downloaded}",
                definition.bytes
            )));
        }
        let digest = hex::encode(hasher.finalize());
        if digest != definition.sha256 {
            let _ = tokio::fs::remove_file(&partial).await;
            return Err(AppError::Model(format!(
                "model checksum mismatch for {}",
                definition.id
            )));
        }
        tokio::fs::rename(&partial, &destination).await?;
        self.validate_file(id, &destination)?;
        self.verified.lock().unwrap().insert(id.into());
        Ok(destination)
    }

    pub fn validate_file(&self, id: &str, path: &Path) -> AppResult<()> {
        let definition = Self::definition(id)?;
        let metadata = std::fs::metadata(path)?;
        if metadata.len() != definition.bytes {
            return Err(AppError::Model("model file has the wrong size".into()));
        }
        let mut file = std::fs::File::open(path)?;
        let mut buffer = vec![0_u8; 1024 * 1024];
        let mut hasher = Sha256::new();
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        let digest = hex::encode(hasher.finalize());
        if digest != definition.sha256 {
            return Err(AppError::Model("model file checksum failed".into()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_has_unique_models_and_valid_hashes() {
        let mut ids = std::collections::HashSet::new();
        for model in MODELS {
            assert!(ids.insert(model.id));
            assert_eq!(model.sha256.len(), 64);
            assert!(
                model
                    .sha256
                    .chars()
                    .all(|character| character.is_ascii_hexdigit())
            );
            assert!(model.bytes > 100_000_000);
        }
    }
}
