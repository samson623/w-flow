use std::{collections::HashMap, ffi::c_void, ptr, sync::Mutex};

use accessibility_sys::{
    AXUIElementCopyAttributeValue, AXUIElementCopyElementAtPosition, AXUIElementCreateApplication,
    AXUIElementCreateSystemWide, AXUIElementGetPid, AXUIElementIsAttributeSettable, AXUIElementRef,
    AXUIElementSetAttributeValue, error_string, kAXErrorAttributeUnsupported, kAXErrorNoValue,
    kAXErrorSuccess, kAXFocusedApplicationAttribute, kAXFocusedAttribute,
    kAXFocusedUIElementAttribute, kAXFrontmostAttribute, kAXRoleAttribute,
    kAXSelectedTextAttribute,
};
use async_trait::async_trait;
use chrono::Utc;
use core_foundation::{base::TCFType, boolean::CFBoolean, string::CFString};
use core_foundation_sys::{
    base::{CFRelease, CFRetain, CFTypeRef},
    string::CFStringRef,
};
use core_graphics::{
    event::CGEvent,
    event_source::{CGEventSource, CGEventSourceStateID},
};
use objc2_app_kit::NSWorkspace;
use sha2::{Digest, Sha256};

use crate::{
    domain::{
        InsertionResult, InsertionVerification, PermissionSnapshot, PermissionState, TargetSnapshot,
    },
    error::{AppError, AppResult},
    platform::PlatformIntegration,
};

#[derive(Default)]
pub struct MacOsPlatform {
    targets: Mutex<HashMap<String, StoredTarget>>,
}

struct StoredTarget {
    application: AXUIElementRef,
    element: AXUIElementRef,
    process_id: u32,
    role: Option<String>,
    selection_hash: Option<String>,
}

// AXUIElement references are immutable Core Foundation handles. Calls and ownership are
// serialized by `targets`, and the Accessibility API supports cross-thread clients.
unsafe impl Send for StoredTarget {}

impl Drop for StoredTarget {
    fn drop(&mut self) {
        unsafe {
            CFRelease(self.element.cast::<c_void>());
            CFRelease(self.application.cast::<c_void>());
        }
    }
}

struct FocusedElement {
    application: AXUIElementRef,
    element: AXUIElementRef,
    process_id: u32,
    role: Option<String>,
    selected_text: Option<String>,
}

impl Drop for FocusedElement {
    fn drop(&mut self) {
        unsafe {
            CFRelease(self.element.cast::<c_void>());
            CFRelease(self.application.cast::<c_void>());
        }
    }
}

unsafe fn copy_attribute(element: AXUIElementRef, attribute: &str) -> AppResult<Option<CFTypeRef>> {
    let attribute = CFString::new(attribute);
    let mut value: CFTypeRef = ptr::null();
    let result = unsafe {
        AXUIElementCopyAttributeValue(element, attribute.as_concrete_TypeRef(), &mut value)
    };
    if result == kAXErrorNoValue || result == kAXErrorAttributeUnsupported {
        return Ok(None);
    }
    if result != kAXErrorSuccess {
        return Err(AppError::Platform(format!(
            "Accessibility attribute read failed: {} ({result})",
            error_string(result)
        )));
    }
    if value.is_null() {
        Ok(None)
    } else {
        Ok(Some(value))
    }
}

unsafe fn copy_string_attribute(
    element: AXUIElementRef,
    attribute: &str,
) -> AppResult<Option<String>> {
    let Some(value) = (unsafe { copy_attribute(element, attribute)? }) else {
        return Ok(None);
    };
    let string = unsafe { CFString::wrap_under_create_rule(value as CFStringRef) };
    Ok(Some(string.to_string()))
}

fn selection_hash(value: Option<&str>) -> Option<String> {
    value.map(|text| hex::encode(Sha256::digest(text.as_bytes())))
}

impl MacOsPlatform {
    unsafe fn focused_context() -> AppResult<(AXUIElementRef, Option<AXUIElementRef>)> {
        let system = unsafe { AXUIElementCreateSystemWide() };
        if system.is_null() {
            return Err(AppError::Platform(
                "failed to create the system accessibility element".into(),
            ));
        }
        let focused_application =
            unsafe { copy_attribute(system, kAXFocusedApplicationAttribute) }?;
        let mut focused_element = unsafe { copy_attribute(system, kAXFocusedUIElementAttribute) }?
            .map(|value| value as AXUIElementRef);
        if focused_element.is_none()
            && let Ok(source) = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
            && let Ok(event) = CGEvent::new(source)
        {
            let location = event.location();
            let mut element_at_cursor: AXUIElementRef = ptr::null_mut();
            let result = unsafe {
                AXUIElementCopyElementAtPosition(
                    system,
                    location.x as f32,
                    location.y as f32,
                    &mut element_at_cursor,
                )
            };
            if result == kAXErrorSuccess && !element_at_cursor.is_null() {
                focused_element = Some(element_at_cursor);
            }
        }
        unsafe { CFRelease(system.cast::<c_void>()) };

        let application = if let Some(application) = focused_application {
            application as AXUIElementRef
        } else {
            // Focus can transiently disappear while a modifier changes state.
            // NSWorkspace remains authoritative for the frontmost process.
            let workspace = NSWorkspace::sharedWorkspace();
            let running = workspace.frontmostApplication().ok_or_else(|| {
                AppError::Platform("click inside a text field, then tap Right Option".into())
            })?;
            unsafe { AXUIElementCreateApplication(running.processIdentifier()) }
        };
        if application.is_null() {
            return Err(AppError::Platform(
                "the frontmost application could not be inspected".into(),
            ));
        }
        Ok((application, focused_element))
    }

    fn focused_element(&self) -> AppResult<FocusedElement> {
        if !macos_accessibility_client::accessibility::application_is_trusted() {
            return Err(AppError::Permission(
                "Enable VoiceFlow Desktop in System Settings → Privacy & Security → Accessibility, then try the shortcut again"
                    .into(),
            ));
        }
        unsafe {
            let (application, mut element_value) = Self::focused_context()?;
            let mut process_id = 0_i32;
            let pid_result = AXUIElementGetPid(application, &mut process_id);
            if pid_result != kAXErrorSuccess {
                CFRelease(application.cast::<c_void>());
                return Err(AppError::Platform(format!(
                    "failed to identify focused application: {}",
                    error_string(pid_result)
                )));
            }
            if element_value.is_none() {
                element_value = copy_attribute(application, kAXFocusedUIElementAttribute)?
                    .map(|value| value as AXUIElementRef);
            }
            if element_value.is_none() {
                std::thread::sleep(std::time::Duration::from_millis(35));
                element_value = copy_attribute(application, kAXFocusedUIElementAttribute)?
                    .map(|value| value as AXUIElementRef);
            }
            let element = match element_value {
                Some(value) => value,
                None => {
                    CFRelease(application.cast::<c_void>());
                    return Err(AppError::Platform(
                        "no focused editable element was found".into(),
                    ));
                }
            };
            let role = copy_string_attribute(element, kAXRoleAttribute)?;
            if role.as_deref() == Some("AXSecureTextField") {
                CFRelease(element.cast::<c_void>());
                CFRelease(application.cast::<c_void>());
                return Err(AppError::Platform(
                    "secure text fields are intentionally unsupported".into(),
                ));
            }
            let selected_text =
                copy_string_attribute(element, kAXSelectedTextAttribute).unwrap_or_default();
            Ok(FocusedElement {
                application,
                element,
                process_id: process_id as u32,
                role,
                selected_text,
            })
        }
    }

    fn stored_target<'a>(
        targets: &'a HashMap<String, StoredTarget>,
        target: &TargetSnapshot,
    ) -> AppResult<&'a StoredTarget> {
        let stored = targets.get(&target.target_id).ok_or_else(|| {
            AppError::Platform("the original target is no longer available".into())
        })?;
        if stored.process_id != target.process_id {
            return Err(AppError::Platform(
                "the original target identity no longer matches".into(),
            ));
        }
        Ok(stored)
    }
}

#[async_trait]
impl PlatformIntegration for MacOsPlatform {
    fn platform_name(&self) -> &'static str {
        "macos"
    }

    async fn permissions(&self) -> AppResult<PermissionSnapshot> {
        let accessibility = if macos_accessibility_client::accessibility::application_is_trusted() {
            PermissionState::Granted
        } else {
            PermissionState::Denied
        };
        let microphone = if tauri_plugin_macos_permissions::check_microphone_permission().await {
            PermissionState::Granted
        } else {
            PermissionState::Denied
        };
        Ok(PermissionSnapshot {
            microphone,
            accessibility,
        })
    }

    async fn request_permissions(&self) -> AppResult<PermissionSnapshot> {
        if !macos_accessibility_client::accessibility::application_is_trusted() {
            macos_accessibility_client::accessibility::application_is_trusted_with_prompt();
        }
        if !tauri_plugin_macos_permissions::check_microphone_permission().await {
            tauri_plugin_macos_permissions::request_microphone_permission()
                .await
                .map_err(AppError::Platform)?;
        }
        self.permissions().await
    }

    fn snapshot_target(&self) -> AppResult<TargetSnapshot> {
        let focused = self.focused_element()?;
        let target_id = uuid::Uuid::new_v4().to_string();
        let selection_hash = selection_hash(focused.selected_text.as_deref());
        unsafe {
            let _ = CFRetain(focused.application.cast::<c_void>());
            let _ = CFRetain(focused.element.cast::<c_void>());
        }
        self.targets.lock().unwrap().insert(
            target_id.clone(),
            StoredTarget {
                application: focused.application,
                element: focused.element,
                process_id: focused.process_id,
                role: focused.role.clone(),
                selection_hash: selection_hash.clone(),
            },
        );
        Ok(TargetSnapshot {
            target_id,
            process_id: focused.process_id,
            application_name: None,
            element_role: focused.role.clone(),
            selection_hash,
            captured_at: Utc::now(),
        })
    }

    fn capture_selected_text(&self, target: &TargetSnapshot) -> AppResult<Option<String>> {
        let targets = self.targets.lock().unwrap();
        let stored = Self::stored_target(&targets, target)?;
        unsafe { copy_string_attribute(stored.element, kAXSelectedTextAttribute) }
            .map(|value| value.filter(|text| !text.is_empty()))
    }

    fn insert_text(&self, target: &TargetSnapshot, text: &str) -> AppResult<InsertionResult> {
        if text.is_empty() {
            return Err(AppError::InvalidInput(
                "refusing to insert empty text".into(),
            ));
        }
        let stored = self
            .targets
            .lock()
            .unwrap()
            .remove(&target.target_id)
            .ok_or_else(|| {
                AppError::Platform(
                    "the original target is no longer available; the transcript was preserved"
                        .into(),
                )
            })?;
        if stored.process_id != target.process_id {
            return Err(AppError::Platform(
                "the target identity changed; the transcript was preserved instead of inserting"
                    .into(),
            ));
        }
        let current_role = unsafe { copy_string_attribute(stored.element, kAXRoleAttribute)? };
        if target.element_role != stored.role || target.element_role != current_role {
            return Err(AppError::Platform(
                "the target control changed; the transcript was preserved instead of inserting"
                    .into(),
            ));
        }
        let selected_text =
            unsafe { copy_string_attribute(stored.element, kAXSelectedTextAttribute)? };
        if target.selection_hash != stored.selection_hash
            || target.selection_hash != selection_hash(selected_text.as_deref())
        {
            return Err(AppError::Platform(
                "the selected text changed; replacement was safely canceled".into(),
            ));
        }

        unsafe {
            let true_value = CFBoolean::true_value();
            let frontmost = CFString::new(kAXFrontmostAttribute);
            let focus_application = AXUIElementSetAttributeValue(
                stored.application,
                frontmost.as_concrete_TypeRef(),
                true_value.as_CFTypeRef(),
            );
            if focus_application != kAXErrorSuccess {
                return Err(AppError::Platform(format!(
                    "failed to focus the original application: {} ({focus_application})",
                    error_string(focus_application)
                )));
            }
            // Some targets (for example scroll areas captured through the cursor
            // hit-test fallback) reject AXFocused; the application is already
            // frontmost, so fall back to the transactional clipboard path.
            let focused_attribute = CFString::new(kAXFocusedAttribute);
            let focus_element = AXUIElementSetAttributeValue(
                stored.element,
                focused_attribute.as_concrete_TypeRef(),
                true_value.as_CFTypeRef(),
            );

            let attribute = CFString::new(kAXSelectedTextAttribute);
            let mut settable = 0_u8;
            let check = AXUIElementIsAttributeSettable(
                stored.element,
                attribute.as_concrete_TypeRef(),
                &mut settable,
            );
            if focus_element != kAXErrorSuccess || check != kAXErrorSuccess || settable == 0 {
                let restored = super::macos_clipboard::transactional_paste(text)?;
                return Ok(InsertionResult {
                    strategy: "macos_transactional_clipboard".into(),
                    verification: InsertionVerification::DispatchedUnverified,
                    clipboard_restored: Some(restored),
                });
            }
            let value = CFString::new(text);
            let result = AXUIElementSetAttributeValue(
                stored.element,
                attribute.as_concrete_TypeRef(),
                value.as_CFTypeRef(),
            );
            if result != kAXErrorSuccess {
                return Err(AppError::Platform(format!(
                    "native text insertion failed: {} ({result})",
                    error_string(result)
                )));
            }
        }
        Ok(InsertionResult {
            strategy: "macos_accessibility_selected_text".into(),
            verification: InsertionVerification::DispatchedUnverified,
            clipboard_restored: None,
        })
    }
}
