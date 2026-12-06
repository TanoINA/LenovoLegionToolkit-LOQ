use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use llt_core::settings::types::{MacroDirection, MacroEvent};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, HHOOK, KBDLLHOOKSTRUCT, MSG, MSLLHOOKSTRUCT,
    PostThreadMessageW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
    WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP,
    WM_SYSKEYDOWN, WM_SYSKEYUP, WM_XBUTTONDOWN, WM_XBUTTONUP,
};

use crate::MacroController;
use crate::codec::MAGIC_EXTRA_INFO;
use crate::recorder::{MacroRecorderFlags, MacroRecorderState};

const LLKHF_INJECTED: u32 = 0x0000_0010;
const LLMHF_INJECTED: u32 = 0x0000_0001;

type RecordingFinishedCallback = Box<dyn Fn(Vec<MacroEvent>) + Send + Sync>;

struct GlobalHookState {
    controller: Mutex<Option<Arc<MacroController>>>,
    recorder: Mutex<MacroRecorderState>,
    on_recording_finished: Mutex<Option<RecordingFinishedCallback>>,
}

static GLOBAL_HOOK_STATE: OnceLock<GlobalHookState> = OnceLock::new();

fn hook_state() -> &'static GlobalHookState {
    GLOBAL_HOOK_STATE.get_or_init(|| GlobalHookState {
        controller: Mutex::new(None),
        recorder: Mutex::new(MacroRecorderState::default()),
        on_recording_finished: Mutex::new(None),
    })
}

/// Manages the dedicated Win32 message-pump thread hosting `WH_KEYBOARD_LL` and `WH_MOUSE_LL` hooks
/// for live Numpad 0..9 macro triggering, playback interruption, and event recording.
pub struct MacroHookRuntime {
    thread_id: Arc<AtomicU32>,
    running: Arc<AtomicBool>,
    join: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl MacroHookRuntime {
    /// Starts the low-level keyboard and mouse hook thread bound to `controller`.
    pub fn start(controller: Arc<MacroController>) -> Self {
        let state = hook_state();
        if let Ok(mut guard) = state.controller.lock() {
            *guard = Some(controller);
        }

        let thread_id = Arc::new(AtomicU32::new(0));
        let running = Arc::new(AtomicBool::new(true));
        let tid_bg = Arc::clone(&thread_id);
        let run_bg = Arc::clone(&running);

        let handle = std::thread::Builder::new()
            .name("llt-macro-hooks".to_string())
            .spawn(move || {
                // SAFETY: `GetCurrentThreadId` has no preconditions.
                let tid = unsafe { GetCurrentThreadId() };
                tid_bg.store(tid, Ordering::SeqCst);

                // SAFETY: `keyboard_hook_proc` and `mouse_hook_proc` are valid `HOOKPROC` callbacks
                // with `extern "system"` ABI and no panics crossing the FFI boundary.
                let kb_hook: Option<HHOOK> =
                    unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook_proc), None, 0) }
                        .ok();
                let ms_hook: Option<HHOOK> =
                    unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), None, 0) }.ok();

                if kb_hook.is_none() && ms_hook.is_none() {
                    tracing::warn!("Failed to install Win32 low-level macro hooks");
                    run_bg.store(false, Ordering::SeqCst);
                    return;
                }

                let mut msg = MSG::default();
                // SAFETY: Standard Win32 message loop for low-level hooks on this thread.
                while run_bg.load(Ordering::SeqCst) {
                    let res = unsafe { GetMessageW(&mut msg, None, 0, 0) };
                    if res.0 <= 0 {
                        break;
                    }
                    unsafe {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }

                if let Some(h) = kb_hook {
                    // SAFETY: `h` was returned by `SetWindowsHookExW` on this thread.
                    let _ = unsafe { UnhookWindowsHookEx(h) };
                }
                if let Some(h) = ms_hook {
                    // SAFETY: `h` was returned by `SetWindowsHookExW` on this thread.
                    let _ = unsafe { UnhookWindowsHookEx(h) };
                }
                run_bg.store(false, Ordering::SeqCst);
            })
            .ok();

        Self {
            thread_id,
            running,
            join: Mutex::new(handle),
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    pub fn start_recording<F>(&self, flags: MacroRecorderFlags, on_finished: F)
    where
        F: Fn(Vec<MacroEvent>) + Send + Sync + 'static,
    {
        let state = hook_state();
        if let Ok(mut cb) = state.on_recording_finished.lock() {
            *cb = Some(Box::new(on_finished));
        }
        if let Ok(mut rec) = state.recorder.lock() {
            rec.start(flags);
        }
    }

    pub fn stop_recording(&self) -> Vec<MacroEvent> {
        let state = hook_state();
        if let Ok(mut cb) = state.on_recording_finished.lock() {
            *cb = None;
        }
        state
            .recorder
            .lock()
            .map(|mut rec| rec.stop())
            .unwrap_or_default()
    }

    pub fn is_recording(&self) -> bool {
        hook_state()
            .recorder
            .lock()
            .map(|rec| rec.is_recording())
            .unwrap_or(false)
    }

    pub fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
        let tid = self.thread_id.load(Ordering::SeqCst);
        if tid != 0 {
            // SAFETY: Posting `WM_QUIT` cleanly exits `GetMessageW` on the hook thread.
            let _ = unsafe { PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
        if let Ok(mut guard) = self.join.lock()
            && let Some(handle) = guard.take()
        {
            let _ = handle.join();
        }
        if let Ok(mut guard) = hook_state().controller.lock() {
            *guard = None;
        }
    }
}

impl Drop for MacroHookRuntime {
    fn drop(&mut self) {
        self.stop();
    }
}

unsafe extern "system" fn keyboard_hook_proc(
    n_code: i32,
    w_param: WPARAM,
    l_param: LPARAM,
) -> LRESULT {
    if n_code >= 0 && l_param.0 != 0 {
        // SAFETY: When `n_code >= 0` in `WH_KEYBOARD_LL`, `l_param` points to `KBDLLHOOKSTRUCT`.
        let kb = unsafe { &*(l_param.0 as *const KBDLLHOOKSTRUCT) };
        let injected = (kb.flags.0 & LLKHF_INJECTED) != 0 || kb.dwExtraInfo == MAGIC_EXTRA_INFO;
        if !injected {
            let msg = w_param.0 as u32;
            let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;

            if is_down || is_up {
                let state = hook_state();

                // 1. Recording path takes precedence over macro trigger playback.
                let mut recording_handled = false;
                let mut finished_events: Option<Vec<MacroEvent>> = None;
                if let Ok(mut rec) = state.recorder.lock()
                    && rec.is_recording()
                {
                    recording_handled = true;
                    let stopped_by_esc = rec.feed_keyboard(kb.vkCode, is_down, kb.time);
                    if stopped_by_esc {
                        finished_events = Some(rec.stop());
                    }
                }
                if let Some(events) = finished_events {
                    let cb = state
                        .on_recording_finished
                        .lock()
                        .ok()
                        .and_then(|mut g| g.take());
                    if let Some(cb) = cb {
                        std::thread::spawn(move || cb(events));
                    }
                    // Suppress Escape key that ended recording
                    return LRESULT(1);
                }

                // 2. Live trigger + interrupt path when not recording.
                if !recording_handled
                    && is_down
                    && let Ok(guard) = state.controller.lock()
                    && let Some(ref ctrl) = *guard
                {
                    ctrl.interrupt_if_needed(0, kb.dwExtraInfo);
                    if ctrl.try_trigger_hotkey(u64::from(kb.vkCode)) {
                        return LRESULT(1);
                    }
                }
            }
        }
    }
    // SAFETY: Standard Win32 hook chain pass-through.
    unsafe { CallNextHookEx(None, n_code, w_param, l_param) }
}

unsafe extern "system" fn mouse_hook_proc(
    n_code: i32,
    w_param: WPARAM,
    l_param: LPARAM,
) -> LRESULT {
    if n_code >= 0 && l_param.0 != 0 {
        // SAFETY: When `n_code >= 0` in `WH_MOUSE_LL`, `l_param` points to `MSLLHOOKSTRUCT`.
        let ms = unsafe { &*(l_param.0 as *const MSLLHOOKSTRUCT) };
        let injected = (ms.flags & LLMHF_INJECTED) != 0 || ms.dwExtraInfo == MAGIC_EXTRA_INFO;
        if !injected
            && let Ok(mut rec) = hook_state().recorder.lock()
            && rec.is_recording()
        {
            let msg = w_param.0 as u32;
            let mapped = match msg {
                WM_MOUSEMOVE => Some((MacroDirection::Move, 0u32)),
                WM_LBUTTONDOWN => Some((MacroDirection::Down, 1u32)),
                WM_LBUTTONUP => Some((MacroDirection::Up, 1u32)),
                WM_RBUTTONDOWN => Some((MacroDirection::Down, 2u32)),
                WM_RBUTTONUP => Some((MacroDirection::Up, 2u32)),
                WM_MBUTTONDOWN => Some((MacroDirection::Down, 3u32)),
                WM_MBUTTONUP => Some((MacroDirection::Up, 3u32)),
                WM_XBUTTONDOWN => Some((MacroDirection::Down, ms.mouseData)),
                WM_XBUTTONUP => Some((MacroDirection::Up, ms.mouseData)),
                WM_MOUSEWHEEL => {
                    let delta = ((ms.mouseData >> 16) as u16) as i16 as i32 as u32;
                    Some((MacroDirection::Wheel, delta))
                }
                WM_MOUSEHWHEEL => {
                    let delta = ((ms.mouseData >> 16) as u16) as i16 as i32 as u32;
                    Some((MacroDirection::HorizontalWheel, delta))
                }
                _ => None,
            };
            if let Some((dir, key)) = mapped {
                rec.feed_mouse(dir, key, ms.pt.x, ms.pt.y, ms.time);
            }
        }
    }
    // SAFETY: Standard Win32 hook chain pass-through.
    unsafe { CallNextHookEx(None, n_code, w_param, l_param) }
}
