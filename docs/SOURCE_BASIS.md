# Technical Source Basis

Checked: 2026-07-14

These primary sources informed the locked decisions. They are engineering inputs, not evidence that this application has passed a test.

## Tauri

- [Global Shortcut plugin](https://v2.tauri.app/plugin/global-shortcut/): supported desktop targets, explicit capabilities, and registration API.
- [Autostart plugin](https://v2.tauri.app/plugin/autostart/): shared macOS/Windows autostart facility and capability permissions.
- [Distribution](https://v2.tauri.app/distribute/): native build/bundle, signing, macOS notarization, and platform installers.
- [macOS application bundle](https://v2.tauri.app/distribute/macos-application-bundle/): minimum system version, entitlements, and framework bundling.
- [Windows installer](https://v2.tauri.app/distribute/windows-installer/): NSIS/MSI and WebView2 installer behavior.
- [Prerequisites](https://v2.tauri.app/start/prerequisites/): native build requirements and WebView2 use on Windows.

## macOS

- [AXIsProcessTrustedWithOptions](https://developer.apple.com/documentation/applicationservices/1459186-axisprocesstrustedwithoptions): accessibility trust status and system prompt behavior.
- [AVCaptureDevice requestAccess](https://developer.apple.com/documentation/avfoundation/avcapturedevice/requestaccess%28for%3Acompletionhandler%3A%29): microphone authorization and usage-description requirement.
- [NSPasteboard changeCount](https://developer.apple.com/documentation/appkit/nspasteboard/changecount): detecting whether pasteboard ownership changed before restoration.
- [NSPasteboard](https://developer.apple.com/documentation/appkit/nspasteboard/): multi-item and multi-format read/write surface.

## Windows

- [UI Automation Text and TextRange patterns](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-about-text-and-textrange-patterns): TextPattern selection/read behavior and the fact that it does not itself insert or modify text.
- [CREDENTIALW](https://learn.microsoft.com/en-us/windows/win32/api/wincred/ns-wincred-credentialw): generic Credential Manager records and target naming.
- [CredReadW](https://learn.microsoft.com/en-us/windows/win32/api/wincred/nf-wincred-credreadw): credentials scoped to the current logon token.

## Local audio and transcription

- [CPAL](https://docs.rs/crate/cpal/latest/source/README.md): CoreAudio and WASAPI capture backends.
- [whisper.cpp](https://github.com/ggml-org/whisper.cpp): local C/C++ inference, Apple Metal, Windows, Vulkan, CPU fallback, and VAD support.
- [whisper.cpp model manifest](https://github.com/ggml-org/whisper.cpp/blob/master/models/README.md): official model identifiers, sizes, and upstream checksums. VoiceFlow adds its own signed SHA-256 manifest.

## Optional cleanup

- [OpenAI model guidance](https://developers.openai.com/api/docs/models): current model families and the intelligence/cost positioning of `gpt-5.6-terra`.
- [GPT-5.6 Terra](https://developers.openai.com/api/docs/models/gpt-5.6-terra): supported Responses endpoint, text modality, structured output, and no-reasoning option.
- [Responses API reference](https://platform.openai.com/docs/api-reference/responses): `store`, reasoning effort, and strict JSON Schema output controls.
- [OpenAI data controls](https://platform.openai.com/docs/models/default-usage-policies-by-endpoint): Responses storage behavior and Zero Data Retention considerations. The client explicitly sets `store: false`; this does not make contractual data-retention claims beyond the provider’s published controls.

