use std::{
    fs::OpenOptions,
    io::Write,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    sync::{Arc, Mutex},
};

use tauri::{AppHandle, Emitter, Manager};

use crate::{
    audio::RecordingSession,
    cleanup::CleanupService,
    domain::{
        AppSnapshot, CleanupMode, JobState, PermissionState, ProgressEvent, TargetSnapshot,
        WorkflowState,
    },
    error::{AppError, AppResult},
    model::ModelManager,
    persistence::Database,
    platform::{PlatformIntegration, create_platform},
    secret_store::{
        NativeSecretStore, SecretStore, get_or_create_database_key, openai_key, save_openai_key,
    },
    transcription::WhisperTranscriber,
};

struct RuntimeStatus {
    workflow: WorkflowState,
    active_job_id: Option<String>,
    message: String,
}

struct ActiveCapture {
    job_id: String,
    target: TargetSnapshot,
    session: RecordingSession,
}

static HUD_EVENT_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub struct AppRuntime {
    database: Arc<Database>,
    secrets: Arc<dyn SecretStore>,
    platform: Arc<dyn PlatformIntegration>,
    models: Arc<ModelManager>,
    cleanup: Arc<CleanupService>,
    recovery_directory: PathBuf,
    diagnostic_log_path: PathBuf,
    status: Mutex<RuntimeStatus>,
    capture: Mutex<Option<ActiveCapture>>,
    last_dictation_finished: Mutex<Option<std::time::Instant>>,
}

impl AppRuntime {
    pub async fn initialize(app_data_directory: PathBuf) -> AppResult<Arc<Self>> {
        let data_directory = app_data_directory.join("data");
        let model_directory = app_data_directory.join("models");
        let recovery_directory = app_data_directory.join("recovery");
        let log_directory = app_data_directory.join("logs");
        for directory in [
            &data_directory,
            &model_directory,
            &recovery_directory,
            &log_directory,
        ] {
            std::fs::create_dir_all(directory)?;
        }
        let secrets: Arc<dyn SecretStore> = Arc::new(NativeSecretStore);
        let database_key = get_or_create_database_key(Arc::clone(&secrets)).await?;
        let database_name = if cfg!(feature = "acceptance-harness") {
            "voiceflow-acceptance-target-v2.db"
        } else {
            "voiceflow-v7.db"
        };
        let database = Arc::new(Database::open(
            &data_directory.join(database_name),
            &database_key,
        )?);
        database.recover_interrupted_jobs()?;
        let models = Arc::new(ModelManager::new(model_directory)?);
        let cleanup = Arc::new(CleanupService::new(Arc::clone(&secrets))?);
        let runtime = Arc::new(Self {
            database,
            secrets,
            platform: create_platform(),
            models,
            cleanup,
            recovery_directory,
            diagnostic_log_path: log_directory.join("runtime.log"),
            status: Mutex::new(RuntimeStatus {
                workflow: WorkflowState::Idle,
                active_job_id: None,
                message: "Ready for local dictation".into(),
            }),
            capture: Mutex::new(None),
            last_dictation_finished: Mutex::new(None),
        });
        runtime.log_event("startup", "runtime initialized");
        Ok(runtime)
    }

    fn log_event(&self, event: &str, message: &str) {
        let line = format!(
            "{}\t{}\t{}\n",
            chrono::Utc::now().to_rfc3339(),
            event,
            message
        );
        if let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.diagnostic_log_path)
        {
            let _ = file.write_all(line.as_bytes());
        }
    }

    fn emit(app: &AppHandle, stage: &str, message: impl Into<String>, progress: Option<f64>) {
        let message = message.into();
        let _ = app.emit(
            "voiceflow://progress",
            ProgressEvent {
                stage: stage.into(),
                message: message.clone(),
                progress,
            },
        );
        let show_hud = matches!(
            stage,
            "capturing"
                | "captured"
                | "transcribing"
                | "cleaning"
                | "inserting"
                | "inserted"
                | "error"
                | "recoverable_failure"
        );
        if !show_hud {
            return;
        }
        let sequence = HUD_EVENT_SEQUENCE.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(hud) = app.get_webview_window("hud") {
            #[cfg(target_os = "macos")]
            {
                let hud_to_show = hud.clone();
                // A background accessory app's normal `show` can leave its
                // window behind the active app (notably browsers, Stage
                // Manager sets, and full-screen apps). Order the non-focusable
                // HUD on AppKit's main thread without activating VoiceFlow or
                // moving the user's insertion cursor.
                let _ = app.run_on_main_thread(move || {
                    let _ = hud_to_show.show();
                    if let Ok(ns_window) = hud_to_show.ns_window() {
                        let ns_window = ns_window.cast::<objc2_app_kit::NSWindow>();
                        unsafe { (&*ns_window).orderFrontRegardless() };
                    }
                });
            }
            #[cfg(not(target_os = "macos"))]
            let _ = hud.show();
            let hide_after = match stage {
                "inserted" => Some(std::time::Duration::from_millis(1_200)),
                "error" | "recoverable_failure" => Some(std::time::Duration::from_millis(3_200)),
                _ => None,
            };
            if let Some(delay) = hide_after {
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(delay).await;
                    if HUD_EVENT_SEQUENCE.load(Ordering::SeqCst) == sequence {
                        let _ = hud.hide();
                    }
                });
            }
        }
    }

    fn set_status(
        &self,
        workflow: WorkflowState,
        active_job_id: Option<String>,
        message: impl Into<String>,
    ) {
        *self.status.lock().unwrap() = RuntimeStatus {
            workflow,
            active_job_id,
            message: message.into(),
        };
    }

    pub async fn snapshot(&self) -> AppResult<AppSnapshot> {
        let permissions = self.platform.permissions().await?;
        self.log_event(
            "permissions",
            &format!(
                "microphone={:?} accessibility={:?}",
                permissions.microphone, permissions.accessibility
            ),
        );
        let has_api_key = openai_key(Arc::clone(&self.secrets)).await?.is_some();
        let active_model = self.database.active_model()?;
        let cleanup_mode = self.database.cleanup_mode()?;
        let history = self.database.history(20)?;
        let (workflow, active_job_id, status_message) = {
            let status = self.status.lock().unwrap();
            (
                status.workflow,
                status.active_job_id.clone(),
                status.message.clone(),
            )
        };
        Ok(AppSnapshot {
            platform: self.platform.platform_name().into(),
            workflow,
            active_job_id,
            permissions,
            models: self.models.snapshots(),
            active_model,
            cleanup_mode,
            has_api_key,
            history,
            status_message,
        })
    }

    pub async fn request_permissions(&self) -> AppResult<()> {
        let permissions = self.platform.request_permissions().await?;
        self.log_event(
            "permission_request",
            &format!(
                "microphone={:?} accessibility={:?}",
                permissions.microphone, permissions.accessibility
            ),
        );
        Ok(())
    }

    pub async fn onboard_permissions(&self) {
        match self.platform.permissions().await {
            Ok(permissions)
                if permissions.microphone != PermissionState::Granted
                    || permissions.accessibility != PermissionState::Granted =>
            {
                self.log_event("onboarding", "requesting missing native permissions");
                if let Err(error) = self.request_permissions().await {
                    self.log_event("onboarding_error", &error.to_string());
                }
            }
            Ok(_) => self.log_event("onboarding", "native permissions already granted"),
            Err(error) => self.log_event("onboarding_error", &error.to_string()),
        }
    }

    pub async fn save_api_key(&self, api_key: &str) -> AppResult<()> {
        save_openai_key(Arc::clone(&self.secrets), api_key).await
    }

    pub fn set_cleanup_mode(&self, mode: CleanupMode) -> AppResult<()> {
        self.database.set_setting("cleanup_mode", &mode.to_string())
    }

    pub fn set_active_model(&self, model_id: &str) -> AppResult<()> {
        let installed = self
            .models
            .snapshots()
            .into_iter()
            .find(|model| model.id == model_id)
            .ok_or_else(|| AppError::InvalidInput(format!("unknown model: {model_id}")))?;
        if !installed.installed {
            return Err(AppError::Model(
                "the selected model is not installed".into(),
            ));
        }
        self.database.set_setting("active_model", model_id)
    }

    pub async fn download_model(&self, app: AppHandle, model_id: String) -> AppResult<()> {
        self.set_status(
            WorkflowState::Idle,
            None,
            format!("Downloading {model_id}…"),
        );
        let progress_app = app.clone();
        let progress_model = model_id.clone();
        let result = self
            .models
            .download(&model_id, move |downloaded, total| {
                let progress = downloaded as f64 / total as f64;
                Self::emit(
                    &progress_app,
                    "model_download",
                    format!("Downloading {progress_model}: {:.0}%", progress * 100.0),
                    Some(progress),
                );
            })
            .await;
        match result {
            Ok(_) => {
                self.database.set_setting("active_model", &model_id)?;
                self.set_status(WorkflowState::Idle, None, format!("{model_id} is ready"));
                Self::emit(
                    &app,
                    "model_ready",
                    format!("{model_id} is ready"),
                    Some(1.0),
                );
                Ok(())
            }
            Err(error) => {
                self.set_status(WorkflowState::Idle, None, "Model download failed safely");
                Err(error)
            }
        }
    }

    pub fn start_dictation(&self, app: &AppHandle) -> AppResult<()> {
        self.log_event(
            "dictation_start_requested",
            "shortcut or UI command received",
        );
        if self.capture.lock().unwrap().is_some() {
            return Err(AppError::Workflow("a recording is already active".into()));
        }
        let active_model = self.database.active_model()?;
        let model_path = self.models.model_path(&active_model)?;
        if !model_path.is_file() {
            return Err(AppError::Model(format!(
                "download the {active_model} model before recording"
            )));
        }
        let target = self.platform.snapshot_target()?;
        let artifact_name = if cfg!(target_os = "macos") {
            format!("{}.i16.pcm", uuid::Uuid::new_v4())
        } else {
            format!("{}.f32.pcm", uuid::Uuid::new_v4())
        };
        let artifact_path = self.recovery_directory.join(artifact_name);
        let job_id = self.database.create_job(&target, &artifact_path)?;
        self.database.transition(&job_id, JobState::Capturing)?;
        let session = match RecordingSession::start(artifact_path) {
            Ok(session) => session,
            Err(error) => {
                let _ = self.database.fail(&job_id, "audio_start_failed");
                return Err(error);
            }
        };
        *self.capture.lock().unwrap() = Some(ActiveCapture {
            job_id: job_id.clone(),
            target,
            session,
        });
        self.log_event("capture_started", "microphone stream running");
        self.set_status(
            WorkflowState::Capturing,
            Some(job_id),
            "Recording locally — press the shortcut again to stop",
        );
        Self::emit(
            app,
            "capturing",
            "Recording locally — press the shortcut again to stop",
            None,
        );
        Ok(())
    }

    pub async fn stop_dictation(&self, app: AppHandle) -> AppResult<()> {
        let active = self
            .capture
            .lock()
            .unwrap()
            .take()
            .ok_or_else(|| AppError::Workflow("no recording is active".into()))?;
        let ActiveCapture {
            job_id,
            target,
            session,
        } = active;
        self.set_status(
            WorkflowState::Transcribing,
            Some(job_id.clone()),
            "Finishing the local recording…",
        );
        Self::emit(&app, "captured", "Finishing the local recording…", None);

        let captured = match tauri::async_runtime::spawn_blocking(move || session.stop()).await {
            Ok(Ok(captured)) => captured,
            Ok(Err(error)) => {
                let _ = self.database.fail(&job_id, "audio_stop_failed");
                self.set_status(
                    WorkflowState::RecoverableFailure,
                    Some(job_id),
                    "Audio capture failed; the recovery artifact was preserved",
                );
                return Err(error);
            }
            Err(error) => {
                let _ = self.database.fail(&job_id, "audio_worker_failed");
                return Err(AppError::Audio(error.to_string()));
            }
        };
        self.database.transition(&job_id, JobState::Captured)?;
        self.database.set_audio_path(&job_id, &captured.wav_path)?;
        self.database.transition(&job_id, JobState::Transcribing)?;
        let diagnostics = &captured.diagnostics;
        self.log_event(
            "capture_stopped",
            &format!(
                "device={} rate={} channels={} duration={:.2} source_rms={:.6} source_peak={:.6} prepared_rms={:.6} prepared_peak={:.6} gain={:.3} dropped_blocks={}",
                diagnostics.device_name,
                diagnostics.source_sample_rate,
                diagnostics.source_channels,
                diagnostics.duration_seconds,
                diagnostics.source_rms,
                diagnostics.source_peak,
                diagnostics.prepared_rms,
                diagnostics.prepared_peak,
                diagnostics.normalization_gain,
                captured.dropped_blocks,
            ),
        );
        // Near-silence means the microphone is muted, at zero input volume, or
        // the wrong device; surface that directly instead of letting Whisper
        // return a confusing non-speech label.
        if diagnostics.source_peak < 0.02 {
            let _ = self.database.fail(&job_id, "captured_silence");
            self.set_status(
                WorkflowState::RecoverableFailure,
                Some(job_id),
                "The microphone captured near-silence",
            );
            return Err(AppError::Audio(
                "the microphone captured near-silence; check the input device and input volume in System Settings → Sound, then try again"
                    .into(),
            ));
        }
        let diagnostic_message = format!(
            "Transcribing locally — {} at {} kHz/{} ch; input RMS {:.4}, peak {:.3}; prepared RMS {:.4}, peak {:.3}; gain {:.1}×; {:.1}s; {} dropped buffers",
            diagnostics.device_name,
            diagnostics.source_sample_rate / 1_000,
            diagnostics.source_channels,
            diagnostics.source_rms,
            diagnostics.source_peak,
            diagnostics.prepared_rms,
            diagnostics.prepared_peak,
            diagnostics.normalization_gain,
            diagnostics.duration_seconds,
            captured.dropped_blocks,
        );
        Self::emit(&app, "transcribing", &diagnostic_message, None);

        let model_path = self.models.model_path(&self.database.active_model()?)?;
        let source_path = captured.source_path.clone();
        let wav_path = captured.wav_path.clone();
        let samples = captured.samples;
        let transcript = match tauri::async_runtime::spawn_blocking(move || {
            WhisperTranscriber::transcribe(&model_path, &samples)
        })
        .await
        {
            Ok(Ok(text)) => text,
            Ok(Err(error)) => {
                let _ = self.database.fail(&job_id, "transcription_failed");
                self.set_status(
                    WorkflowState::RecoverableFailure,
                    Some(job_id),
                    "Transcription failed; the audio remains recoverable",
                );
                return Err(error);
            }
            Err(error) => {
                let _ = self.database.fail(&job_id, "transcription_worker_failed");
                return Err(AppError::Transcription(error.to_string()));
            }
        };
        self.database.store_raw_transcript(&job_id, &transcript)?;
        let _ = std::fs::remove_file(&source_path);
        let _ = std::fs::remove_file(&wav_path);

        let cleanup_mode = self.database.cleanup_mode()?;
        let final_text = if cleanup_mode == CleanupMode::Raw {
            transcript.clone()
        } else {
            self.database.transition(&job_id, JobState::Cleaning)?;
            Self::emit(&app, "cleaning", "Cleaning transcript text…", None);
            match self.cleanup.clean(cleanup_mode, &transcript).await {
                Ok(cleaned) => {
                    self.database.store_cleaned_transcript(&job_id, &cleaned)?;
                    cleaned
                }
                Err(_) => {
                    Self::emit(
                        &app,
                        "cleanup_fallback",
                        "Cleanup failed; using the complete local transcript",
                        None,
                    );
                    transcript.clone()
                }
            }
        };

        self.database
            .transition(&job_id, JobState::ValidatingTarget)?;
        self.set_status(
            WorkflowState::Inserting,
            Some(job_id.clone()),
            "Validating the original cursor…",
        );
        Self::emit(&app, "inserting", "Validating the original cursor…", None);
        self.database.transition(&job_id, JobState::Inserting)?;
        match self.platform.insert_text(&target, &final_text) {
            Ok(result) => {
                self.database.store_insertion(
                    &job_id,
                    &serde_json::to_value(&result)
                        .map_err(|error| AppError::Storage(error.to_string()))?,
                )?;
                self.database.transition(&job_id, JobState::Inserted)?;
                self.set_status(
                    WorkflowState::Idle,
                    None,
                    "Text dispatched to the original cursor",
                );
                Self::emit(
                    &app,
                    "inserted",
                    "Text dispatched to the original cursor",
                    Some(1.0),
                );
                Ok(())
            }
            Err(error) => {
                let _ = self.database.fail(&job_id, "insertion_failed");
                self.set_status(
                    WorkflowState::RecoverableFailure,
                    Some(job_id),
                    "Insertion failed; the transcript is safe in history",
                );
                Self::emit(
                    &app,
                    "recoverable_failure",
                    "Insertion failed; the transcript is safe in history",
                    None,
                );
                Err(error)
            }
        }
    }

    pub async fn toggle_from_shortcut(self: Arc<Self>, app: AppHandle) {
        self.log_event("shortcut", "global shortcut received");
        // An active capture must always be stoppable, regardless of what the
        // status mutex claims, so the recording can never get stuck on.
        let capture_active = self.capture.lock().unwrap().is_some();
        let result = if capture_active {
            let result = self.stop_dictation(app.clone()).await;
            *self.last_dictation_finished.lock().unwrap() = Some(std::time::Instant::now());
            result
        } else {
            let workflow = self.status.lock().unwrap().workflow;
            if matches!(
                workflow,
                WorkflowState::Idle | WorkflowState::Capturing | WorkflowState::RecoverableFailure
            ) {
                // Extra taps aimed at an already-finished dictation must not
                // start a new recording; require a short quiet period first.
                let recently_finished = self
                    .last_dictation_finished
                    .lock()
                    .unwrap()
                    .is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(1_500));
                if recently_finished {
                    self.log_event(
                        "shortcut_ignored",
                        "cool-down right after the previous dictation finished",
                    );
                    return;
                }
                self.start_dictation(&app)
            } else {
                // A previous dictation is still transcribing or inserting.
                // Ignore the tap instead of clobbering the workflow state.
                self.log_event(
                    "shortcut_ignored",
                    "the previous dictation is still processing",
                );
                return;
            }
        };
        if let Err(error) = result {
            let message = error.to_string();
            self.log_event("shortcut_error", &message);
            if matches!(error, AppError::Permission(_)) {
                let _ = self.platform.request_permissions().await;
            }
            self.set_status(WorkflowState::Idle, None, &message);
            Self::emit(&app, "error", &message, None);
        } else {
            self.log_event("shortcut_result", "workflow transition accepted");
        }
    }

    #[cfg(feature = "acceptance-harness")]
    pub async fn run_target_probe(&self) {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        match self.platform.snapshot_target() {
            Ok(target) => self.log_event(
                "acceptance_target",
                &format!(
                    "captured pid={} role={}",
                    target.process_id,
                    target.element_role.as_deref().unwrap_or("unknown")
                ),
            ),
            Err(error) => self.log_event("acceptance_target_error", &error.to_string()),
        }
    }

    #[cfg(feature = "acceptance-harness")]
    pub async fn run_packaged_acceptance(self: Arc<Self>, app: AppHandle) {
        let _ = &app;
        self.log_event("acceptance", "waiting for external target focus");
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        #[cfg(target_os = "macos")]
        {
            if let Err(error) = crate::platform::post_right_option_tap_for_acceptance() {
                self.log_event("acceptance_error", &error.to_string());
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            if self.capture.lock().unwrap().is_none() {
                self.log_event("acceptance_error", "Right Option did not start capture");
                return;
            }
            self.log_event("acceptance", "Right Option started capture");
        }
        #[cfg(not(target_os = "macos"))]
        if let Err(error) = self.start_dictation(&app) {
            self.log_event("acceptance_error", &error.to_string());
            return;
        }
        self.log_event("acceptance", "capture window started");
        tokio::time::sleep(std::time::Duration::from_secs(9)).await;
        #[cfg(target_os = "macos")]
        {
            if let Err(error) = crate::platform::post_right_option_tap_for_acceptance() {
                self.log_event("acceptance_error", &error.to_string());
                return;
            }
            self.log_event("acceptance", "Right Option stop tap dispatched");
            for _ in 0..160 {
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                let (workflow, message) = {
                    let status = self.status.lock().unwrap();
                    (status.workflow, status.message.clone())
                };
                if workflow == WorkflowState::Idle {
                    if message != "Text dispatched to the original cursor" {
                        self.log_event("acceptance_error", &message);
                        return;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                    if let Err(error) = crate::platform::save_frontmost_document_for_acceptance() {
                        self.log_event("acceptance_error", &error.to_string());
                        return;
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                    self.log_event("acceptance", "frontmost test document save dispatched");
                    self.log_event("acceptance", "packaged workflow completed");
                    return;
                }
            }
            self.log_event("acceptance_error", "Right Option stop workflow timed out");
        }
        #[cfg(not(target_os = "macos"))]
        match self.stop_dictation(app).await {
            Ok(()) => self.log_event("acceptance", "packaged workflow completed"),
            Err(error) => self.log_event("acceptance_error", &error.to_string()),
        }
    }
}

#[tauri::command]
pub async fn get_app_snapshot(
    runtime: tauri::State<'_, Arc<AppRuntime>>,
) -> Result<AppSnapshot, String> {
    runtime.snapshot().await.map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn request_permissions(runtime: tauri::State<'_, Arc<AppRuntime>>) -> Result<(), String> {
    runtime
        .request_permissions()
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn save_api_key(
    runtime: tauri::State<'_, Arc<AppRuntime>>,
    api_key: String,
) -> Result<(), String> {
    runtime
        .save_api_key(&api_key)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn set_cleanup_mode(
    runtime: tauri::State<'_, Arc<AppRuntime>>,
    mode: String,
) -> Result<(), String> {
    let mode = mode
        .parse::<CleanupMode>()
        .map_err(|error| error.to_string())?;
    runtime
        .set_cleanup_mode(mode)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn set_active_model(
    runtime: tauri::State<'_, Arc<AppRuntime>>,
    model_id: String,
) -> Result<(), String> {
    runtime
        .set_active_model(&model_id)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn download_model(
    app: AppHandle,
    runtime: tauri::State<'_, Arc<AppRuntime>>,
    model_id: String,
) -> Result<(), String> {
    runtime
        .download_model(app, model_id)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn start_dictation(
    app: AppHandle,
    runtime: tauri::State<'_, Arc<AppRuntime>>,
) -> Result<(), String> {
    runtime
        .start_dictation(&app)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn stop_dictation(
    app: AppHandle,
    runtime: tauri::State<'_, Arc<AppRuntime>>,
) -> Result<(), String> {
    runtime
        .stop_dictation(app)
        .await
        .map_err(|error| error.to_string())
}
