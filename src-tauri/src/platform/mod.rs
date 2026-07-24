use async_trait::async_trait;

use crate::{
    domain::{InsertionResult, PermissionSnapshot, TargetSnapshot},
    error::AppResult,
};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
mod macos_clipboard;
#[cfg(target_os = "macos")]
mod macos_hotkey;
#[cfg(all(target_os = "macos", feature = "acceptance-harness"))]
pub(crate) use macos_clipboard::save_frontmost_document_for_acceptance;
#[cfg(all(target_os = "macos", feature = "acceptance-harness"))]
pub(crate) use macos_hotkey::post_right_option_tap_for_acceptance;
#[cfg(target_os = "macos")]
pub(crate) use macos_hotkey::start_right_option_listener;
#[cfg(windows)]
mod windows;

#[async_trait]
pub trait PlatformIntegration: Send + Sync {
    fn platform_name(&self) -> &'static str;
    async fn permissions(&self) -> AppResult<PermissionSnapshot>;
    async fn request_permissions(&self) -> AppResult<PermissionSnapshot>;
    fn snapshot_target(&self) -> AppResult<TargetSnapshot>;
    #[expect(dead_code, reason = "reserved for the locked selected-text workflow")]
    fn capture_selected_text(&self, target: &TargetSnapshot) -> AppResult<Option<String>>;
    fn insert_text(&self, target: &TargetSnapshot, text: &str) -> AppResult<InsertionResult>;
}

#[cfg(target_os = "macos")]
pub fn create_platform() -> std::sync::Arc<dyn PlatformIntegration> {
    std::sync::Arc::new(macos::MacOsPlatform::default())
}

#[cfg(windows)]
pub fn create_platform() -> std::sync::Arc<dyn PlatformIntegration> {
    std::sync::Arc::new(windows::WindowsPlatform)
}

#[cfg(not(any(target_os = "macos", windows)))]
compile_error!("VoiceFlow Desktop supports only macOS and Windows");
