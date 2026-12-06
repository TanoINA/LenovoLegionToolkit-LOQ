use std::mem::size_of;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use llt_core::settings::types::{MacroDirection, MacroEvent, MacroSequence, MacroSource};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
    MOUSE_EVENT_FLAGS, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE,
    MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL,
    MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT, SendInput, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

use crate::MacroError;
use crate::codec::{MAGIC_EXTRA_INFO, parse_point, parse_timespan};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VirtualScreenRect {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

impl VirtualScreenRect {
    pub fn current() -> Self {
        // SAFETY: Queries standard virtual screen metrics across all monitors.
        unsafe {
            Self {
                left: GetSystemMetrics(SM_XVIRTUALSCREEN),
                top: GetSystemMetrics(SM_YVIRTUALSCREEN),
                width: GetSystemMetrics(SM_CXVIRTUALSCREEN),
                height: GetSystemMetrics(SM_CYVIRTUALSCREEN),
            }
        }
    }
}

/// Exact coordinate normalization matching C# `MacroPlayer.NormalizeCoordinate`
/// (`LenovoLegionToolkit.Tests/MacroInputMappingTests.cs`).
pub fn normalize_virtual_coordinate(point: i32, origin: i32, extent: i32) -> i32 {
    if extent <= 1 {
        return 0;
    }
    let ratio = (point - origin) as f32 / (extent - 1) as f32;
    ((65535.0f32 * ratio + 0.5f32) as i32).clamp(0, 65535)
}

pub fn event_to_win32_input(ev: &MacroEvent, screen: VirtualScreenRect) -> Option<INPUT> {
    match ev.source {
        MacroSource::Keyboard => {
            let flags = match ev.direction {
                MacroDirection::Up => KEYEVENTF_KEYUP,
                MacroDirection::Down => KEYBD_EVENT_FLAGS(0),
                _ => return None,
            };
            Some(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(ev.key as u16),
                        wScan: 0,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: MAGIC_EXTRA_INFO,
                    },
                },
            })
        }
        MacroSource::Mouse => {
            let (flags, mouse_data, dx, dy) = match (ev.direction, ev.key) {
                (MacroDirection::Down, 1) => (MOUSEEVENTF_LEFTDOWN, 0u32, 0, 0),
                (MacroDirection::Up, 1) => (MOUSEEVENTF_LEFTUP, 0u32, 0, 0),
                (MacroDirection::Down, 2) => (MOUSEEVENTF_RIGHTDOWN, 0u32, 0, 0),
                (MacroDirection::Up, 2) => (MOUSEEVENTF_RIGHTUP, 0u32, 0, 0),
                (MacroDirection::Down, 3) => (MOUSEEVENTF_MIDDLEDOWN, 0u32, 0, 0),
                (MacroDirection::Up, 3) => (MOUSEEVENTF_MIDDLEUP, 0u32, 0, 0),
                (MacroDirection::Down, k) if k > 0xFF => (MOUSEEVENTF_XDOWN, k >> 16, 0, 0),
                (MacroDirection::Up, k) if k > 0xFF => (MOUSEEVENTF_XUP, k >> 16, 0, 0),
                (MacroDirection::Wheel, k) => (MOUSEEVENTF_WHEEL, k, 0, 0),
                (MacroDirection::HorizontalWheel, k) => (MOUSEEVENTF_HWHEEL, k, 0, 0),
                (MacroDirection::Move, _) => {
                    let (px, py) = parse_point(&ev.point);
                    let nx = normalize_virtual_coordinate(px, screen.left, screen.width);
                    let ny = normalize_virtual_coordinate(py, screen.top, screen.height);
                    (
                        MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                        0u32,
                        nx,
                        ny,
                    )
                }
                _ => return None,
            };

            Some(INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx,
                        dy,
                        mouseData: mouse_data,
                        dwFlags: MOUSE_EVENT_FLAGS(flags.0),
                        time: 0,
                        dwExtraInfo: MAGIC_EXTRA_INFO,
                    },
                },
            })
        }
        MacroSource::Unknown => None,
    }
}

fn send_single_input(input: INPUT) -> Result<(), MacroError> {
    let inputs = [input];
    // SAFETY: `size_of::<INPUT>()` matches native Win32 `INPUT` struct size (40 bytes on x64).
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    if sent == 1 {
        Ok(())
    } else {
        Err(MacroError::Win32 {
            op: "SendInput",
            message: "SendInput returned 0 events sent".to_string(),
        })
    }
}

/// Plays a `MacroSequence` synchronously with cancellation support and guaranteed LIFO release
/// of any held `Down` keys/buttons if cancelled mid-playback.
pub fn play_sequence_blocking(
    seq: &MacroSequence,
    cancel: &Arc<AtomicBool>,
) -> Result<(), MacroError> {
    let Some(ref events) = seq.events else {
        return Ok(());
    };
    if events.is_empty() || seq.repeat_count <= 0 {
        return Ok(());
    }

    let screen = VirtualScreenRect::current();
    let mut held: Vec<MacroEvent> = Vec::new();

    'outer: for _ in 0..seq.repeat_count {
        for ev in events {
            if !seq.ignore_delays {
                let delay = parse_timespan(&ev.delay);
                if !sleep_cancellable(delay, cancel) {
                    break 'outer;
                }
            }
            if cancel.load(Ordering::SeqCst) {
                break 'outer;
            }
            if let Some(input) = event_to_win32_input(ev, screen) {
                if let Err(e) = send_single_input(input) {
                    tracing::debug!("macro SendInput failed: {e}");
                } else {
                    track_held(&mut held, ev);
                }
            }
        }
    }

    // LIFO release of any unreleased Down events (prevents stuck modifier/mouse keys).
    for ev in held.into_iter().rev() {
        let up = MacroEvent {
            direction: MacroDirection::Up,
            ..ev
        };
        if let Some(input) = event_to_win32_input(&up, screen) {
            let _ = send_single_input(input);
        }
    }

    Ok(())
}

fn track_held(held: &mut Vec<MacroEvent>, ev: &MacroEvent) {
    match ev.direction {
        MacroDirection::Down => held.push(ev.clone()),
        MacroDirection::Up => {
            if let Some(pos) = held
                .iter()
                .rposition(|h| h.source == ev.source && h.key == ev.key)
            {
                held.remove(pos);
            }
        }
        _ => {}
    }
}

fn sleep_cancellable(total: Duration, cancel: &Arc<AtomicBool>) -> bool {
    if total.is_zero() {
        return !cancel.load(Ordering::SeqCst);
    }
    let step = Duration::from_millis(10);
    let mut remaining = total;
    while !remaining.is_zero() {
        if cancel.load(Ordering::SeqCst) {
            return false;
        }
        let chunk = remaining.min(step);
        std::thread::sleep(chunk);
        remaining = remaining.saturating_sub(chunk);
    }
    !cancel.load(Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win32_input_struct_size_matches_x64_abi() {
        #[cfg(target_pointer_width = "64")]
        assert_eq!(size_of::<INPUT>(), 40);
    }

    #[test]
    fn mouse_horizontal_wheel_and_multimonitor_move_mapping_match_csharp() {
        // Mirrors LenovoLegionToolkit.Tests/MacroInputMappingTests.cs
        let screen = VirtualScreenRect {
            left: -1920,
            top: 0,
            width: 3840,
            height: 1080,
        };

        let hwheel_ev = MacroEvent {
            source: MacroSource::Mouse,
            direction: MacroDirection::HorizontalWheel,
            key: 120,
            point: "0, 0".to_string(),
            delay: "00:00:00".to_string(),
        };
        let input = event_to_win32_input(&hwheel_ev, screen);
        assert!(input.is_some());
        if let Some(inp) = input {
            assert_eq!(inp.r#type, INPUT_MOUSE);
            let mi = unsafe { inp.Anonymous.mi };
            assert_eq!(mi.dwFlags, MOUSEEVENTF_HWHEEL);
            assert_eq!(mi.mouseData, 120);
            assert_eq!(mi.dwExtraInfo, MAGIC_EXTRA_INFO);
        }

        let move_ev = MacroEvent {
            source: MacroSource::Mouse,
            direction: MacroDirection::Move,
            key: 0,
            point: "0, 540".to_string(),
            delay: "00:00:00".to_string(),
        };
        let move_in = event_to_win32_input(&move_ev, screen);
        assert!(move_in.is_some());
        if let Some(inp) = move_in {
            let mi = unsafe { inp.Anonymous.mi };
            assert_eq!(
                mi.dwFlags,
                MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK
            );
            assert!((mi.dx - 32776).abs() <= 2, "unexpected dx={}", mi.dx);
            assert!((mi.dy - 32798).abs() <= 2, "unexpected dy={}", mi.dy);
        }
    }
}
