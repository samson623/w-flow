use async_trait::async_trait;
use chrono::Utc;
use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
};

use crate::{
    domain::{InsertionResult, PermissionSnapshot, PermissionState, TargetSnapshot},
    error::{AppError, AppResult},
    platform::PlatformIntegration,
};

#[derive(Default)]
pub struct WindowsPlatform;

fn foreground_process() -> AppResult<(HWND, u32)> {
    unsafe {
        let window = GetForegroundWindow();
        if window.0.is_null() {
            return Err(AppError::Platform("no foreground window was found".into()));
        }
        let mut process_id = 0_u32;
        GetWindowThreadProcessId(window, Some(&mut process_id));
        if process_id == 0 {
            return Err(AppError::Platform(
                "foreground process could not be identified".into(),
            ));
        }
        Ok((window, process_id))
    }
}

#[async_trait]
impl PlatformIntegration for WindowsPlatform {
    fn platform_name(&self) -> &'static str {
        "windows"
    }

    async fn permissions(&self) -> AppResult<PermissionSnapshot> {
        Ok(PermissionSnapshot {
            microphone: PermissionState::Unknown,
            accessibility: PermissionState::NotRequired,
        })
    }

    async fn request_permissions(&self) -> AppResult<PermissionSnapshot> {
        self.permissions().await
    }

    fn snapshot_target(&self) -> AppResult<TargetSnapshot> {
        let (window, process_id) = foreground_process()?;
        Ok(TargetSnapshot {
            target_id: format!("hwnd:{:x}", window.0 as usize),
            process_id,
            application_name: None,
            element_role: None,
            selection_hash: None,
            captured_at: Utc::now(),
        })
    }

    fn capture_selected_text(&self, _target: &TargetSnapshot) -> AppResult<Option<String>> {
        Err(AppError::Platform(
            "Windows UI Automation selection capture is not implemented yet".into(),
        ))
    }

    fn insert_text(&self, _target: &TargetSnapshot, _text: &str) -> AppResult<InsertionResult> {
        Err(AppError::Platform(
            "Windows insertion is not implemented or verified yet".into(),
        ))
    }
}
