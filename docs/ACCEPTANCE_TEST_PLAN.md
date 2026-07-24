# Acceptance Test Plan

Status: locked pre-build test specification 1.0

## 1. Evidence rule

A test result requires: date, tester, hardware, exact OS build, application version, package SHA-256, clean-install/upgrade state, target application version, steps, expected result, actual result, insertion strategy, clipboard outcome, logs/artifact IDs, and Pass/Fail/Blocked/Not Run.

Compilation, unit tests, adapter harnesses, and development-mode runs are evidence of implementation quality, not evidence that the packaged product is supported.

## 2. Severity

- S1: data loss, credential exposure, audio leaves device, destructive insertion, or installer makes the system/app unusable.
- S2: primary dictation fails in a required application, transcript is unrecoverable, permissions cannot be completed, or repeatable clipboard corruption.
- S3: non-primary feature failure with a safe workaround.
- S4: cosmetic or documentation issue.

No S1/S2 defect may remain open at release.

## 3. Test phases

### A. Shared automated gates

- State transition legality and idempotency.
- Crash/fault injection after each persisted state.
- Migration from every released schema.
- Encryption key creation/read/delete and inaccessible-key recovery.
- Retention policies and secure-content log canaries.
- Audio format conversion, device disconnect, overrun, silence, and ten-minute stop.
- Golden transcription corpus and WER calculation.
- Cleanup prompt/output validation, timeouts, retry, raw fallback, and usage estimates.
- Target fingerprint and selected-text concurrency checks.
- Clipboard transaction ownership and external-change behavior.
- Model manifest signature, checksum, resume, cancel, corruption, and insufficient storage.

### B. Platform adapter gates

- Shortcut registration, conflict, reconfiguration, wake/sleep, login/startup, and restart.
- Permission not-determined, granted, denied, revoked, settings return, and packaged identity persistence.
- Focus snapshot/restore and destroyed/changed targets.
- Native insertion, keyboard strategy, clipboard strategy, unsupported fields, and protected/elevated targets.
- Keychain or Credential Manager persistence across relaunch, update, and uninstall policy.

### C. Packaged acceptance

- Fresh install from the actual installer.
- First-run onboarding and model download.
- Primary workflow across the required application matrix.
- Offline workflow after model installation.
- Cloud cleanup opt-in and disclosure.
- Crash recovery.
- Launch at login/startup.
- Upgrade preserving settings/history/credentials/permissions where the OS permits.
- Uninstall behavior and documented retained user data.

## 4. Primary workflow cases per target application

Run every case below unless the application has no corresponding editable surface. A missing surface is `N/A` with justification, not Pass.

1. Empty plain-text field, short dictation.
2. Caret in the middle of existing text.
3. Start and end of existing text.
4. Two-paragraph multiline dictation.
5. Unicode: accented text, curly apostrophe, em dash, and emoji.
6. Thirty-second dictation.
7. Dictionary names and spoken aliases.
8. Raw/offline insertion.
9. Cleanup success.
10. Cleanup timeout with raw fallback.
11. Selected-text capture and Polish replacement.
12. Selection changed before replacement; replacement must abort.
13. Target application changed while processing; insertion must return to the original target or safely recover.
14. Target closed while processing; transcript must remain recoverable.
15. Clipboard containing plain text before fallback.
16. Clipboard containing rich text/image/files before fallback.
17. External clipboard change during insertion; app must not overwrite it.
18. Undo last insertion when target matches.
19. Undo rejected when target does not match.
20. Password/secure field refusal.

## 5. macOS-specific cases

- Apple Silicon packaged `.app` launched from the installed `/Applications` location.
- Gatekeeper behavior, signing, notarization, and stapling recorded.
- Microphone usage string and audio-input entitlement verified.
- Accessibility onboarding from not trusted through trusted.
- Permission persistence after relaunch and update; revoked permission handled.
- No Automation or Input Monitoring request during the primary workflow unless the approved architecture changes.
- AX native selected-text insertion and fallback are separately observed.
- Pasteboard multi-item/multi-format restoration and change-count protection.
- Menu bar, non-activating HUD, wake from sleep, fast user switching, and Launch at Login.
- Required apps: TextEdit, Notes, Safari, Chrome, ChatGPT, Gmail, Word, VS Code, Apple Mail, Slack.

## 6. Windows-specific cases

- Clean Windows 11 24H2+ x64 machine with packaged NSIS install.
- SmartScreen/signing status recorded.
- Standard-user install; app never requests elevation.
- Microphone privacy allowed, denied, revoked, and global privacy disabled where available.
- UIA selection with TextPattern and safe writable-pattern cases.
- Unicode `SendInput` path and clipboard paste path separately observed.
- Normal target and elevated target; elevated target must fail safely.
- Clipboard multi-format restoration and sequence-number protection.
- Tray, non-activating HUD, lock/unlock, sleep/wake, multi-monitor/DPI, and Launch at Startup.
- Required apps: Notepad, Chrome, Edge, ChatGPT, Gmail, Word, VS Code, Outlook, Slack.

## 7. Privacy and security cases

- Packet capture during recording/transcription with cleanup disabled: no process network traffic other than explicitly initiated model/update checks.
- Packet capture with cleanup enabled: transcript request may leave; no audio payload, audio artifact, or audio-derived binary body leaves.
- Canary transcript, selection, dictionary, clipboard, API key, file name, and window title absent from logs and crash output.
- React/webview cannot retrieve secrets or arbitrary clipboard data.
- Invalid/malicious cleanup output cannot execute HTML/script or escape the text boundary.
- Tampered model, manifest, update, and installer signatures fail closed.
- Database file does not reveal transcript canaries using plain byte/string inspection.

## 8. Performance corpus

- Fifty fixed phrases with frozen reference recordings created on each release machine.
- Quiet near-field setup documented, including microphone and approximate distance.
- Report normalized WER, dictionary accuracy, capture-feedback p95, stop-to-insertion p50/p95, peak memory, model load time, and package/model sizes.
- Run on AC and battery on macOS; run on representative integrated and discrete/no-discrete GPU Windows hardware if acceleration is enabled.

## 9. Failure and recovery matrix

Force termination or injected failure:

- After job creation, before first audio frame.
- During capture.
- After audio flush, before `Captured` commit.
- After `Captured`, during transcription.
- After raw text generation, before `Transcribed` commit.
- After `Transcribed`, during cleanup.
- After `Cleaned`, during target validation.
- Before input dispatch.
- Immediately after input dispatch but before result commit.
- During clipboard restoration.
- During retention cleanup.
- During database migration.

Expected recovery is specified by the persisted last-safe state. The post-dispatch case must be marked ambiguous and must never automatically reinsert.

## 10. Exit gates by stage

### Shared foundation exit

- Interfaces compile with fake, macOS skeleton, and Windows skeleton adapters.
- State-machine, repository, retention, privacy-log, model-manifest, and fault-injection tests pass.
- No OS implementation is imported by shared core/UI.

### macOS exit

- Signed/notarized status is recorded, even if early test artifacts are unsigned.
- The minimum claimed macOS release and the current release are tested; every additional major release named as supported receives at least the complete primary workflow, permission, recovery, and installer smoke suite.
- Packaged macOS primary matrix passes.
- Performance, WER, privacy, recovery, onboarding, Keychain, and clipboard tests pass.
- macOS section in `TEST_REPORT.md` contains no unexplained Not Run result.

### Windows exit

- Windows 11 24H2 and the current generally available Windows 11 release are tested if they differ.
- Packaged Windows primary matrix passes on Windows hardware.
- Performance, WER, privacy, recovery, onboarding, Credential Manager, elevated-target, and clipboard tests pass.
- Windows section in `TEST_REPORT.md` contains no unexplained Not Run result.

### Product exit

- Both platform exits pass.
- Cross-platform settings/schema/prompt/history parity passes.
- No open S1/S2 defect.
- Every limitation is documented and approved; no support statement exceeds test evidence.
