pub mod codec;
pub mod hook;
pub mod player;
pub mod recorder;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use llt_core::settings::schemas::MacroSettingsStore;
use llt_core::settings::types::{MacroSequence, MacroSource};
use thiserror::Error;

use crate::codec::{ALLOWED_TRIGGER_KEYS, MacroIdentifier, sanitize_sequence};

#[derive(Debug, Error)]
pub enum MacroError {
    #[error("invalid macro data: {0}")]
    InvalidData(String),
    #[error("Win32 hook/input error in {op}: {message}")]
    Win32 { op: &'static str, message: String },
}

/// Thread-safe MacroController orchestrating enabled state, sequence storage,
/// interruption of active playback, and non-blocking replay threads.
pub struct MacroController {
    settings: Mutex<MacroSettingsStore>,
    active_cancel: Mutex<Option<Arc<AtomicBool>>>,
    interruptible: AtomicBool,
}

impl Default for MacroController {
    fn default() -> Self {
        Self::new(MacroSettingsStore::default())
    }
}

impl MacroController {
    pub fn new(store: MacroSettingsStore) -> Self {
        Self {
            settings: Mutex::new(store),
            active_cancel: Mutex::new(None),
            interruptible: AtomicBool::new(false),
        }
    }

    pub fn is_enabled(&self) -> bool {
        let guard = match self.settings.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        guard.is_enabled
    }

    pub fn set_enabled(&self, enabled: bool) {
        let mut guard = match self.settings.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        guard.is_enabled = enabled;
        if !enabled {
            self.cancel_active();
        }
    }

    pub fn set_sequence(&self, id: MacroIdentifier, seq: MacroSequence) {
        let mut guard = match self.settings.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        let sanitized = sanitize_sequence(&seq);
        let key = id.to_json_key();
        if sanitized.events.as_ref().is_none_or(Vec::is_empty) {
            guard.sequences.remove(&key);
        } else {
            guard.sequences.insert(key, sanitized);
        }
    }

    pub fn get_sequence(&self, id: MacroIdentifier) -> Option<MacroSequence> {
        let guard = match self.settings.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        guard.sequences.get(&id.to_json_key()).cloned()
    }

    pub fn snapshot(&self) -> MacroSettingsStore {
        let guard = match self.settings.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        guard.clone()
    }

    pub fn interrupt_if_needed(&self, flags: u32, extra_info: usize) {
        if !self.interruptible.load(Ordering::SeqCst)
            || flags != 0
            || extra_info == codec::MAGIC_EXTRA_INFO
        {
            return;
        }
        self.cancel_active();
    }

    pub fn cancel_active(&self) {
        let mut guard = match self.active_cancel.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        if let Some(flag) = guard.take() {
            flag.store(true, Ordering::SeqCst);
        }
        self.interruptible.store(false, Ordering::SeqCst);
    }

    /// Attempts to trigger a bound sequence on Numpad 0..9 (`0x60..=0x69`).
    /// Returns `true` if a macro was triggered (caller should suppress hotkey).
    pub fn try_trigger_hotkey(&self, vk_code: u64) -> bool {
        if !ALLOWED_TRIGGER_KEYS.contains(&vk_code) {
            return false;
        }
        let seq = {
            let guard = match self.settings.lock() {
                Ok(g) => g,
                Err(p) => p.into_inner(),
            };
            if !guard.is_enabled {
                return false;
            }
            let key = MacroIdentifier {
                source: MacroSource::Keyboard,
                key: vk_code,
            }
            .to_json_key();
            guard.sequences.get(&key).cloned()
        };

        let Some(sequence) = seq else {
            return false;
        };
        if sequence.events.as_ref().is_none_or(Vec::is_empty) {
            return false;
        }

        self.start_playback(sequence);
        true
    }

    pub fn start_playback(&self, sequence: MacroSequence) {
        self.cancel_active();
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut guard = match self.active_cancel.lock() {
                Ok(g) => g,
                Err(p) => p.into_inner(),
            };
            *guard = Some(Arc::clone(&cancel));
        }
        self.interruptible
            .store(sequence.interrupt_on_other_key, Ordering::SeqCst);

        let _ = std::thread::Builder::new()
            .name("llt-macro-player".to_string())
            .spawn(move || {
                let _ = player::play_sequence_blocking(&sequence, &cancel);
            });
    }
}
