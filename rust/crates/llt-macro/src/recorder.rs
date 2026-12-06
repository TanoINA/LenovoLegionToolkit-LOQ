use std::collections::HashSet;
use std::time::Duration;

use llt_core::settings::types::{MacroDirection, MacroEvent, MacroSource};

use crate::codec::{format_point, format_timespan};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MacroRecorderFlags {
    pub keyboard: bool,
    pub mouse: bool,
    pub movement: bool,
}

impl Default for MacroRecorderFlags {
    fn default() -> Self {
        Self {
            keyboard: true,
            mouse: true,
            movement: false,
        }
    }
}

/// Pure, deterministic macro event state machine matching `MacroRecorder.cs`:
/// handles rollover deduplication, monotonic inter-event delay calculation,
/// Escape-to-stop detection, and clean rollover reset between sessions.
#[derive(Debug, Default)]
pub struct MacroRecorderState {
    flags: MacroRecorderFlags,
    recording: bool,
    last_timestamp_ms: Option<u32>,
    rollover_held: HashSet<(MacroSource, u32)>,
    events: Vec<MacroEvent>,
}

impl MacroRecorderState {
    pub fn start(&mut self, flags: MacroRecorderFlags) {
        self.flags = flags;
        self.recording = true;
        self.last_timestamp_ms = None;
        self.rollover_held.clear();
        self.events.clear();
    }

    pub fn stop(&mut self) -> Vec<MacroEvent> {
        self.recording = false;
        self.rollover_held.clear();
        std::mem::take(&mut self.events)
    }

    pub fn is_recording(&self) -> bool {
        self.recording
    }

    /// Feeds a low-level keyboard event (`vk_code`, `is_down`, Win32 `time_ms`).
    /// Returns `true` if `VK_ESCAPE` (0x1B) stopped recording.
    pub fn feed_keyboard(&mut self, vk_code: u32, is_down: bool, time_ms: u32) -> bool {
        if !self.recording {
            return false;
        }
        if is_down && vk_code == 0x1B {
            self.recording = false;
            self.rollover_held.clear();
            return true;
        }

        let dir = if is_down {
            if !self.rollover_held.insert((MacroSource::Keyboard, vk_code)) {
                return false;
            }
            MacroDirection::Down
        } else {
            self.rollover_held.remove(&(MacroSource::Keyboard, vk_code));
            MacroDirection::Up
        };

        if !self.flags.keyboard {
            return false;
        }

        let delay = self.compute_delay(time_ms);
        self.events.push(MacroEvent {
            source: MacroSource::Keyboard,
            direction: dir,
            key: vk_code,
            point: format_point(0, 0),
            delay: format_timespan(delay),
        });
        false
    }

    pub fn feed_mouse(&mut self, dir: MacroDirection, key: u32, x: i32, y: i32, time_ms: u32) {
        if !self.recording || !self.flags.mouse {
            return;
        }
        if dir == MacroDirection::Move && !self.flags.movement {
            return;
        }
        match dir {
            MacroDirection::Down => {
                if !self.rollover_held.insert((MacroSource::Mouse, key)) {
                    return;
                }
            }
            MacroDirection::Up => {
                self.rollover_held.remove(&(MacroSource::Mouse, key));
            }
            MacroDirection::Unknown => return,
            _ => {}
        }

        let delay = self.compute_delay(time_ms);
        self.events.push(MacroEvent {
            source: MacroSource::Mouse,
            direction: dir,
            key,
            point: format_point(x, y),
            delay: format_timespan(delay),
        });
    }

    fn compute_delay(&mut self, time_ms: u32) -> Duration {
        let dur = match self.last_timestamp_ms {
            None => Duration::ZERO,
            Some(prev) => Duration::from_millis(u64::from(time_ms.saturating_sub(prev))),
        };
        self.last_timestamp_ms = Some(time_ms);
        dur
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{MacroIdentifier, parse_timespan};

    #[test]
    fn recorder_deduplicates_rollover_computes_delays_and_stops_on_escape() {
        let mut rec = MacroRecorderState::default();
        rec.start(MacroRecorderFlags {
            keyboard: true,
            mouse: true,
            movement: false,
        });

        assert!(!rec.feed_keyboard(65, true, 1000));
        // Held key repeat must be dropped
        assert!(!rec.feed_keyboard(65, true, 1050));
        assert!(!rec.feed_keyboard(65, false, 1125));
        // Movement disabled -> ignored
        rec.feed_mouse(MacroDirection::Move, 0, 500, 300, 1150);
        // Left click captured
        rec.feed_mouse(MacroDirection::Down, 1, 500, 300, 1200);
        rec.feed_mouse(MacroDirection::Up, 1, 500, 300, 1250);
        // Escape stops recording
        assert!(rec.feed_keyboard(0x1B, true, 1300));
        assert!(!rec.is_recording());

        let events = rec.stop();
        assert_eq!(events.len(), 4);
        assert_eq!(parse_timespan(&events[0].delay), Duration::ZERO);
        assert_eq!(parse_timespan(&events[1].delay), Duration::from_millis(125));
        assert_eq!(parse_timespan(&events[2].delay), Duration::from_millis(75));
        assert_eq!(parse_timespan(&events[3].delay), Duration::from_millis(50));

        let id = MacroIdentifier {
            source: MacroSource::Keyboard,
            key: 96,
        };
        assert_eq!(id.to_json_key(), "Keyboard,96");
        assert_eq!(MacroIdentifier::from_json_key("Keyboard,96").ok(), Some(id));
    }
}
