# Test Report

Last updated: 2026-07-15  
Application version: 0.1.0  
Status: packaged macOS TextEdit primary workflow passes on the reference MacBook; broader macOS release testing and all Windows testing remain incomplete.

Compilation alone is not counted as platform support. Required cases are defined in `docs/ACCEPTANCE_TEST_PLAN.md`.

## Shared automated tests

| Suite | Result | Evidence/limitations |
|---|---|---|
| Workflow/persistence/recovery | Pass | Durable primary path, interrupted-job recovery, raw and cleaned transcript retention |
| Audio preparation | Pass | High-pass, band-limited resampling, normalization, clipping, duration, and alias tests |
| Local transcription safety | Pass | Fixture inference plus rejection of inaudible, muffled, beeping, `[BLANK_AUDIO]`, and `[SIDE CONVERSATION]` outputs |
| Model integrity | Partial pass | Exact embedded sizes/hashes and quarantine; signed manifest/resume/cancel incomplete |
| Clipboard preservation | Pass in isolated pasteboard | Multiple items and formats round-trip; target-app fallback matrix incomplete |
| Frontend | Pass | TypeScript, Vite production build, ESLint |
| Rust | Pass | 18 tests passed, 3 hardware/fixture tests ignored; Clippy `-D warnings` passes with and without the acceptance feature |

## macOS

### Environment and package

| Field | Value |
|---|---|
| Support status | Development primary workflow pass; general support not yet claimed |
| Hardware | MacBook Air, Apple M2, 8 GB |
| OS | macOS 15.1.1, build 24B91 |
| App | `/Applications/VoiceFlow Desktop.app` |
| Installer | `VoiceFlow Desktop_0.1.0_aarch64.dmg` |
| Installer SHA-256/size | `e20852fd11277c00b7f2a7fa012a29df8034006ac954c50ffa502eff7d05efd4` / 7,935,750 bytes (2026-07-15 rebuild with toggle/insertion/silence corrections) |
| Signing | Ad-hoc development signature with stable designated requirement; deep verification passes |
| Notarization | Not attempted; credentials unavailable |
| Permissions | Microphone and Accessibility granted |
| Test date | 2026-07-15 |

### Root-cause and correction evidence

| Item | Result |
|---|---|
| Startup hang | Reproduced in Security.framework while reading a legacy Keychain item from an older ad-hoc build |
| Keychain correction | Old data/keys preserved; current dev database/key moved to v7 and created by the exact final installed app; same-binary relaunch is tested without the unavailable password |
| CPAL isolation | Packaged CPAL capture produced source RMS near `0.0027` and non-speech output |
| Independent recorder | Native AudioQueue capture of the same speaker fixture produced source RMS near `0.0135` and correct local transcription |
| Adapter correction | macOS capture replaced with native AudioQueue behind the existing shared recording interface; Windows/shared core were not forked |
| Shortcut collision/usability | ChatGPT-contested `Option+Space` and the three-key replacement were removed; standalone right Option tap is now the macOS trigger |
| Immediate HUD shutoff | Reproduced as one shortcut event followed by target-capture failure, not a double key event; the app aborted before microphone start |
| Target correction | Focus lookup now checks the system-wide focused application/element and falls back to an AX cursor-position hit test plus the frontmost app before the application-level retry |
| ChatGPT/Codex probe | With `com.openai.codex` still frontmost, the packaged adapter captured PID 36524 / `AXScrollArea` instead of returning `no focused editable element`; insertion into ChatGPT was not exercised by this non-mutating probe |

### Packaged primary workflow

| Step | Result | Evidence |
|---|---|---|
| Launch/bootstrap | Pass | Runtime initialized from `/Applications`; no development server required |
| Native onboarding | Pass | Runtime log reports microphone and Accessibility `Granted` |
| Global shortcut | Pass | Packaged native listener logged one right Option tap starting capture and a second right Option tap stopping capture |
| Non-activating HUD | Pass | Settings stayed hidden; compact HUD was non-focusable; `lsappinfo` confirmed TextEdit remained frontmost during capture |
| Built-in microphone | Pass | Native AudioQueue, 48 kHz mono, 9.32 s, zero dropped blocks |
| Local-only transcription | Pass | `whisper.cpp`/Metal inference; no cloud transcription path used |
| Original target | Pass | TextEdit remained the retained AX target during capture/inference |
| Cursor insertion | Pass | Exact durable TextEdit output: `Voice flow works.` |
| Longer phrase | Pass in separate packaged run | Exact durable output: `Voice flow captures clear audio and inserts text at the cursor.` |
| Post-target-fix start/stop | Pass | Capture remained active for 9.32 s between two right Option taps; zero dropped blocks; durable output `with one key. Voice flow works with one key.` |
| Exact normal installed binary | Pass | Acceptance feature absent; 6.18 s capture between two right Option taps, zero dropped blocks, TextEdit remained frontmost, durable output `Voice flow normal act works with one key.` |
| Recovery guard | Pass | Non-speech labels are rejected and audio remains recoverable |

The exact normal installed-build evidence is `.test-artifacts/VOICEFLOW_NORMAL_INSTALLED_V7_OUTPUT.txt` (`Voice flow normal act works with one key.`); the spoken fixture said “app,” so the `act` substitution remains recognition-quality evidence to improve. The latest target-correction harness evidence is `.test-artifacts/VOICEFLOW_FOCUSED_TARGET_V2_OUTPUT.txt` (`with one key. Voice flow works with one key.`). The earlier HUD evidence is `.test-artifacts/VOICEFLOW_HUD_TARGET_OUTPUT.txt` (`Voice flow works with one key.`). The packaged acceptance harness is compiled only with the `acceptance-harness` feature and is absent from the installed normal build. It posts standalone right Option taps through CoreGraphics, uses the real built-in microphone and TextEdit, and dispatches Command-S after insertion solely to make the result inspectable.

The spoken fixture was the macOS system voice played through the MacBook speakers into the built-in microphone. A human-voice WER sample is still required for release qualification.

### Required application matrix

| Application | Dictation/insertion | Remaining |
|---|---|---|
| TextEdit | Pass | Selection replacement and clipboard fallback not run |
| Notes | Not run | Full row pending |
| Safari/Chrome/Gmail | Not run | Full rows pending |
| ChatGPT/Codex | Target capture pass | Dictation, transcription, and insertion still pending; non-mutating packaged probe retained app focus and captured PID/AX role |
| Microsoft Word | Not run | Full row pending |
| Visual Studio Code | Not run | Full row pending |
| Apple Mail | Not run | Full row pending |
| Slack | Not run | Full row pending |

### macOS limitations

- The normal application was built separately without the acceptance feature; startup, permission state, signature, and process health are smoke-tested after installation. An exact-binary restart retained TextEdit focus, showed zero idle settings windows, and produced no Keychain prompt.
- The bundled Computer Use helper cannot run on this OS version because it references a Swift concurrency symbol absent from macOS 15.1.1. This prevented independent UI screenshots/click automation; the in-app packaged harness plus durable TextEdit file provided the end-to-end evidence.
- `database-key-v7` is bound to this exact ad-hoc development binary because the login password is unavailable. Rebuilding changes the code hash and can require another preserved key/database version. Developer ID signing is required for release stability.
- Developer ID signing, notarization, privacy packet capture, WER corpus, performance thresholds, and the remaining app/failure matrix are not complete.

## Windows

### Environment and package

| Field | Value |
|---|---|
| Support status | Not supported / not built or tested on Windows |
| Hardware/OS | No Windows environment available |
| Installer | None |
| Signing | Not attempted |

### Platform status

| Area | Result |
|---|---|
| Shared UI/workflow/audio processing/transcription core | Implemented in the same codebase |
| Audio dependency path | CPAL/WASAPI configured, not validated on Windows |
| Credential storage | Native keyring backend selected, not validated |
| Foreground target | Skeleton only |
| UI Automation and insertion | Not implemented |
| NSIS | Configured but not built on Windows |
| Primary workflow/application matrix | Not run |

An earlier macOS-hosted MSVC cross-check stopped in native dependencies because this host has no Windows SDK/MSVC headers. That is not Windows evidence.

## Open defects and deviations

| ID | Severity | Description | Status |
|---|---|---|---|
| VF-001 | S2 | Packaged CPAL microphone audio was attenuated/non-speech | Resolved on macOS with native AudioQueue; packaged TextEdit pass |
| VF-002 | S2 | Windows adapter and installer are incomplete | Open |
| VF-003 | S3 | Configurable shortcuts, selected-text and undo flows incomplete | HUD resolved; remaining work open |
| VF-004 | S3 | Model resume/cancel and signed manifest incomplete | Open |
| VF-005 | S3 | Full retention/dictionary/export/delete UI incomplete | Open |
| VF-006 | Release | Developer ID/notarization and Authenticode credentials unavailable | Open |
| VF-007 | S2 | Legacy ad-hoc Keychain ACL blocked startup | Resolved for local development; release signing/ACL still open |
| VF-008 | S2 | Whisper acoustic labels could be inserted as text | Resolved for known labels including `[BLANK_AUDIO]` and `[SIDE CONVERSATION]`; regression tests added |
| VF-009 | S2 | Right Option HUD flashed off because ChatGPT/Codex lacked an application-level focused AX element | Resolved in target capture; ChatGPT/Codex target probe and full TextEdit workflow pass; ChatGPT insertion still pending |
| VF-010 | S2 | Taps during transcription reset workflow status and could desynchronize it from an active capture, leaving the microphone recording with no way to stop it by shortcut | Resolved 2026-07-15: toggle keys off the physical capture; busy taps are ignored without mutating state; automated suite passes; live re-verification of the packaged one-key workflow pending |
| VF-011 | S2 | `kAXErrorAttributeUnsupported (-25205)` on targets without `AXSelectedText` aborted insertion after successful transcription | Resolved 2026-07-15: unsupported attributes read as absent; focus/selected-text refusal falls back to transactional clipboard paste; live matrix re-run pending |
| VF-012 | S3 | Near-silent captures surfaced as a cryptic "non-speech audio" rejection and the HUD mislabeled post-capture failures as "Couldn't start" | Resolved 2026-07-15: near-silence detected at capture stop with an input-device/volume message (`captured_silence`); HUD shows "Dictation failed" with a cleaned reason |

## Release conclusion

Not releasable yet. The macOS packaged primary TextEdit workflow now passes instead of merely compiling, but the broader macOS matrix and release signing remain incomplete. Windows has no finished native adapter, Windows-built installer, or Windows test evidence, so no Windows or overall product-complete claim is permitted.
