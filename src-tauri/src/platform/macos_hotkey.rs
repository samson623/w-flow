use std::{
    ffi::c_void,
    sync::{
        Arc, Mutex,
        atomic::{AtomicPtr, Ordering},
        mpsc,
    },
    time::Duration,
};

use core_foundation::{
    base::TCFType,
    mach_port::CFMachPortRef,
    runloop::{CFRunLoop, kCFRunLoopCommonModes, kCFRunLoopDefaultMode},
};
use core_graphics::event::{
    CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventType,
    CallbackResult, EventField,
};

use crate::error::{AppError, AppResult};

const RIGHT_OPTION_KEYCODE: i64 = 0x3d;

// Not re-exported by the core-graphics crate; needed to re-enable the tap
// from inside its own callback when macOS disables it.
unsafe extern "C" {
    fn CGEventTapEnable(tap: CFMachPortRef, enable: bool);
}

#[derive(Default)]
struct TapState {
    right_option_down: bool,
    used_in_chord: bool,
}

pub(crate) fn start_right_option_listener(
    on_tap: impl Fn() + Send + Sync + 'static,
) -> AppResult<()> {
    let on_tap = Arc::new(on_tap);
    let (ready_sender, ready_receiver) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("voiceflow-right-option".into())
        .spawn(move || {
            let state = Mutex::new(TapState::default());
            let callback = Arc::clone(&on_tap);
            let tap_port = Arc::new(AtomicPtr::new(std::ptr::null_mut::<c_void>()));
            let callback_tap_port = Arc::clone(&tap_port);
            // ListenOnly: the tap never modifies events, and passive taps do
            // not add latency to every keystroke, which makes macOS far less
            // likely to disable the tap for being slow.
            let event_tap = CGEventTap::new(
                CGEventTapLocation::Session,
                CGEventTapPlacement::HeadInsertEventTap,
                CGEventTapOptions::ListenOnly,
                vec![CGEventType::FlagsChanged, CGEventType::KeyDown],
                move |_proxy, event_type, event| {
                    // macOS disables an event tap that it judges unresponsive
                    // (or when secure input toggles). Without re-enabling, no
                    // further taps would ever be delivered and the recording
                    // could not be stopped from the keyboard.
                    if event_type as u32 == CGEventType::TapDisabledByTimeout as u32
                        || event_type as u32 == CGEventType::TapDisabledByUserInput as u32
                    {
                        let port = callback_tap_port.load(Ordering::Acquire);
                        if !port.is_null() {
                            unsafe { CGEventTapEnable(port as CFMachPortRef, true) };
                        }
                        return CallbackResult::Keep;
                    }
                    let keycode = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE);
                    let mut state = state.lock().unwrap();
                    if event_type as u32 == CGEventType::FlagsChanged as u32
                        && keycode == RIGHT_OPTION_KEYCODE
                    {
                        if state.right_option_down {
                            let should_toggle = !state.used_in_chord;
                            state.right_option_down = false;
                            state.used_in_chord = false;
                            drop(state);
                            if should_toggle {
                                callback();
                            }
                        } else {
                            state.right_option_down = true;
                            state.used_in_chord = false;
                        }
                    } else if state.right_option_down {
                        state.used_in_chord = true;
                    }
                    CallbackResult::Keep
                },
            );
            let Ok(event_tap) = event_tap else {
                let _ = ready_sender.send(Err(
                    "macOS refused the Right Option event tap; Accessibility permission is required"
                        .to_owned(),
                ));
                return;
            };
            tap_port.store(
                event_tap.mach_port().as_concrete_TypeRef().cast::<c_void>(),
                Ordering::Release,
            );
            let Ok(run_loop_source) = event_tap.mach_port().create_runloop_source(0) else {
                let _ = ready_sender.send(Err(
                    "macOS could not create the Right Option run-loop source".to_owned(),
                ));
                return;
            };
            CFRunLoop::get_current().add_source(&run_loop_source, unsafe { kCFRunLoopCommonModes });
            event_tap.enable();
            let _ = ready_sender.send(Ok(()));
            // Watchdog: periodically re-assert the tap in case it was disabled
            // while no disable notification reached the callback.
            loop {
                CFRunLoop::run_in_mode(
                    unsafe { kCFRunLoopDefaultMode },
                    Duration::from_secs(2),
                    false,
                );
                event_tap.enable();
            }
        })
        .map_err(|error| {
            AppError::Platform(format!("failed to start Right Option listener: {error}"))
        })?;
    ready_receiver
        .recv_timeout(Duration::from_secs(2))
        .map_err(|_| AppError::Platform("Right Option listener startup timed out".into()))?
        .map_err(AppError::Platform)
}

#[cfg(feature = "acceptance-harness")]
pub(crate) fn post_right_option_tap_for_acceptance() -> AppResult<()> {
    use core_graphics::{
        event::{CGEvent, CGEventFlags, CGEventTapLocation},
        event_source::{CGEventSource, CGEventSourceStateID},
    };

    let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
        .map_err(|_| AppError::Platform("failed to create a Right Option event source".into()))?;
    let down = CGEvent::new_keyboard_event(source.clone(), RIGHT_OPTION_KEYCODE as u16, true)
        .map_err(|_| AppError::Platform("failed to create Right Option key-down".into()))?;
    down.set_type(CGEventType::FlagsChanged);
    down.set_flags(CGEventFlags::CGEventFlagAlternate);
    let up = CGEvent::new_keyboard_event(source, RIGHT_OPTION_KEYCODE as u16, false)
        .map_err(|_| AppError::Platform("failed to create Right Option key-up".into()))?;
    up.set_type(CGEventType::FlagsChanged);
    up.set_flags(CGEventFlags::empty());
    down.post(CGEventTapLocation::HID);
    up.post(CGEventTapLocation::HID);
    Ok(())
}
