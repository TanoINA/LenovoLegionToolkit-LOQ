//! Native Win32 shell integration for `llt-ui`:
//! - Single-instance Mutex + AutoReset Event (`LenovoLegionToolkit_{Mutex,Event}_6efcc882-...`)
//! - System Tray icon (`Shell_NotifyIconW`, `NOTIFYICONDATAW`, `TaskbarCreated` auto-restore, popup menu)
//! - Click-through OSD overlay flags (`WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`) + `HWND_TOPMOST` Z-band escalation
//! - Windows Efficiency Mode (`IDLE_PRIORITY_CLASS` + `ProcessPowerThrottling`)
//! - Debug console attach/alloc & Explorer folder/URL launcher.

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use tracing::{debug, warn};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT,
    POINT, RECT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, GetCurrentProcess, IDLE_PRIORITY_CLASS,
    INFINITE, NORMAL_PRIORITY_CLASS, OpenEventW, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
    ProcessPowerThrottling, SetEvent, SetPriorityClass, SetProcessInformation,
    WaitForMultipleObjects,
};
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION,
    NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GWL_EXSTYLE, GWLP_USERDATA, GetCursorPos, GetMessageW, GetSystemMetrics,
    GetWindowLongPtrW, GetWindowRect, HTCAPTION, HWND_TOPMOST, IDI_APPLICATION, LoadIconW,
    MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOWNORMAL, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SendMessageW, SetForegroundWindow, SetWindowLongPtrW,
    SetWindowPos, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, TrackPopupMenu, TranslateMessage,
    WINDOW_EX_STYLE, WM_CLOSE, WM_DESTROY, WM_LBUTTONUP, WM_NCLBUTTONDOWN, WM_NULL, WM_RBUTTONUP,
    WM_USER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    WS_OVERLAPPED,
};
use windows::core::PCWSTR;

pub const SINGLE_INSTANCE_MUTEX_NAME: &str =
    "LenovoLegionToolkit_Mutex_6efcc882-924c-4cbc-8fec-f45c25696f98";
pub const SINGLE_INSTANCE_EVENT_NAME: &str =
    "LenovoLegionToolkit_Event_6efcc882-924c-4cbc-8fec-f45c25696f98";
pub const WM_TRAY_CALLBACK: u32 = WM_USER + 1069;

const CMD_OPEN: usize = 1001;
const CMD_CLOSE: usize = 1002;
const CMD_NAV_BASE: usize = 2000;
const CMD_QUICK_ACTION_BASE: usize = 3000;

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------------------------------------------------------------------------
// Single-Instance Guard
// ---------------------------------------------------------------------------

pub struct SingleInstanceGuard {
    mutex: HANDLE,
    wake_event: HANDLE,
    stop_event: HANDLE,
    watcher: Option<JoinHandle<()>>,
}

// SAFETY: Win32 synchronization handles are kernel objects safe to close from any thread.
unsafe impl Send for SingleInstanceGuard {}

pub enum SingleInstanceOutcome {
    Primary(SingleInstanceGuard),
    SecondarySignaled,
}

impl SingleInstanceGuard {
    /// Acquires the exact single-instance mutex matching `App.xaml.cs`.
    /// If another instance is already running, signals its wake event and returns `SecondarySignaled`.
    pub fn acquire(
        on_activate: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<SingleInstanceOutcome, String> {
        let mutex_name = to_wide_null(SINGLE_INSTANCE_MUTEX_NAME);
        // SAFETY: Valid NUL-terminated mutex name.
        let mutex = unsafe { CreateMutexW(None, true, PCWSTR(mutex_name.as_ptr())) }
            .map_err(|e| format!("CreateMutexW failed: {e}"))?;
        // SAFETY: Query last error immediately after CreateMutexW.
        let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;

        let event_name = to_wide_null(SINGLE_INSTANCE_EVENT_NAME);
        if already_exists {
            // SAFETY: Close duplicate mutex handle.
            let _ = unsafe { CloseHandle(mutex) };
            // SAFETY: Signal existing instance's AutoReset event to restore its window.
            if let Ok(evt) =
                unsafe { OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(event_name.as_ptr())) }
            {
                let _ = unsafe { SetEvent(evt) };
                let _ = unsafe { CloseHandle(evt) };
            }
            return Ok(SingleInstanceOutcome::SecondarySignaled);
        }

        // SAFETY: Create named AutoReset wake event and anonymous manual-reset stop event.
        let wake_event = unsafe { CreateEventW(None, false, false, PCWSTR(event_name.as_ptr())) }
            .map_err(|e| format!("CreateEventW(wake) failed: {e}"))?;
        let stop_event = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }
            .map_err(|e| format!("CreateEventW(stop) failed: {e}"))?;

        let wake_raw = wake_event.0 as usize;
        let stop_raw = stop_event.0 as usize;
        let watcher = thread::spawn(move || {
            let handles = [
                HANDLE(wake_raw as *mut c_void),
                HANDLE(stop_raw as *mut c_void),
            ];
            loop {
                // SAFETY: Both handles remain valid until `SingleInstanceGuard::drop` joins this thread.
                let wait = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
                if wait.0 == 0 {
                    on_activate();
                } else {
                    break;
                }
            }
        });

        Ok(SingleInstanceOutcome::Primary(Self {
            mutex,
            wake_event,
            stop_event,
            watcher: Some(watcher),
        }))
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.stop_event.is_invalid() {
            // SAFETY: Signals watcher thread to break cleanly.
            let _ = unsafe { SetEvent(self.stop_event) };
        }
        if let Some(h) = self.watcher.take() {
            let _ = h.join();
        }
        for handle in [self.stop_event, self.wake_event, self.mutex] {
            if !handle.is_invalid() {
                // SAFETY: Handle owned exclusively by this guard.
                let _ = unsafe { CloseHandle(handle) };
            }
        }
    }
}

// ---------------------------------------------------------------------------
// OSD Click-Through & Z-Band Escalation
// ---------------------------------------------------------------------------

/// Applies exact OSD Win32 extended styles (`WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED`
/// plus `WS_EX_TRANSPARENT` when `is_locked == true`) and escalates Z-order to `HWND_TOPMOST`.
pub fn apply_osd_window_styles(hwnd_raw: isize, is_locked: bool) -> Result<(), String> {
    if hwnd_raw == 0 {
        return Err("null HWND".to_string());
    }
    let hwnd = HWND(hwnd_raw as *mut c_void);
    // SAFETY: Valid Win32 HWND.
    let current = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    let base = (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED).0;
    let mut next = current | base;
    if is_locked {
        next |= WS_EX_TRANSPARENT.0;
    } else {
        next &= !WS_EX_TRANSPARENT.0;
    }
    // SAFETY: Updating extended window styles on caller-owned OSD window.
    let _ = unsafe { SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next as isize) };
    escalate_z_band(hwnd_raw)
}

/// Escalates window Z-order to `HWND_TOPMOST` without activating or moving (`OsdWindowBase.EscalateZBand`).
pub fn escalate_z_band(hwnd_raw: isize) -> Result<(), String> {
    if hwnd_raw == 0 {
        return Err("null HWND".to_string());
    }
    let hwnd = HWND(hwnd_raw as *mut c_void);
    // SAFETY: Standard Win32 topmost Z-order escalation without activation.
    unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        )
    }
    .map_err(|e| format!("SetWindowPos(HWND_TOPMOST) failed: {e}"))
}

/// Initiates native Win32 caption-drag on a frameless OSD window when unlocked.
pub fn start_window_drag(hwnd_raw: isize) {
    if hwnd_raw == 0 {
        return;
    }
    let hwnd = HWND(hwnd_raw as *mut c_void);
    // SAFETY: Standard Win32 frameless drag pattern (`ReleaseCapture` + `WM_NCLBUTTONDOWN`/`HTCAPTION`).
    unsafe {
        let _ = ReleaseCapture();
        let _ = SendMessageW(
            hwnd,
            WM_NCLBUTTONDOWN,
            Some(WPARAM(HTCAPTION as usize)),
            Some(LPARAM(0)),
        );
    }
}

/// Returns the current screen `(x, y)` origin of a Win32 window.
pub fn get_window_origin(hwnd_raw: isize) -> Option<(i32, i32)> {
    if hwnd_raw == 0 {
        return None;
    }
    let hwnd = HWND(hwnd_raw as *mut c_void);
    let mut rect = RECT::default();
    // SAFETY: Valid HWND and output `RECT`.
    unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
    Some((rect.left, rect.top))
}

/// Returns the primary display dimensions `(width, height)` in pixels.
pub fn get_primary_screen_size() -> (i32, i32) {
    // SAFETY: Standard Win32 metric queries.
    let w = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(1);
    let h = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(1);
    (w, h)
}

/// Moves a Win32 window to `(x, y)` without resizing or activating it.
pub fn set_window_origin(hwnd_raw: isize, x: i32, y: i32) {
    if hwnd_raw == 0 {
        return;
    }
    let hwnd = HWND(hwnd_raw as *mut c_void);
    // SAFETY: Valid HWND moving to saved OSD screen coordinates.
    let _ = unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE,
        )
    };
}

// ---------------------------------------------------------------------------
// Windows Efficiency Mode & Shell Launchers
// ---------------------------------------------------------------------------

/// Toggles Windows 11 Efficiency Mode (EcoQoS + Idle priority) when hidden/minimized to tray.
pub fn set_efficiency_mode(enabled: bool) {
    // SAFETY: `GetCurrentProcess` returns pseudo-handle valid for the current process.
    let proc = unsafe { GetCurrentProcess() };
    let priority = if enabled {
        IDLE_PRIORITY_CLASS
    } else {
        NORMAL_PRIORITY_CLASS
    };
    let _ = unsafe { SetPriorityClass(proc, priority) };

    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: if enabled {
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED
        } else {
            0
        },
    };
    // SAFETY: Properly sized `PROCESS_POWER_THROTTLING_STATE`.
    let _ = unsafe {
        SetProcessInformation(
            proc,
            ProcessPowerThrottling,
            (&state as *const PROCESS_POWER_THROTTLING_STATE).cast(),
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    };
}

/// Opens a folder, file, or URL via Win32 `ShellExecuteW`.
pub fn open_shell_target(target: &str) {
    let verb = to_wide_null("open");
    let file = to_wide_null(target);
    // SAFETY: Valid NUL-terminated UTF-16 verb and target.
    let _ = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
}

// ---------------------------------------------------------------------------
// Win32 System Tray Host (`Shell_NotifyIconW`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayAction {
    Open,
    Navigate(usize),
    RunQuickAction(String),
    Quit,
}

#[derive(Debug, Clone)]
pub struct TrayMenuSpec {
    pub quick_actions: Vec<(String, String)>, // (id, display_name)
    pub nav_items: Vec<(usize, String)>,      // (page_index, label)
    pub open_label: String,
    pub close_label: String,
}

impl Default for TrayMenuSpec {
    fn default() -> Self {
        Self {
            quick_actions: Vec::new(),
            nav_items: vec![
                (0, "Dashboard".to_string()),
                (1, "Keyboard".to_string()),
                (2, "Battery".to_string()),
                (3, "Automation".to_string()),
                (4, "Macro".to_string()),
                (5, "Packages".to_string()),
                (6, "Pluto Scripts".to_string()),
                (7, "Settings".to_string()),
            ],
            open_label: "Open".to_string(),
            close_label: "Close".to_string(),
        }
    }
}

struct TrayWindowCtx {
    tooltip: String,
    taskbar_created_msg: u32,
    menu_spec: Arc<Mutex<TrayMenuSpec>>,
    on_action: Arc<dyn Fn(TrayAction) + Send + Sync>,
}

pub struct TrayIconHost {
    hwnd: Arc<Mutex<isize>>,
    menu_spec: Arc<Mutex<TrayMenuSpec>>,
    stopped: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl TrayIconHost {
    pub fn start(
        tooltip: String,
        initial_menu: TrayMenuSpec,
        on_action: Arc<dyn Fn(TrayAction) + Send + Sync>,
    ) -> Self {
        let hwnd_slot = Arc::new(Mutex::new(0isize));
        let menu_spec = Arc::new(Mutex::new(initial_menu));
        let stopped = Arc::new(AtomicBool::new(false));

        let hwnd_clone = Arc::clone(&hwnd_slot);
        let menu_clone = Arc::clone(&menu_spec);
        let stopped_clone = Arc::clone(&stopped);

        let thread = thread::spawn(move || {
            run_tray_message_loop(tooltip, hwnd_clone, menu_clone, stopped_clone, on_action);
        });

        Self {
            hwnd: hwnd_slot,
            menu_spec,
            stopped,
            thread: Some(thread),
        }
    }

    pub fn update_menu(&self, spec: TrayMenuSpec) {
        if let Ok(mut guard) = self.menu_spec.lock() {
            *guard = spec;
        }
    }

    pub fn stop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        if let Ok(guard) = self.hwnd.lock()
            && *guard != 0
        {
            let hwnd = HWND(*guard as *mut c_void);
            // SAFETY: Post `WM_CLOSE` so `tray_wnd_proc` calls `DestroyWindow` on the owning thread.
            let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for TrayIconHost {
    fn drop(&mut self) {
        self.stop();
    }
}

fn build_notify_icon_data(hwnd: HWND, tooltip: &str) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
        uCallbackMessage: WM_TRAY_CALLBACK,
        ..Default::default()
    };
    // SAFETY: Load embedded application icon resource ID 1 first, falling back to `IDI_APPLICATION`.
    let hinst: Option<HINSTANCE> = unsafe { GetModuleHandleW(PCWSTR::null()) }
        .ok()
        .map(HINSTANCE::from);
    if let Some(icon) = hinst
        .and_then(|inst| {
            let res_id = PCWSTR(std::ptr::without_provenance::<u16>(1));
            unsafe { LoadIconW(Some(inst), res_id) }.ok()
        })
        .or_else(|| unsafe { LoadIconW(None, IDI_APPLICATION) }.ok())
    {
        nid.hIcon = icon;
    }
    let tip_wide: Vec<u16> = tooltip.encode_utf16().collect();
    let max_len = nid.szTip.len().saturating_sub(1);
    let copy_len = tip_wide.len().min(max_len);
    nid.szTip[..copy_len].copy_from_slice(&tip_wide[..copy_len]);
    nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    nid
}

fn add_tray_icon(hwnd: HWND, tooltip: &str) {
    let nid = build_notify_icon_data(hwnd, tooltip);
    // SAFETY: `nid.cbSize` is exact `size_of::<NOTIFYICONDATAW>()`.
    let _ = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) };
    let _ = unsafe { Shell_NotifyIconW(NIM_SETVERSION, &nid) };
}

fn remove_tray_icon(hwnd: HWND) {
    let nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    };
    // SAFETY: Removes tray icon previously added for `(hwnd, 1)`.
    let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) };
}

fn show_tray_context_menu(hwnd: HWND, ctx: &TrayWindowCtx) {
    let spec = ctx.menu_spec.lock().map(|g| g.clone()).unwrap_or_default();

    // SAFETY: Standard Win32 popup menu construction.
    let Ok(hmenu) = (unsafe { CreatePopupMenu() }) else {
        return;
    };

    if !spec.quick_actions.is_empty() {
        for (i, (_id, name)) in spec.quick_actions.iter().enumerate() {
            let label = to_wide_null(name);
            let _ = unsafe {
                AppendMenuW(
                    hmenu,
                    MF_STRING,
                    CMD_QUICK_ACTION_BASE + i,
                    PCWSTR(label.as_ptr()),
                )
            };
        }
        let _ = unsafe { AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null()) };
    }

    for (page_idx, label_str) in &spec.nav_items {
        let label = to_wide_null(label_str);
        let _ = unsafe {
            AppendMenuW(
                hmenu,
                MF_STRING,
                CMD_NAV_BASE + *page_idx,
                PCWSTR(label.as_ptr()),
            )
        };
    }

    let _ = unsafe { AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null()) };
    let open_w = to_wide_null(&spec.open_label);
    let close_w = to_wide_null(&spec.close_label);
    let _ = unsafe { AppendMenuW(hmenu, MF_STRING, CMD_OPEN, PCWSTR(open_w.as_ptr())) };
    let _ = unsafe { AppendMenuW(hmenu, MF_STRING, CMD_CLOSE, PCWSTR(close_w.as_ptr())) };

    let mut pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pt) };
    let _ = unsafe { SetForegroundWindow(hwnd) };
    let selected = unsafe {
        TrackPopupMenu(
            hmenu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD,
            pt.x,
            pt.y,
            Some(0),
            hwnd,
            None,
        )
    };
    let _ = unsafe { PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0)) };
    let _ = unsafe { DestroyMenu(hmenu) };

    let cmd = selected.0 as usize;
    if cmd == CMD_OPEN {
        (ctx.on_action)(TrayAction::Open);
    } else if cmd == CMD_CLOSE {
        (ctx.on_action)(TrayAction::Quit);
    } else if cmd >= CMD_QUICK_ACTION_BASE {
        let idx = cmd - CMD_QUICK_ACTION_BASE;
        if let Some((id, _)) = spec.quick_actions.get(idx) {
            (ctx.on_action)(TrayAction::RunQuickAction(id.clone()));
        }
    } else if cmd >= CMD_NAV_BASE {
        (ctx.on_action)(TrayAction::Navigate(cmd - CMD_NAV_BASE));
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: Retrieve `TrayWindowCtx` pointer stored in `GWLP_USERDATA`.
    let ctx_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const TrayWindowCtx;
    if !ctx_ptr.is_null() {
        // SAFETY: `TrayWindowCtx` outlives the message loop on this thread.
        let ctx = unsafe { &*ctx_ptr };
        if msg == ctx.taskbar_created_msg && msg != 0 {
            add_tray_icon(hwnd, &ctx.tooltip);
            return LRESULT(0);
        }
        if msg == WM_TRAY_CALLBACK {
            let low = (lparam.0 & 0xFFFF) as u32;
            if low == WM_LBUTTONUP {
                (ctx.on_action)(TrayAction::Open);
                return LRESULT(0);
            } else if low == WM_RBUTTONUP {
                show_tray_context_menu(hwnd, ctx);
                return LRESULT(0);
            }
        }
    }

    if msg == WM_CLOSE {
        // SAFETY: Destroy window cleanly on its owning thread, triggering `WM_DESTROY` once.
        let _ = unsafe { DestroyWindow(hwnd) };
        return LRESULT(0);
    }

    if msg == WM_DESTROY {
        remove_tray_icon(hwnd);
        // SAFETY: Exit this dedicated tray thread message loop.
        unsafe { PostQuitMessage(0) };
        return LRESULT(0);
    }
    // SAFETY: Standard Win32 default window procedure.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn run_tray_message_loop(
    tooltip: String,
    hwnd_slot: Arc<Mutex<isize>>,
    menu_spec: Arc<Mutex<TrayMenuSpec>>,
    stopped: Arc<AtomicBool>,
    on_action: Arc<dyn Fn(TrayAction) + Send + Sync>,
) {
    if stopped.load(Ordering::Acquire) {
        return;
    }
    let class_name = to_wide_null("LLT_Rust_TrayHost_Class");
    // SAFETY: Module handle for current executable.
    let hinst: HINSTANCE = unsafe { GetModuleHandleW(PCWSTR::null()) }
        .map(HINSTANCE::from)
        .unwrap_or_default();

    let wc = WNDCLASSW {
        lpfnWndProc: Some(tray_wnd_proc),
        hInstance: hinst,
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    // SAFETY: Valid window class registration (idempotent if already registered).
    let _ = unsafe { RegisterClassW(&wc) };

    let title = to_wide_null("Lenovo Legion Toolkit Tray");
    // SAFETY: Creates hidden message window to receive tray & TaskbarCreated broadcasts.
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinst),
            None,
        )
    }) else {
        warn!("Failed to create hidden Win32 tray window");
        return;
    };

    let taskbar_msg_w = to_wide_null("TaskbarCreated");
    // SAFETY: Registers shell taskbar restart broadcast message.
    let taskbar_created_msg = unsafe { RegisterWindowMessageW(PCWSTR(taskbar_msg_w.as_ptr())) };

    let ctx = Box::new(TrayWindowCtx {
        tooltip: tooltip.clone(),
        taskbar_created_msg,
        menu_spec,
        on_action,
    });
    let ctx_ptr = Box::into_raw(ctx);
    // SAFETY: Store owned context pointer in `GWLP_USERDATA`; reclaimed after message loop exits.
    let _ = unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, ctx_ptr as isize) };

    if let Ok(mut slot) = hwnd_slot.lock() {
        *slot = hwnd.0 as isize;
    }

    add_tray_icon(hwnd, &tooltip);
    debug!("Win32 tray icon registered");

    let mut msg = MSG::default();
    // SAFETY: Standard Win32 message pump for dedicated tray thread.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        let _ = unsafe { TranslateMessage(&msg) };
        let _ = unsafe { DispatchMessageW(&msg) };
    }

    if let Ok(mut slot) = hwnd_slot.lock() {
        *slot = 0;
    }
    let _ = unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
    // SAFETY: Reclaim `TrayWindowCtx` after `DestroyWindow` / `WM_DESTROY` finished.
    let _ = unsafe { Box::from_raw(ctx_ptr) };
}

#[cfg(test)]
#[allow(clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn win32_notify_icon_data_abi_size_matches_x64_unicode_spec() {
        // Native Windows x64 `NOTIFYICONDATAW` (with `guidItem` + `hBalloonIcon`) is 976 bytes.
        assert_eq!(size_of::<NOTIFYICONDATAW>(), 976);
        let nid = build_notify_icon_data(HWND::default(), "Lenovo Legion Toolkit");
        assert_eq!(nid.cbSize, 976);
        assert_eq!(nid.uCallbackMessage, WM_TRAY_CALLBACK);
    }

    #[test]
    fn process_power_throttling_abi_size_matches_windows_spec() {
        assert_eq!(size_of::<PROCESS_POWER_THROTTLING_STATE>(), 12);
    }
}
