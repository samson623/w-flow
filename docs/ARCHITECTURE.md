# VoiceFlow Desktop Architecture

Status: locked build architecture 1.0  
Companion specification: `docs/LOCKED_PRODUCT_SPEC.md`

## 1. Design rule

The Rust core owns truth. React renders snapshots and sends typed intents. Platform implementations expose capabilities; they do not own workflow policy. No TypeScript component calls native accessibility, UI Automation, credential, clipboard, audio, or transcription APIs directly.

## 2. Repository shape

```text
/
  package.json
  package-lock.json
  src/                         shared React/TypeScript UI
  src-tauri/
    Cargo.toml
    src/
      app/                     composition root and Tauri commands/events
      core/                    jobs, state machine, use cases, policy
      audio/                   cpal capture and PCM normalization
      transcription/           engine interface and whisper.cpp adapter
      cleanup/                 provider interface, prompts, validation, costs
      persistence/             encrypted SQLite, migrations, repositories
      privacy/                 retention, redaction, deletion
      platform/
        mod.rs                 capability contracts and shared types
        macos/                 AppKit/ApplicationServices/Security adapters
        windows/               Win32/UIA/Credential Manager adapters
      diagnostics/             structured redacted logs
    migrations/                one ordered schema for both platforms
    native/whisper.cpp/        pinned source/submodule or reproducible vendor input
  tests/
    fixtures/                  synthetic audio, text, provider responses
    contract/                  shared platform capability contract suite
    integration/               DB/workflow/fault-injection tests
    platform/macos/            macOS adapter harnesses
    platform/windows/          Windows adapter harnesses
  docs/
  BUILD_STATUS.md
  TEST_REPORT.md
```

OS modules compile only under their target `cfg`. Shared modules may not import OS implementation modules.

## 3. Capability interfaces

Signatures are illustrative and may gain typed context fields, but responsibilities and boundaries are fixed.

```rust
#[async_trait]
pub trait ShortcutService: Send + Sync {
    async fn replace_bindings(
        &self,
        bindings: Vec<ShortcutBinding>,
        events: ShortcutEventSink,
    ) -> Result<Vec<ShortcutRegistration>, PlatformError>;
    async fn bindings(&self) -> Result<Vec<ShortcutRegistration>, PlatformError>;
}

#[async_trait]
pub trait TargetService: Send + Sync {
    async fn snapshot_focused_target(&self) -> Result<TargetSnapshot, PlatformError>;
    async fn revalidate(&self, target: &TargetSnapshot) -> Result<TargetValidity, PlatformError>;
    async fn restore_focus(&self, target: &TargetSnapshot) -> Result<FocusResult, PlatformError>;
}

#[async_trait]
pub trait TextInteractionService: Send + Sync {
    async fn capture_selection(&self, target: &TargetSnapshot)
        -> Result<Option<SelectionSnapshot>, PlatformError>;
    async fn insert(&self, request: InsertRequest) -> Result<InsertionResult, PlatformError>;
    async fn replace_selection(&self, request: ReplaceRequest)
        -> Result<InsertionResult, PlatformError>;
    async fn undo_once(&self, target: &TargetSnapshot) -> Result<UndoResult, PlatformError>;
}

#[async_trait]
pub trait ClipboardService: Send + Sync {
    async fn begin_transaction(&self, max_bytes: usize)
        -> Result<ClipboardTransaction, PlatformError>;
    async fn write_insertion(&self, tx: &mut ClipboardTransaction, text: &str)
        -> Result<(), PlatformError>;
    async fn restore_if_owned(&self, tx: ClipboardTransaction)
        -> Result<ClipboardRestoreResult, PlatformError>;
}

#[async_trait]
pub trait PermissionService: Send + Sync {
    async fn status(&self, kind: PermissionKind) -> Result<PermissionState, PlatformError>;
    async fn request(&self, kind: PermissionKind) -> Result<PermissionState, PlatformError>;
    async fn open_settings(&self, kind: PermissionKind) -> Result<(), PlatformError>;
}

#[async_trait]
pub trait SecretStore: Send + Sync {
    async fn put(&self, name: &SecretName, value: SecretBytes) -> Result<(), SecretError>;
    async fn get(&self, name: &SecretName) -> Result<Option<SecretBytes>, SecretError>;
    async fn delete(&self, name: &SecretName) -> Result<(), SecretError>;
}

#[async_trait]
pub trait AutostartService: Send + Sync {
    async fn enabled(&self) -> Result<bool, PlatformError>;
    async fn set_enabled(&self, enabled: bool) -> Result<(), PlatformError>;
}

pub trait ShellSurfaceService: Send + Sync {
    fn configure_tray_or_menu(&self, state: ShellState) -> Result<(), PlatformError>;
    fn show_nonactivating_hud(&self, state: HudState) -> Result<(), PlatformError>;
}
```

The platform composition root returns a `PlatformServices` aggregate of these independent capabilities. Secure storage is not hidden inside a general “platform integration” object.

## 4. Shared service interfaces

```rust
#[async_trait]
pub trait AudioCapture: Send + Sync {
    async fn devices(&self) -> Result<Vec<InputDevice>, AudioError>;
    async fn start(&self, config: CaptureConfig, sink: AudioSink)
        -> Result<CaptureSession, AudioError>;
    async fn stop(&self, session: CaptureSession) -> Result<CapturedAudio, AudioError>;
}

#[async_trait]
pub trait TranscriptionEngine: Send + Sync {
    async fn inspect_model(&self, path: &Path) -> Result<ModelInfo, TranscriptionError>;
    async fn transcribe(&self, request: TranscriptionRequest)
        -> Result<RawTranscript, TranscriptionError>;
}

#[async_trait]
pub trait CleanupProvider: Send + Sync {
    async fn validate_configuration(&self) -> Result<ProviderCapabilities, CleanupError>;
    async fn clean(&self, request: CleanupRequest) -> Result<CleanupResult, CleanupError>;
}
```

Audio capture is shared because CPAL already supplies platform backends. Microphone permission remains platform-specific. The `whisper.cpp` adapter is shared; build flags differ by target.

## 5. Job state machine

Persisted states:

```text
Created
  -> Capturing
  -> Captured
  -> Transcribing
  -> Transcribed
  -> Cleaning (optional)
  -> Cleaned (optional)
  -> ValidatingTarget
  -> Inserting
  -> Inserted
```

Terminal alternatives:

```text
Canceled
RecoverableFailure { last_safe_state, code }
AmbiguousInsertion { last_safe_state, code }
Expired
```

Rules:

- State changes and the data required to resume the new state commit in one database transaction.
- A transition has a unique operation ID. Replaying the same operation does not duplicate it.
- `Captured` requires a flushed, checksummed audio artifact.
- `Transcribed` requires non-empty raw text committed in the same transaction.
- Audio is removed only after `Transcribed` commits.
- `Cleaned` never overwrites `raw_text`.
- An ambiguous insertion is never retried automatically.
- Startup recovery converts interrupted transient states to the appropriate resumable state or `RecoverableFailure` after checking artifacts.
- Cleanup can resume; insertion always requires fresh target revalidation.

## 6. Concurrency and threading

- One application-wide job coordinator serializes user workflow intents.
- CPAL callbacks push bounded audio frames into a lock-free or nonblocking channel. They do no allocation-heavy work, disk I/O, database access, network access, or inference.
- A capture writer drains frames to the durable job artifact.
- Inference runs on a dedicated bounded worker, never the UI or audio thread.
- Native UI/accessibility operations that require a main thread or COM apartment are dispatched to the correct executor.
- Windows UI Automation owns a dedicated COM multithreaded apartment unless an API specifically requires STA dispatch.
- Tauri commands return promptly and communicate long-running progress through typed events.
- Cancellation tokens are checked between stages; native calls have timeouts where supported.

## 7. Persistence

The initial schema contains:

- `schema_migrations`
- `jobs`
- `job_artifacts`
- `insertions`
- `settings`
- `dictionary_entries`
- `cleanup_usage`
- `model_registry`

Important fields include a random UUID, timestamps, persisted state, encrypted raw/clean text, target fingerprint, non-content error code, retry count, insertion strategy, verification level, clipboard restore outcome, and retention deadline.

Migrations are forward-only, transactional, identical on both OSes, and tested from every released schema. Startup creates a timestamped database backup before a migration. A failed migration opens recovery mode and never replaces the original.

SQLCipher 4 access is through pinned Rust SQLite bindings and Rust repositories. The database key is applied before any schema read, never appears in a URL or log, and is zeroized after connection bootstrap where ownership permits. Connections set SQLCipher 4 compatibility, foreign keys on, a bounded busy timeout, encrypted WAL journaling, in-memory temporary storage, and secure-delete behavior. Backups remain encrypted. The webview receives only the minimum DTO necessary for the current screen.

## 8. Native adapters

### macOS

- AppKit: application identity/focus, menu bar, non-activating panels, pasteboard.
- ApplicationServices Accessibility (`AXUIElement`): focused element, selected text, writable attribute checks, actions, and bounded messaging timeouts.
- Security framework: Keychain generic-password items.
- CoreGraphics events only for tested paste/undo fallbacks.
- AVFoundation is used to query/request microphone permission; CPAL performs capture.
- Tauri autostart uses the platform launch mechanism selected and tested for the packaged app.

### Windows

- Win32 foreground window/process and integrity APIs.
- COM UI Automation: focus, control patterns, selection, and capability inspection.
- `SendInput`: tested Unicode/paste/undo input synthesis, subject to UIPI.
- Win32 clipboard APIs with full format enumeration, sequence checks, and strict ownership behavior.
- Credential Manager `CRED_TYPE_GENERIC` scoped to the user.
- Windows privacy settings URI for blocked microphone onboarding; CPAL/WASAPI for capture.
- Tauri tray and autostart facilities after packaged verification.

Unsafe Rust is confined to small OS FFI modules. Every unsafe function documents ownership, pointer lifetime, thread/apartment assumptions, and error conversion. Shared core code forbids `unsafe`.

## 9. Tauri security boundary

- Capabilities use explicit allowlists; potentially dangerous plugin commands are denied by default.
- The UI cannot execute arbitrary shell commands, access arbitrary paths, register arbitrary shortcuts, read the clipboard, or call providers directly.
- Tauri commands accept validated typed inputs and delegate to use cases.
- Content Security Policy disallows remote scripts and arbitrary navigation.
- Provider HTTP is Rust-side with an allowlisted provider base URL. Custom provider URLs are post-MVP unless separately reviewed.
- Secrets are never sent to the webview.
- Production developer tools are disabled.

## 10. Model supply chain

- Pin the `whisper.cpp` source revision and record its license and source URL.
- Build the native library during native CI; do not execute downloaded binaries at runtime.
- Generate a signed model manifest during release engineering.
- Model download code accepts only HTTPS, a known identifier, expected length, valid manifest signature, and matching SHA-256.
- Model activation is an atomic rename after validation.
- Third-party notices ship in both installers.

## 11. Cleanup prompts and validation

Prompt templates are versioned assets with golden tests. A request includes a random operation ID but no device/user identifier. Output validation enforces non-empty plain text, size bounds, expected encoding, and mode-specific invariants. The provider adapter records token counts and timing but never prompt or output content in logs.

The MVP OpenAI adapter uses the Responses API with `gpt-5.6-terra`, no reasoning, `store: false`, strict structured output, no tools, no response chaining, and no background mode. Provider behavior is tested through a local fake HTTP server for success, timeout, truncation, malformed output, authentication errors, rate limits, server errors, disconnects, and retry policy. Live-provider tests are opt-in and never part of offline unit tests.

## 12. Test architecture

- Pure state-machine transition tests.
- Property tests for idempotency, retention, and text replacement ranges.
- Contract tests run against fake, macOS, and Windows capability implementations.
- Fault injection after every durable boundary.
- Golden audio transcription corpus and WER calculator.
- Prompt golden tests and semantic regression cases.
- Clipboard format/ownership harnesses.
- Packaged black-box tests in real target applications.
- Network inspection proving no audio egress.

Native adapter tests do not make the product supported by themselves; only the packaged matrix in `TEST_REPORT.md` does.

## 13. Build commands

The repository will expose:

```text
npm ci
npm run dev
npm test
npm run lint
npm run typecheck
npm run test:rust
npm run test:integration
npm run build:mac
npm run package:mac
npm run build:windows
npm run package:windows
```

Platform build/package commands refuse to run on the wrong host for release artifacts. CI uses native macOS arm64 and Windows x64 runners. A Windows cross-compile from macOS is never treated as a release installer.

## 14. Architectural enforcement

CI fails when:

- Shared modules import `platform::macos` or `platform::windows`.
- UI code imports a native integration or secret-bearing module.
- Database migrations differ by target.
- Logs in test fixtures contain transcript, selection, dictionary, key, authorization-header, or clipboard canaries.
- A network test observes audio bytes or audio hashes leaving the process.
- A release build has unpinned Git dependencies or missing third-party notices.
