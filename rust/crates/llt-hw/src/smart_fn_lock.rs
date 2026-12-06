use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::drivers::DriverHub;
use crate::features::{self, BinaryState};

pub const HOLD_THRESHOLD: Duration = Duration::from_millis(180);
pub const HARDWARE_SETTLE: Duration = Duration::from_millis(150);

/// Bitmask matching `LenovoLegionToolkit.Lib/Enums.cs` `ModifierKey`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ModifierFlags(pub u8);

impl ModifierFlags {
    pub const NONE: Self = Self(0);
    pub const SHIFT: Self = Self(1);
    pub const CTRL: Self = Self(2);
    pub const ALT: Self = Self(4);

    pub fn from_settings_str(s: &str) -> Self {
        let mut bits = 0u8;
        for part in s.split(',') {
            match part.trim().to_ascii_lowercase().as_str() {
                "shift" => bits |= Self::SHIFT.0,
                "ctrl" => bits |= Self::CTRL.0,
                "alt" => bits |= Self::ALT.0,
                _ => {}
            }
        }
        Self(bits)
    }

    pub fn contains(self, other: Self) -> bool {
        other.0 != 0 && (self.0 & other.0) == other.0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

#[derive(Debug, Default)]
struct SmartFnLockState {
    configured: ModifierFlags,
    held_mask: u8,
    hold_started_at: Option<Instant>,
    hardware_toggled_off: bool,
}

/// Stateful Smart FnLock controller matching `SmartFnLockController.cs`:
/// when a configured modifier (`Ctrl`/`Shift`/`Alt`) is held for >= 180ms while FnLock is On,
/// temporarily switches FnLock Off and restores it On when all configured modifiers release.
pub struct SmartFnLockController {
    drivers: Arc<DriverHub>,
    inverted_polarity: bool,
    state: Mutex<SmartFnLockState>,
}

impl SmartFnLockController {
    pub fn new(
        drivers: Arc<DriverHub>,
        inverted_polarity: bool,
        configured: ModifierFlags,
    ) -> Self {
        Self {
            drivers,
            inverted_polarity,
            state: Mutex::new(SmartFnLockState {
                configured,
                ..Default::default()
            }),
        }
    }

    pub fn set_configured(&self, configured: ModifierFlags) {
        let mut guard = match self.state.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        guard.configured = configured;
    }

    /// Processes a modifier key edge (`is_down = true` on WM_KEYDOWN/WM_SYSKEYDOWN, `false` on keyup).
    /// Returns `Some(true)` if FnLock was temporarily toggled Off, `Some(false)` if restored On.
    pub fn on_modifier_edge(
        &self,
        modifier: ModifierFlags,
        is_down: bool,
        now: Instant,
    ) -> Option<bool> {
        let mut guard = match self.state.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };

        if guard.configured.is_empty() || (guard.configured.0 & modifier.0) == 0 {
            return None;
        }

        if is_down {
            guard.held_mask |= modifier.0;
            if guard.hold_started_at.is_none() {
                guard.hold_started_at = Some(now);
            }
            if !guard.hardware_toggled_off
                && let Some(started) = guard.hold_started_at
                && now.saturating_duration_since(started) >= HOLD_THRESHOLD
                && let Ok(BinaryState::On) =
                    features::get_fn_lock(&self.drivers, self.inverted_polarity)
                && features::set_fn_lock(&self.drivers, BinaryState::Off, self.inverted_polarity)
                    .is_ok()
            {
                guard.hardware_toggled_off = true;
                return Some(true);
            }
        } else {
            guard.held_mask &= !modifier.0;
            if (guard.held_mask & guard.configured.0) == 0 {
                guard.hold_started_at = None;
                if guard.hardware_toggled_off {
                    guard.hardware_toggled_off = false;
                    let _ = features::set_fn_lock(
                        &self.drivers,
                        BinaryState::On,
                        self.inverted_polarity,
                    );
                    return Some(false);
                }
            }
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifier_flags_parse_csharp_string_enum_format() {
        let flags = ModifierFlags::from_settings_str("Ctrl, Alt");
        assert!(flags.contains(ModifierFlags::CTRL));
        assert!(flags.contains(ModifierFlags::ALT));
        assert!(!flags.contains(ModifierFlags::SHIFT));
        assert!(ModifierFlags::from_settings_str("None").is_empty());
    }
}
