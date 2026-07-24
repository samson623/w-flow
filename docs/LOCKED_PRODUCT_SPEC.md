# VoiceFlow Desktop — Locked Product Specification

Status: build baseline 1.0  
Locked: 2026-07-14  
Authority: this document resolves ambiguities in the cross-platform PRD amendment. A behavior changes only through a recorded product decision and corresponding test update.

## 1. Product promise

On each supported operating system, a user can place the caret in another application, press the dictation shortcut, speak, press the shortcut again, and receive locally transcribed text at the original caret without manually copying or pasting.

The product is not considered supported on an operating system until its packaged installer passes the primary workflow and the application matrix in `TEST_REPORT.md` on that operating system.

## 2. Supported releases

### macOS

- Apple Silicon (`arm64`) only.
- macOS 13 Ventura or newer.
- Direct-download `.app` in a `.dmg`.
- Development and product validation happen on macOS first.
- Intel and Mac App Store distribution are not part of the first release.

### Windows

- Windows 11 24H2 or newer on x86-64.
- Per-user 64-bit NSIS `.exe` installer for the first release. MSI is a later distribution option, not the release blocker.
- The installer must include or bootstrap every non-system runtime it needs. Windows 11 supplies WebView2, but installer handling must still fail clearly if it is unavailable.
- ARM64 Windows and Windows 10 are not part of the first release.

“Supported” means tested, not merely buildable. Exact OS builds and hardware appear in `TEST_REPORT.md`.

## 3. Fixed technology choices

- One repository.
- Tauri 2 desktop shell.
- React, TypeScript, and Vite for shared presentation.
- Rust for the workflow, persistence, audio, transcription orchestration, integrations, and security boundary.
- SQLCipher 4 through Rust SQLite bindings, with one schema shared across both platforms. The complete database is encrypted at rest with an application database key held by the operating-system secret store.
- `cpal` for shared microphone capture, using CoreAudio on macOS and WASAPI on Windows.
- A pinned `whisper.cpp` release, integrated as a native library behind a Rust transcription interface.
- Apple Metal enabled for the macOS build with CPU fallback.
- Windows CPU inference is the required baseline. A Vulkan build may be enabled only after it passes the packaged Windows suite on the release hardware; acceleration failure must fall back to CPU.
- Built-in transcription models:
  - Recommended/default: `small.en`, approximately 466 MiB.
  - Fast/low-resource: `base.en`, approximately 142 MiB.
- English dictation is the first-release language. Multilingual models and language selection are post-MVP.
- Model files are downloaded after installation and are never committed to Git.

Dependencies are pinned in lockfiles. Native dependencies are built on native CI runners and are contained in the final package; end users install no development tools.

## 4. Product surfaces

- Menu-bar item on macOS and system-tray item on Windows.
- Shared settings window.
- Non-activating dictation status HUD near the active display edge. It must not steal target focus.
- Command palette.
- History and recovery screen.
- First-run onboarding for privacy, model download, microphone access, accessibility requirements, and shortcut conflicts.

Closing the settings window does not quit the application. Quit is an explicit menu/tray action. The application is single-instance.

## 5. Dictation interaction

### Default shortcuts

| Action | macOS | Windows |
|---|---|---|
| Start/stop dictation | `Option+Space` | `Ctrl+Shift+Space` |
| Edit selected text | `Option+E` | `Ctrl+Shift+E` |
| Command palette | `Option+V` | `Ctrl+Shift+V` |
| Undo last insertion | `Option+Z` | `Ctrl+Shift+Z` |

Shortcuts are configurable. Registration is atomic: a new binding replaces the old one only after successful registration. Conflicts produce an onboarding/settings error and do not silently disable the action.

### Dictation lifecycle

1. With no active job, pressing the dictation shortcut snapshots the frontmost application, window, focused element, caret/selection capabilities, and a target fingerprint.
2. A durable job row is created before microphone capture begins.
3. Recording starts in toggle mode. The HUD shows recording state, elapsed time, input level, and Stop/Cancel controls without taking focus.
4. Pressing the same shortcut stops recording. The hard limit is 10 minutes; reaching it automatically stops and continues processing.
5. Audio is normalized in-process to 16 kHz mono PCM and transcribed entirely on-device.
6. Raw transcript text is committed before any optional cleanup call.
7. If cleanup is enabled and available, only transcript text and the selected cleanup instructions are sent to the configured provider. Audio is never sent.
8. The original target is revalidated and focused. If its identity or selection safety check fails, insertion is skipped and the transcript remains recoverable.
9. Text is inserted using the safest supported strategy. A result record includes strategy, dispatch outcome, verification level, focus result, and clipboard result.
10. The HUD reports success or a recovery action. A failure never discards the raw transcript.

Only one capture/processing job is active in MVP. A dictation shortcut pressed while a stopped job is still processing displays “Finishing previous dictation” and does not start another capture.

Cancel during recording marks the job canceled and deletes its audio. After recording stops, Cancel stops cleanup/insertion but retains any recoverable audio or transcript.

The target is fixed at recording start. Changing applications while processing does not redirect insertion.

The default microphone follows the operating-system default at the start of each recording. A user may pin a specific input device. If a pinned device is absent, capture does not silently switch microphones; the HUD identifies the missing device and offers the system default. Device removal, stream failure, and buffer overrun stop safely and retain any recoverable capture. MVP has no silence-based automatic stop and no always-listening mode.

## 6. Target and insertion safety

### Target snapshot

A snapshot contains an opaque OS handle plus non-secret metadata: process ID, bundle identifier or executable identity, window identity when available, focused-element identity/capabilities, selection text hash when applicable, and capture time. Raw selected text is stored only in the encrypted job record and is never logged.

Secure/password fields are never read, cleaned, stored as selected text, or programmatically modified. Unsupported and elevated targets fail closed with a recoverable transcript.

### Strategy order

macOS:

1. Accessibility focused-element selected-text/range replacement when the attribute is writable.
2. Accessibility value operation only when it can preserve all existing content and the exact caret/selection.
3. Transactional clipboard plus synthetic `Command+V`.

Windows:

1. UI Automation to identify/focus the target, inspect selection, and use a safe writable control pattern where one exists.
2. Unicode keyboard input for compatible plain-text controls and short text.
3. Transactional clipboard plus `Ctrl+V` using input synthesis.

Windows UI Automation TextPattern is treated as read-only. The application must never rewrite an entire control through ValuePattern unless it has the complete current value, exact replacement range, a concurrency check, and a tested rollback path.

### Clipboard transaction

- Enumerate and snapshot every clipboard/pasteboard item and format before modification, up to 32 MiB total.
- If a complete snapshot cannot be made, automatic clipboard fallback is not used; the transcript is preserved for recovery.
- Write a private transaction marker with the insertion text and record the macOS change count or Windows clipboard sequence number.
- Dispatch paste only after target revalidation and focus restoration.
- Restore the original clipboard only if the clipboard still contains this application’s transaction marker and the sequence/change count shows no intervening user or application write.
- If another party changed the clipboard, do not overwrite it; record `not_restored_external_change`.
- Clipboard contents are held in memory only and never logged or stored in SQLite.

An insertion result distinguishes `verified`, `dispatched_unverified`, `rejected`, and `unknown`. The UI does not describe `dispatched_unverified` as verified success.

## 7. Selected-text editing

The edit shortcut captures the current selection and target before opening the command palette. Empty selections are rejected with a clear message.

Before replacement, the application re-reads the selection when possible and compares its hash with the captured selection. A mismatch aborts replacement. When native selection capture is unavailable, a transactional Copy fallback may be used under the same complete-snapshot clipboard rules.

The original and edited text are both durable. Cleanup failure leaves the original selected text and any generated text in history; it never deletes or replaces the target selection.

## 8. Cleanup modes and cloud boundary

Modes are shared across platforms:

- `Raw`: no network request; insert the local transcript.
- `Polish` (default only after a provider is explicitly enabled): fix punctuation, capitalization, obvious disfluencies, and false starts while preserving meaning and tone.
- `Concise`: apply Polish, remove repetition, and shorten without removing factual content.
- `Professional`: apply Polish and adjust tone for professional written communication without inventing facts.
- `Custom`: a user-maintained instruction template.

The shipped default is `Raw`. Cloud cleanup is opt-in.

The first provider adapter is OpenAI through a provider-neutral `CleanupProvider` interface. It uses `POST /v1/responses` with model `gpt-5.6-terra`, `reasoning.effort: "none"`, `store: false`, no tools, no background mode, and a strict JSON Schema response containing only `cleaned_text`. The maximum output is 4,096 tokens. The provider/model is not user-selectable in MVP; changing it later does not change the workflow core. Provider keys live only in Keychain or Windows Credential Manager.

Cleanup request rules:

- Never include audio, target document contents, clipboard contents, application window titles, or unrelated context.
- Send only the raw transcript or captured selection, selected mode prompt, locale, and applicable dictionary terms.
- Do not set `previous_response_id`, do not create a stable end-user identifier, and do not request provider-hosted tools.
- Ten-second request timeout.
- One retry only for transient connection/server failures; no retry for authentication, policy, or invalid-request failures.
- Any failure falls back to raw text for dictation. Selected-text editing does not replace the selection unless a valid result exists.
- The UI discloses when text may leave the device and identifies the provider.
- Cost displays are estimates, not billing records. A versioned price table is refreshed as a release task and carries an “as of” date; actual provider usage is recorded when returned, without prompt content.

Cleanup output must be plain text, must not add facts, and must not surround the result with commentary or Markdown fences. Empty or structurally invalid output is rejected.

## 9. Personal dictionary

- Shared encrypted SQLite table.
- Terms have canonical spelling and optional spoken aliases.
- Terms are supplied to local transcription as prompt context within engine limits and to cleanup as protected spellings.
- Dictionary changes never alter historical transcripts retroactively.
- Import/export uses UTF-8 JSON with schema versioning and explicit user action.

## 10. Model management

- First run offers `small.en` as Recommended and `base.en` as Fast.
- Download supports progress, cancel, resume, retry, and insufficient-disk errors.
- Release metadata contains URL, exact byte size, SHA-256, engine compatibility, language, and model identifier.
- The release manifest is signed. Both signature and SHA-256 must pass before atomic installation.
- Partial files use a `.partial` suffix and are never loaded.
- Corrupt or incompatible models are quarantined, never silently accepted.
- Users may import a model file offline, but it must match a known manifest entry.
- Keep the active model and at most one previous compatible model. Deletion is explicit or part of storage cleanup.
- No model download begins before the user sees its size and confirms it.

## 11. Privacy, storage, and retention

### Network policy

Network access is limited to:

- User-confirmed model downloads.
- User-enabled transcript cleanup.
- Explicit update checks after the updater is implemented.

There is no analytics, advertising identifier, remote audio processing, or automatic crash upload in MVP.

### Durable records

The encrypted database stores job state, raw transcript, cleaned transcript, insertion result, settings, dictionary entries, and history metadata. It does not store API keys or clipboard contents.

OS-resolved application data contains `data/voiceflow.db`, `models/`, `recovery/`, and `logs/`. On macOS this resolves under the user’s Application Support directory; on Windows it resolves under the user’s roaming AppData directory. Temporary files never use a source-tree or current-working-directory path.

The database encryption key is a random 256-bit value generated on first launch and stored as:

- macOS: a generic-password Keychain item scoped to the application service and account.
- Windows: a generic credential in Windows Credential Manager scoped to the current user.

Loss of the encryption key is surfaced as an inaccessible-database recovery condition. The app must not overwrite the database automatically.

### Retention defaults

- Transcript history: enabled, 30 days.
- User-selectable history retention: Off, 1 day, 7 days, 30 days, 90 days, Forever.
- Audio: deleted immediately after a raw transcript is durably committed.
- Audio with no completed transcript: retained for recovery for at most 24 hours, then securely removed on a best-effort basis.
- Canceled recordings: deleted immediately.
- Diagnostics: seven rolling files, maximum 5 MiB each, retained at most 7 days.

“History Off” still keeps an in-progress job until insertion or recovery is resolved; it deletes transcript content after successful insertion and a short crash-safe commit window.

Users can delete one record, clear all history, delete failed audio, delete models, and export selected transcript records. Destructive actions require confirmation and record no content in logs.

### Logging

Allowed: timestamps, random job IDs, state transitions, durations, byte counts, model/provider identifiers, platform error codes, insertion strategy, and redacted target application identifier.

Forbidden: audio samples, transcript/selection text, dictionary terms, prompts, API keys, clipboard data, full file paths containing user names, window titles, document names, and HTTP authorization headers.

## 12. Permissions

### macOS

- Microphone: request in context before first recording, with the required usage description and audio-input entitlement.
- Accessibility: explain first, then use the system trust prompt and provide a button to the relevant System Settings pane.
- Automation: do not request unless a later feature uses Apple Events and has a documented need.
- Input Monitoring: do not request unless testing proves a required shortcut/insertion path cannot work without it.
- Recheck permissions at launch, before protected operations, and after returning from System Settings.

### Windows

- Explain and detect microphone privacy status; provide a link to Windows microphone privacy settings when blocked.
- UI Automation does not receive a macOS-style blanket permission prompt.
- Detect target integrity level. A normal process does not attempt to inject into an elevated process; preserve the transcript and explain the limitation.
- The application never requests administrator privileges for normal use.

Permission denial, later revocation, and restricted targets are first-class test cases.

## 13. Undo behavior

Undo Last Insertion is available only while the recorded last target still matches the frontmost target and no newer VoiceFlow insertion occurred. It focuses that target and sends one native application Undo command. It does not edit history or claim that arbitrary target-side changes can be reconstructed. When safety checks fail, it performs no action and explains why.

## 14. Performance and quality gates

Measured on each release’s documented reference Mac and Windows machine using the packaged application:

- Recording-start feedback: within 150 ms of shortcut event at p95.
- Recording-stop feedback: within 150 ms at p95.
- For a 10-second quiet-room utterance with the recommended model: stop-to-insertion p50 no more than 4 seconds and p95 no more than 8 seconds with cleanup disabled.
- UI remains responsive during transcription; audio callbacks perform no disk, database, network, or model work.
- Fifty fixed English dictation phrases recorded on each reference machine: normalized word error rate no more than 12% in a quiet near-field setup.
- Dictionary test terms: at least 95% canonical spelling across the fixed dictionary corpus.
- Cleanup semantic test corpus: no invented names, numbers, dates, commitments, URLs, or factual claims in 100 required cases.
- Crash recovery: every forced termination point after capture stop recovers the latest durable audio or transcript in 100% of the fault-injection suite.

Performance misses are failures or explicitly documented release blockers; thresholds are not silently relaxed after measurement.

## 15. Error behavior

Errors are categorized as permission, shortcut conflict, audio device, model, transcription, cleanup, target changed, focus, insertion, clipboard, storage, secure store, packaging, or internal invariant.

Every user-visible error includes:

- What failed.
- Whether audio/raw/cleaned text is safe.
- The next safe action.
- A stable diagnostic code that contains no private content.

Retries are idempotent. An insertion retry requires target revalidation and explicit user action; the application never blindly reinserts after an ambiguous dispatch.

## 16. Packaging and release

### macOS release artifact

- Native Apple Silicon `.app` and `.dmg` built on macOS.
- Hardened Runtime, microphone entitlement, Developer ID signing, notarization, and stapling required for beta distribution.
- Unsigned local artifacts are development-only and are labeled as such.

### Windows release artifact

- x64 NSIS `.exe` built on Windows.
- Per-user install, clean uninstall, Start Menu entry, optional startup registration controlled by the user.
- Authenticode signing required for beta distribution; unsigned local artifacts are development-only and labeled.

The app identity is `VoiceFlow Desktop`; development bundle identifier is `com.darrenmoore.voiceflowdesktop`. Before the first signed external build, naming clearance and final publisher identity must be recorded. Changing the bundle identity after permission onboarding begins invalidates permission and secure-store assumptions, so it requires a migration plan.

Automatic updates are not an MVP release requirement. Update architecture must be signed and fail closed when added.

## 17. Required test applications

macOS: TextEdit, Notes, Safari, Chrome, ChatGPT, Gmail, Microsoft Word, Visual Studio Code, Apple Mail, Slack.

Windows: Notepad, Chrome, Edge, ChatGPT, Gmail, Microsoft Word, Visual Studio Code, Outlook, Slack.

Each application must exercise dictation, caret insertion, selected-text capture/replacement, multiline and Unicode text, clipboard restoration, fallback identification, undo, and a failure/recovery case. Unsupported secure fields are expected to fail closed.

## 18. Definition of done

The product is complete only when all of the following are true:

- Shared workflow, schema, prompts, settings, history, dictionary, privacy, and error model are implemented once.
- OS code is behind the interfaces in `ARCHITECTURE.md`.
- Local audio capture and transcription pass on both packaged applications.
- No recorded audio is sent over the network in packet inspection tests.
- Primary dictation passes in every required application or a limitation is accepted explicitly as a product-scope change.
- Raw offline fallback, cleanup, selected-text editing, recovery, secure credentials, and clipboard protection pass.
- macOS `.app`/`.dmg` and Windows x64 installer are built natively, installed fresh, launched, upgraded, and uninstalled.
- `BUILD_STATUS.md` contains no false support claims.
- Both OS sections of `TEST_REPORT.md` identify hardware, OS build, package hash, results, fallbacks, and every unverified item.
- There are no open severity-1 or severity-2 defects in the primary workflow.

## 19. Explicit non-goals for the first release

- Linux, mobile, Intel macOS, and Windows ARM64.
- Streaming partial text into the target while speaking.
- Multiple concurrent recordings or transcription jobs.
- System-audio recording, meeting transcription, diarization, or speaker identification.
- Always-listening wake words.
- Cloud audio transcription.
- Team accounts, cross-device sync, browser extensions, or remote history storage.
- Guaranteed operation in password fields, secure desktops, elevated Windows applications, games with anti-cheat, virtual machines, remote desktops, or applications that intentionally block accessibility/input injection.
- Mac App Store or Microsoft Store distribution.
