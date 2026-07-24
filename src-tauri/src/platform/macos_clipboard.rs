use std::{thread, time::Duration};

use core_graphics::{
    event::{CGEvent, CGEventFlags, CGEventTapLocation},
    event_source::{CGEventSource, CGEventSourceStateID},
};
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{
    NSPasteboard, NSPasteboardItem, NSPasteboardType, NSPasteboardTypeString, NSPasteboardWriting,
};
use objc2_foundation::{NSArray, NSData, NSString};

use crate::error::{AppError, AppResult};

const SNAPSHOT_LIMIT: usize = 32 * 1024 * 1024;

type ItemSnapshot = Vec<(String, Vec<u8>)>;

fn snapshot(pasteboard: &NSPasteboard) -> AppResult<Vec<ItemSnapshot>> {
    let Some(items) = pasteboard.pasteboardItems() else {
        return Ok(Vec::new());
    };
    let mut total_bytes = 0_usize;
    let mut snapshot = Vec::with_capacity(items.len());
    for item in items.iter() {
        let mut formats = Vec::new();
        for data_type in item.types().iter() {
            let data = item.dataForType(&data_type).ok_or_else(|| {
                AppError::Platform(
                    "clipboard fallback was disabled because a clipboard format could not be snapshotted"
                        .into(),
                )
            })?;
            total_bytes = total_bytes
                .checked_add(data.len())
                .ok_or_else(|| AppError::Platform("clipboard snapshot size overflow".into()))?;
            if total_bytes > SNAPSHOT_LIMIT {
                return Err(AppError::Platform(
                    "clipboard fallback was disabled because the clipboard exceeds 32 MiB".into(),
                ));
            }
            formats.push((data_type.to_string(), data.to_vec()));
        }
        snapshot.push(formats);
    }
    Ok(snapshot)
}

fn write_items(pasteboard: &NSPasteboard, snapshot: &[ItemSnapshot]) -> AppResult<()> {
    if snapshot.is_empty() {
        pasteboard.clearContents();
        return Ok(());
    }
    let mut protocol_items: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = Vec::new();
    for formats in snapshot {
        let item = NSPasteboardItem::new();
        for (format, bytes) in formats {
            let data_type = NSString::from_str(format);
            let data = NSData::with_bytes(bytes);
            if !item.setData_forType(&data, &data_type) {
                return Err(AppError::Platform(
                    "failed to reconstruct a clipboard format".into(),
                ));
            }
        }
        protocol_items.push(ProtocolObject::from_retained(item));
    }
    let objects = NSArray::from_retained_slice(&protocol_items);
    pasteboard.clearContents();
    if !pasteboard.writeObjects(&objects) {
        return Err(AppError::Platform(
            "failed to restore the clipboard snapshot".into(),
        ));
    }
    Ok(())
}

fn write_transaction(
    pasteboard: &NSPasteboard,
    marker_type: &NSPasteboardType,
    text: &str,
) -> AppResult<isize> {
    let item = NSPasteboardItem::new();
    let marker = NSData::with_bytes(b"voiceflow");
    if !item.setData_forType(&marker, marker_type) {
        return Err(AppError::Platform(
            "failed to write the private clipboard marker".into(),
        ));
    }
    let string = NSString::from_str(text);
    if !item.setString_forType(&string, unsafe { NSPasteboardTypeString }) {
        return Err(AppError::Platform(
            "failed to write insertion text to the clipboard transaction".into(),
        ));
    }
    let protocol_item = ProtocolObject::from_retained(item);
    let objects = NSArray::from_retained_slice(&[protocol_item]);
    pasteboard.clearContents();
    if !pasteboard.writeObjects(&objects) {
        return Err(AppError::Platform(
            "failed to start the clipboard transaction".into(),
        ));
    }
    Ok(pasteboard.changeCount())
}

fn post_command_v() -> AppResult<()> {
    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
        .map_err(|_| AppError::Platform("failed to create a keyboard event source".into()))?;
    let down = CGEvent::new_keyboard_event(source.clone(), 9, true)
        .map_err(|_| AppError::Platform("failed to create the paste key-down event".into()))?;
    down.set_flags(CGEventFlags::CGEventFlagCommand);
    let up = CGEvent::new_keyboard_event(source, 9, false)
        .map_err(|_| AppError::Platform("failed to create the paste key-up event".into()))?;
    up.set_flags(CGEventFlags::CGEventFlagCommand);
    down.post(CGEventTapLocation::HID);
    up.post(CGEventTapLocation::HID);
    Ok(())
}

#[cfg(feature = "acceptance-harness")]
pub(crate) fn save_frontmost_document_for_acceptance() -> AppResult<()> {
    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState).map_err(|_| {
        AppError::Platform("failed to create an acceptance save event source".into())
    })?;
    let down = CGEvent::new_keyboard_event(source.clone(), 1, true).map_err(|_| {
        AppError::Platform("failed to create the acceptance save key-down event".into())
    })?;
    down.set_flags(CGEventFlags::CGEventFlagCommand);
    let up = CGEvent::new_keyboard_event(source, 1, false).map_err(|_| {
        AppError::Platform("failed to create the acceptance save key-up event".into())
    })?;
    up.set_flags(CGEventFlags::CGEventFlagCommand);
    down.post(CGEventTapLocation::HID);
    up.post(CGEventTapLocation::HID);
    Ok(())
}

pub fn transactional_paste(text: &str) -> AppResult<bool> {
    let pasteboard = NSPasteboard::generalPasteboard();
    let original = snapshot(&pasteboard)?;
    let marker_name = format!(
        "com.darrenmoore.voiceflowdesktop.transaction.{}",
        uuid::Uuid::new_v4().simple()
    );
    let marker_type = NSString::from_str(&marker_name);
    let transaction_change_count = write_transaction(&pasteboard, &marker_type, text)?;
    if let Err(error) = post_command_v() {
        let _ = write_items(&pasteboard, &original);
        return Err(error);
    }
    thread::sleep(Duration::from_millis(180));

    let transaction_is_current = pasteboard.changeCount() == transaction_change_count
        && pasteboard
            .pasteboardItems()
            .and_then(|items| items.firstObject())
            .and_then(|item| item.dataForType(&marker_type))
            .is_some();
    if !transaction_is_current {
        return Ok(false);
    }
    write_items(&pasteboard, &original)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshots_and_restores_all_items_and_formats() {
        let pasteboard = NSPasteboard::pasteboardWithUniqueName();
        let first = NSPasteboardItem::new();
        let plain = NSString::from_str("public.utf8-plain-text");
        let custom = NSString::from_str("com.example.custom");
        assert!(first.setData_forType(&NSData::with_bytes(b"hello"), &plain));
        assert!(first.setData_forType(&NSData::with_bytes(&[0, 1, 2, 3]), &custom));
        let second = NSPasteboardItem::new();
        assert!(second.setData_forType(&NSData::with_bytes(b"second"), &plain));
        let objects = NSArray::from_retained_slice(&[
            ProtocolObject::from_retained(first),
            ProtocolObject::from_retained(second),
        ]);
        assert!(pasteboard.writeObjects(&objects));

        let before = snapshot(&pasteboard).unwrap();
        pasteboard.clearContents();
        write_items(&pasteboard, &before).unwrap();
        let after = snapshot(&pasteboard).unwrap();
        assert_eq!(after, before);
    }
}
