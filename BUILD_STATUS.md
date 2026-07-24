# Build Status

Last updated: 2026-07-15

## Overall

Status: the shared architecture is intact and the packaged macOS primary dictation path now passes in TextEdit on the reference MacBook. Windows remains incomplete and untested. The product is not complete and neither operating system is claimed as generally supported.

The macOS failures had three independent causes:

1. A legacy Keychain item from an older ad-hoc build could block application initialization in `SecKeychainFindGenericPassword`.
2. CPAL capture inside the packaged Tauri app attenuated the built-in microphone enough that Whisper returned non-speech labels, even though an independent AudioQueue capture was intelligible.
3. ChatGPT/Codex does not always expose an application-level `kAXFocusedUIElementAttribute`. The right Option event fired once, but target capture failed immediately, making the HUD appear to flash off before microphone capture began.

The current macOS adapter uses native AudioQueue capture while the shared preparation, local Whisper transcription, recovery, persistence, and insertion core remains common. Dictation now uses one physical key on macOS: tap the right Option key to start and tap it again to stop. Right Option remains usable in ordinary key chords; only a standalone tap toggles dictation.

A 2026-07-15 field report ("listening but no transcript; a second tap does not stop") was reproduced from the runtime log and had four further independent causes, all corrected the same day:

1. Shortcut toggling keyed off the status mutex instead of the physical capture. A tap during transcription was rejected but reset the workflow status to Idle, which could desynchronize the status from an active capture; once desynchronized, taps routed to "start" forever and the recording could never be stopped. The toggle now stops whenever a capture is physically active, and taps during transcription/insertion are ignored without mutating state.
2. `kAXErrorAttributeUnsupported (-25205)` during insertion was treated as fatal. Targets that do not expose `AXSelectedText` (for example scroll areas captured through the cursor hit-test fallback) aborted after a successful transcription. Unsupported attributes are now treated as absent, and targets that refuse element focus or selected-text insertion fall back to the transactional clipboard paste.
3. Near-silent captures (source peak below 0.02; observed peaks near 0.01 versus about 0.25 for real speech on the same microphone) reached Whisper and surfaced as a confusing "non-speech audio" rejection. Near-silence is now detected at capture stop and reported as a microphone input-device/input-volume problem; the job fails recoverably with `captured_silence`.
4. The HUD labeled every failure "Couldn't start" even when capture had succeeded, and leaked raw backend error prefixes. It now shows "Dictation failed" with a cleaned, actionable reason (including a friendly message for the non-speech rejection).

## Current artifacts

- macOS app: `/Applications/VoiceFlow Desktop.app` (rebuilt, re-signed, and reinstalled 2026-07-15 with the toggle/insertion/silence corrections; relaunched without a Keychain prompt and with both permissions granted)
- Build output: `src-tauri/target/aarch64-apple-darwin/release/bundle/macos/VoiceFlow Desktop.app`
- macOS installer: `src-tauri/target/aarch64-apple-darwin/release/bundle/dmg/VoiceFlow Desktop_0.1.0_aarch64.dmg`
- Installer SHA-256: `e20852fd11277c00b7f2a7fa012a29df8034006ac954c50ffa502eff7d05efd4` (7,935,750 bytes); supersedes `5a419915…` from the previous build
- Signing: local ad-hoc development signature with stable development designated requirement `identifier "com.darrenmoore.voiceflowdesktop"`; not Developer ID signed, notarized, or stapled.
- Windows installer: not built; native Windows work and testing remain required.

The previous v1-v6 database keys and database files were preserved. The current development database is `voiceflow-v7.db` with `database-key-v7`, created by the exact final installed binary so its ad-hoc code hash is trusted. Replacing that binary with another ad-hoc build can invalidate access again; release builds require stable Developer ID signing.

## Implementation status

| Area | Shared/macOS status | Windows status | Verification |
|---|---|---|---|
| Architecture | One Tauri/React/Rust codebase; OS behavior behind `PlatformIntegration` | Same shared core intended | Source and macOS build pass |
| Workflow/recovery | Durable state machine; raw audio/transcripts retained on recoverable failures | Shared core available | Unit tests and packaged macOS path pass |
| Secure persistence | SQLCipher; macOS Keychain v7 exact-build bootstrap | Credential backend selected | macOS pass; Windows not run |
| Audio capture | Native 48 kHz mono AudioQueue adapter on macOS; shared processing | CPAL/WASAPI path retained | Packaged MacBook microphone pass |
| Audio preparation | 80 Hz high-pass, band-limited resampling, bounded normalization, diagnostics | Shared | Unit and live packaged evidence pass |
| Local transcription | `whisper.cpp`, local model, no audio upload; non-speech labels rejected | CPU path configured | Packaged macOS pass; Windows not run |
| Shortcut | Standalone right Option tap | `Control+Shift+Space` declared | Packaged macOS start and stop callbacks pass |
| Dictation HUD | Small bottom-center waveform/status window; non-focusable and click-through; settings remain hidden | Shared frontend path, native behavior untested | TextEdit remained frontmost during packaged HUD run |
| Permissions | Native microphone and Accessibility onboarding | Adapter incomplete | macOS granted and logged |
| Text insertion | System-wide focused target with cursor hit-test/frontmost-app fallbacks, native insertion, transactional clipboard fallback | UI Automation insertion incomplete | Real TextEdit cursor insertion pass; ChatGPT target capture pass |
| Installer | Development `.app` and `.dmg` | NSIS configuration only | macOS construction/signature pass |

## Automated and packaged evidence

- Rust tests: 18 passed, 3 opt-in hardware/fixture tests ignored.
- TypeScript typecheck, Vite build, ESLint, and strict Clippy (normal and acceptance-harness feature): pass.
- The 2026-07-15 stuck-recording field report was diagnosed from `runtime.log`: taps during transcription logged `workflow error: the previous dictation is still processing` and reset status; one post-capture run failed with `kAXErrorAttributeUnsupported (-25205)`; several captures recorded source peaks near 0.01 (near-silence) and were rejected as non-speech. After the corrections, the full test/lint suite passed and the reinstalled build started cleanly.
- The physical-key symptom was reproduced in the runtime log: each tap produced exactly one shortcut event, then the old target lookup returned `no focused editable element was found` before capture. This was not a key debounce or double-toggle failure.
- Packaged ChatGPT/Codex target probe: while `com.openai.codex` remained frontmost, the corrected adapter captured PID 36524 and role `AXScrollArea` through the cursor hit-test fallback instead of aborting. This probe did not mutate or claim insertion into ChatGPT.
- Packaged one-key runs: a right Option tap started capture and a second right Option tap stopped it. Both events reached the packaged shortcut workflow. A separate one-key run produced the durable TextEdit result `One key. Voice flow works with one key.`
- Latest post-correction packaged run remained active for 9.32 seconds between the two right Option taps, recorded zero dropped blocks, and produced the durable TextEdit result `with one key. Voice flow works with one key.` at `.test-artifacts/VOICEFLOW_FOCUSED_TARGET_V2_OUTPUT.txt`.
- Exact final normal installed-build run (acceptance feature absent): one posted right Option tap started capture, capture remained active for 6.18 seconds with zero dropped blocks, the second tap stopped it, and the real TextEdit cursor received `Voice flow normal act works with one key.` at `.test-artifacts/VOICEFLOW_NORMAL_INSTALLED_V7_OUTPUT.txt`. The `act`/`app` substitution is a recognition-quality limitation, not a shortcut, capture, or insertion failure.
- Packaged HUD/target run: the settings window stayed hidden, TextEdit remained the frontmost application while the HUD was displayed, and the exact durable insertion was `Voice flow works with one key.` at `.test-artifacts/VOICEFLOW_HUD_TARGET_OUTPUT.txt`.
- That run locally transcribed and inserted `Voice flow works.` into a real TextEdit document; the test-only save step made the exact inserted value durable at `.test-artifacts/VOICEFLOW_PACKAGED_SHORTCUT_OUTPUT_4.txt`.
- A separate packaged run inserted the longer sentence `Voice flow captures clear audio and inserts text at the cursor.` exactly.
- The normal build excludes the acceptance harness.
- The final normal `/Applications` binary was launched and restarted without a Keychain prompt. On both starts it reported both permissions granted, kept TextEdit frontmost, and exposed zero visible settings windows while idle. That exact normal binary also passed the end-to-end one-key TextEdit workflow above.

See `TEST_REPORT.md` for limitations and the separate Windows section.

## Remaining release blockers

- The rest of the macOS application matrix (Notes, browsers, Word, VS Code, Mail, Slack, secure fields, clipboard fallback, replacement, crash/fault cases, privacy capture, and WER corpus) is not complete.
- The current artifact is development-only. Developer ID signing, notarization, stapling, and a release-safe Keychain ACL require publisher credentials.
- The desktop Computer Use helper crashes on macOS 15.1.1 because its bundled Swift runtime expects `_swift_task_addPriorityEscalationHandler`; packaged verification therefore used the build-gated in-app acceptance harness and durable TextEdit output.
- Windows UI Automation/insertion, Windows permission behavior, Credential Manager verification, packaging, signing, and native application-matrix testing are incomplete. No Windows support claim is permitted.
- User-configurable shortcut selection, selected-text workflow, undo, complete retention controls, model resume/cancel, and signed model manifest remain incomplete.

## Next gate

1. Run the remaining macOS real-application and failure matrix, including a human-voice WER sample.
2. Produce a Developer ID signed/notarized macOS beta once credentials exist.
3. Complete the Windows adapter on Windows without changing the shared workflow core, build NSIS, and run the full primary workflow/application matrix there.
