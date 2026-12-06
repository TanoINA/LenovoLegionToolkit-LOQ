//! Native Win32 ETW FPS & frametime tracker (`FpsSensorController` + `LLT.PresentMonFps` parity).
//!
//! Subscribes directly to `Microsoft-Windows-DxgKrnl` (`802ec45a-1e99-4b83-9920-87c98277ba9d`,
//! level `Informational (4)`, keyword `0x1`, Event ID `184` `Present_Info`) via `advapi32` ETW
//! without requiring any `.NET` or external `PresentMonFps.dll` binary.

use std::ffi::c_void;
use std::mem::size_of;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tracing::{debug, warn};
use uuid::Uuid;
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HWND, WIN32_ERROR};
use windows::Win32::System::Diagnostics::Etw::{
    CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, EVENT_CONTROL_CODE_ENABLE_PROVIDER,
    EVENT_RECORD, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES,
    EVENT_TRACE_REAL_TIME_MODE, EnableTraceEx2, OpenTraceW, PROCESS_TRACE_MODE_EVENT_RECORD,
    PROCESS_TRACE_MODE_REAL_TIME, PROCESSTRACE_HANDLE, ProcessTrace, QueryAllTracesW, StartTraceW,
    WNODE_FLAG_TRACED_GUID,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use windows::core::{GUID, PCWSTR, PWSTR};

/// `Microsoft-Windows-DxgKrnl` ETW provider GUID (`802ec45a-1e99-4b83-9920-87c98277ba9d`).
pub const DXGKRNL_PROVIDER_GUID: GUID = GUID::from_u128(0x802ec45a_1e99_4b83_9920_87c98277ba9d);
pub const DXGKRNL_PRESENT_EVENT_ID: u16 = 184;
pub const DXGKRNL_BASE_KEYWORD: u64 = 0x1;
pub const TRACE_LEVEL_INFORMATION: u8 = 4;
pub const SESSION_PREFIX: &str = "PresentMon-FpsInspector-";

pub const FPS_SAMPLE_COUNT: usize = 500;
const TICKS_PER_MS: f64 = 10_000.0;
const TICKS_PER_SEC: f64 = 10_000_000.0;

/// Exact 25-entry process blacklist matching `FpsSensorController.InitializeBlacklist()`.
pub const DEFAULT_PROCESS_BLACKLIST: &[&str] = &[
    "explorer",
    "taskmgr",
    "ApplicationFrameHost",
    "System",
    "svchost",
    "csrss",
    "wininit",
    "services",
    "lsass",
    "winlogon",
    "smss",
    "spoolsv",
    "SearchIndexer",
    "SearchUI",
    "RuntimeBroker",
    "dwm",
    "ctfmon",
    "audiodg",
    "fontdrvhost",
    "taskhost",
    "conhost",
    "sihost",
    "StartMenuExperienceHost",
    "ShellExperienceHost",
    "Lenovo Legion Toolkit",
];

/// Formatted FPS telemetry payload matching `FpsSensorController.FpsData`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FpsData {
    pub fps: String,
    pub low_fps: String,
    pub frame_time: String,
}

impl Default for FpsData {
    fn default() -> Self {
        Self::empty()
    }
}

impl FpsData {
    pub fn empty() -> Self {
        Self {
            fps: "-1".to_string(),
            low_fps: "-1".to_string(),
            frame_time: "-1".to_string(),
        }
    }

    pub fn from_result(res: FpsResult) -> Self {
        Self {
            fps: format!("{:.0}", res.fps),
            low_fps: format!("{:.0}", res.one_percent_low_fps),
            frame_time: format!("{:.1}", res.frame_time_ms),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FpsResult {
    pub fps: f64,
    pub one_percent_low_fps: f64,
    pub frame_time_ms: f64,
}

/// Exact 500-frame ring-buffer calculator matching `PresentMonFps.FpsCalculator`.
#[derive(Debug, Clone)]
pub struct FpsCalculator {
    frame_times_ticks: [i64; FPS_SAMPLE_COUNT],
    index: usize,
    count: usize,
    last_timestamp_ticks: i64,
    pub fps: f64,
    pub one_percent_low_fps: f64,
    pub frame_time_ms: f64,
}

impl Default for FpsCalculator {
    fn default() -> Self {
        Self::new()
    }
}

impl FpsCalculator {
    pub fn new() -> Self {
        Self {
            frame_times_ticks: [0; FPS_SAMPLE_COUNT],
            index: 0,
            count: 0,
            last_timestamp_ticks: 0,
            fps: 0.0,
            one_percent_low_fps: 0.0,
            frame_time_ms: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.frame_times_ticks.fill(0);
        self.index = 0;
        self.count = 0;
        self.last_timestamp_ticks = 0;
        self.fps = 0.0;
        self.one_percent_low_fps = 0.0;
        self.frame_time_ms = 0.0;
    }

    /// Feeds one `Present_Info` timestamp (in 100ns ticks).
    /// Returns `Some(FpsResult)` once `fps > 0 && frame_time_ms > 0 && one_percent_low_fps > 0`
    /// (matching `FpsInspector.TryCallback()` gate).
    pub fn push_timestamp_ticks(&mut self, timestamp_ticks: i64) -> Option<FpsResult> {
        if self.last_timestamp_ticks == 0 {
            self.last_timestamp_ticks = timestamp_ticks;
            return None;
        }
        let delta = timestamp_ticks.saturating_sub(self.last_timestamp_ticks);
        self.last_timestamp_ticks = timestamp_ticks;
        if delta <= 0 {
            return None;
        }

        self.frame_time_ms = (delta as f64) / TICKS_PER_MS;
        self.frame_times_ticks[self.index] = delta;
        self.index = (self.index + 1) % FPS_SAMPLE_COUNT;
        if self.count < FPS_SAMPLE_COUNT {
            self.count += 1;
        }

        if self.count >= 2 {
            let start = (self.index + FPS_SAMPLE_COUNT - self.count) % FPS_SAMPLE_COUNT;
            let mut total_ticks: i64 = 0;
            for i in 0..self.count {
                total_ticks = total_ticks
                    .saturating_add(self.frame_times_ticks[(start + i) % FPS_SAMPLE_COUNT]);
            }
            let total_secs = (total_ticks as f64) / TICKS_PER_SEC;
            if total_secs > 0.0 {
                self.fps = ((self.count - 1) as f64) / total_secs;
            }
        }

        if self.count == FPS_SAMPLE_COUNT {
            self.recalculate_one_percent_low();
        }

        if self.fps > 0.0 && self.frame_time_ms > 0.0 && self.one_percent_low_fps > 0.0 {
            Some(FpsResult {
                fps: self.fps,
                one_percent_low_fps: self.one_percent_low_fps,
                frame_time_ms: self.frame_time_ms,
            })
        } else {
            None
        }
    }

    fn recalculate_one_percent_low(&mut self) {
        let mut valid: Vec<f64> = self
            .frame_times_ticks
            .iter()
            .filter_map(|&t| {
                if t > 0 {
                    Some(TICKS_PER_SEC / (t as f64))
                } else {
                    None
                }
            })
            .collect();
        if valid.is_empty() {
            return;
        }
        valid.sort_by(|a, b| a.total_cmp(b));
        let low_count = ((valid.len() as f64) * 0.01) as usize;
        let low_count = low_count.max(1).min(valid.len());
        let sum: f64 = valid[..low_count].iter().sum();
        self.one_percent_low_fps = sum / (low_count as f64);
    }
}

pub fn is_process_blacklisted(process_name: &str, blacklist: &[String]) -> bool {
    let stem = process_name
        .strip_suffix(".exe")
        .or_else(|| process_name.strip_suffix(".EXE"))
        .unwrap_or(process_name);
    blacklist.iter().any(|b| b.eq_ignore_ascii_case(stem))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForegroundProcess {
    pub pid: u32,
    pub name: String,
}

/// Queries the foreground window's owning process, skipping PID `0`/`4` and blacklisted names.
pub fn get_foreground_process(blacklist: &[String]) -> Option<ForegroundProcess> {
    // SAFETY: Standard Win32 query returning current foreground HWND (may be null).
    let hwnd: HWND = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return None;
    }
    let mut pid = 0u32;
    // SAFETY: Valid HWND and out pointer.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 || pid == 4 {
        return None;
    }
    let name = query_process_stem_name(pid)?;
    if name.is_empty() || is_process_blacklisted(&name, blacklist) {
        return None;
    }
    Some(ForegroundProcess { pid, name })
}

fn query_process_stem_name(pid: u32) -> Option<String> {
    // SAFETY: Query-only limited handle for process image name lookup.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buf = [0u16; 512];
    let mut len = buf.len() as u32;
    // SAFETY: Valid process handle and UTF-16 buffer.
    let ok = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    }
    .is_ok();
    // SAFETY: Close opened process handle.
    let _ = unsafe { CloseHandle(handle) };
    if !ok || len == 0 {
        return None;
    }
    let full = String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]);
    Path::new(&full)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_string())
}

// ---------------------------------------------------------------------------
// Native Win32 ETW Session (`Microsoft-Windows-DxgKrnl` Event ID 184)
// ---------------------------------------------------------------------------

const PROP_EXTRA_BYTES: usize = 1024;
const PROP_TOTAL_BYTES: usize = size_of::<EVENT_TRACE_PROPERTIES>() + PROP_EXTRA_BYTES;

fn alloc_trace_properties() -> Vec<u8> {
    let mut buf = vec![0u8; PROP_TOTAL_BYTES];
    // SAFETY: `buf` is at least `size_of::<EVENT_TRACE_PROPERTIES>()` bytes and zeroed.
    let props = unsafe { &mut *(buf.as_mut_ptr().cast::<EVENT_TRACE_PROPERTIES>()) };
    props.Wnode.BufferSize = PROP_TOTAL_BYTES as u32;
    props.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    props.Wnode.ClientContext = 2; // SystemTime (100ns FILETIME ticks, matches .NET ticks scale)
    props.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
    props.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
    buf
}

/// Stops any orphaned `"PresentMon-FpsInspector-*"` ETW sessions left behind by crashed runs.
pub fn cleanup_orphaned_etw_sessions() {
    const MAX_SESSIONS: usize = 64;
    let mut buffers: Vec<Vec<u8>> = (0..MAX_SESSIONS)
        .map(|_| alloc_trace_properties())
        .collect();
    let mut ptrs: Vec<*mut EVENT_TRACE_PROPERTIES> = buffers
        .iter_mut()
        .map(|b| b.as_mut_ptr().cast::<EVENT_TRACE_PROPERTIES>())
        .collect();
    let mut count = 0u32;

    // SAFETY: `ptrs` holds 64 valid `EVENT_TRACE_PROPERTIES` buffers sized `PROP_TOTAL_BYTES`.
    let rc = unsafe { QueryAllTracesW(&mut ptrs, &mut count) };
    if rc != ERROR_SUCCESS {
        return;
    }
    let n = (count as usize).min(MAX_SESSIONS);
    for buf in buffers.iter().take(n) {
        // SAFETY: Buffer starts with `EVENT_TRACE_PROPERTIES`.
        let props = unsafe { &*(buf.as_ptr().cast::<EVENT_TRACE_PROPERTIES>()) };
        let offset = props.LoggerNameOffset as usize;
        if offset == 0 || offset >= buf.len() {
            continue;
        }
        let wide_slice: Vec<u16> = buf[offset..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&ch| ch != 0)
            .collect();
        let name = String::from_utf16_lossy(&wide_slice);
        if name.starts_with(SESSION_PREFIX) {
            let mut stop_buf = alloc_trace_properties();
            let stop_props = stop_buf.as_mut_ptr().cast::<EVENT_TRACE_PROPERTIES>();
            let name_w: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
            // SAFETY: Valid NUL-terminated session name and properties buffer.
            let _ = unsafe {
                ControlTraceW(
                    CONTROLTRACE_HANDLE { Value: 0 },
                    PCWSTR(name_w.as_ptr()),
                    stop_props,
                    EVENT_TRACE_CONTROL_STOP,
                )
            };
        }
    }
}

struct EtwCallbackCtx {
    target_pid: AtomicU32,
    calculator: Mutex<FpsCalculator>,
    latest: Mutex<FpsData>,
    on_update: Option<Arc<dyn Fn(FpsData) + Send + Sync>>,
}

unsafe extern "system" fn etw_event_record_callback(record: *mut EVENT_RECORD) {
    if record.is_null() {
        return;
    }
    // SAFETY: Pointer is provided by Windows `ProcessTrace` for the duration of the callback.
    let rec = unsafe { &*record };
    if rec.EventHeader.ProviderId != DXGKRNL_PROVIDER_GUID {
        return;
    }
    if rec.EventHeader.EventDescriptor.Id != DXGKRNL_PRESENT_EVENT_ID {
        return;
    }
    if rec.UserContext.is_null() {
        return;
    }
    // SAFETY: `UserContext` is the `&EtwCallbackCtx` pointer kept alive until `ProcessTrace` returns.
    let ctx = unsafe { &*(rec.UserContext.cast::<EtwCallbackCtx>()) };
    let target = ctx.target_pid.load(Ordering::Relaxed);
    if target == 0 || rec.EventHeader.ProcessId != target {
        return;
    }

    let ts = rec.EventHeader.TimeStamp;
    let maybe_result = ctx
        .calculator
        .lock()
        .ok()
        .and_then(|mut calc| calc.push_timestamp_ticks(ts));
    if let Some(res) = maybe_result {
        let data = FpsData::from_result(res);
        if let Ok(mut latest) = ctx.latest.lock() {
            *latest = data.clone();
        }
        if let Some(ref cb) = ctx.on_update {
            cb(data);
        }
    }
}

struct ActiveEtwSession {
    session_name: String,
    session_handle: CONTROLTRACE_HANDLE,
    trace_handle: PROCESSTRACE_HANDLE,
    thread: Option<JoinHandle<()>>,
}

impl ActiveEtwSession {
    fn start(target_pid: u32, ctx: Arc<EtwCallbackCtx>) -> Result<Self, String> {
        cleanup_orphaned_etw_sessions();

        let session_name = format!("{SESSION_PREFIX}{}", Uuid::new_v4());
        let name_w: Vec<u16> = session_name
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut props_buf = alloc_trace_properties();
        let props_ptr = props_buf.as_mut_ptr().cast::<EVENT_TRACE_PROPERTIES>();

        let mut session_handle = CONTROLTRACE_HANDLE::default();
        // SAFETY: Valid properties buffer and NUL-terminated session name.
        let rc = unsafe { StartTraceW(&mut session_handle, PCWSTR(name_w.as_ptr()), props_ptr) };
        if rc != ERROR_SUCCESS {
            return Err(format!("StartTraceW failed with {rc:?}"));
        }

        // Enable Microsoft-Windows-DxgKrnl (level 4, keyword 0x1)
        // SAFETY: Valid active session handle.
        let erc = unsafe {
            EnableTraceEx2(
                session_handle,
                &DXGKRNL_PROVIDER_GUID,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
                TRACE_LEVEL_INFORMATION,
                DXGKRNL_BASE_KEYWORD,
                0,
                0,
                None,
            )
        };
        if erc != ERROR_SUCCESS {
            let mut stop_buf = alloc_trace_properties();
            let _ = unsafe {
                ControlTraceW(
                    session_handle,
                    PCWSTR(name_w.as_ptr()),
                    stop_buf.as_mut_ptr().cast(),
                    EVENT_TRACE_CONTROL_STOP,
                )
            };
            return Err(format!("EnableTraceEx2 failed with {erc:?}"));
        }

        ctx.target_pid.store(target_pid, Ordering::Release);
        if let Ok(mut calc) = ctx.calculator.lock() {
            calc.reset();
        }

        let mut name_mut = name_w.clone();
        let mut logfile = EVENT_TRACE_LOGFILEW {
            LoggerName: PWSTR(name_mut.as_mut_ptr()),
            Context: Arc::as_ptr(&ctx).cast::<c_void>() as *mut c_void,
            ..Default::default()
        };
        logfile.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        logfile.Anonymous2.EventRecordCallback = Some(etw_event_record_callback);

        // SAFETY: `logfile` carries valid real-time logger name and callback pointer.
        let trace_handle = unsafe { OpenTraceW(&mut logfile) };
        if trace_handle.Value == u64::MAX {
            let mut stop_buf = alloc_trace_properties();
            let _ = unsafe {
                ControlTraceW(
                    session_handle,
                    PCWSTR(name_w.as_ptr()),
                    stop_buf.as_mut_ptr().cast(),
                    EVENT_TRACE_CONTROL_STOP,
                )
            };
            return Err("OpenTraceW returned INVALID_PROCESSTRACE_HANDLE".to_string());
        }

        let raw_val = trace_handle.Value;
        let thread = thread::spawn(move || {
            let _keep_ctx_alive = ctx;
            let handles = [PROCESSTRACE_HANDLE { Value: raw_val }];
            // SAFETY: Valid open trace handle; blocks until `ControlTraceW(STOP)` or `CloseTrace`.
            let rc: WIN32_ERROR = unsafe { ProcessTrace(&handles, None, None) };
            debug!("ETW ProcessTrace exited with {:?}", rc);
        });

        Ok(Self {
            session_name,
            session_handle,
            trace_handle,
            thread: Some(thread),
        })
    }

    fn stop(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        if self.session_handle.Value != 0 {
            let name_w: Vec<u16> = self
                .session_name
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let mut stop_buf = alloc_trace_properties();
            // SAFETY: Stop active ETW session to unblock `ProcessTrace`.
            let _ = unsafe {
                ControlTraceW(
                    self.session_handle,
                    PCWSTR(name_w.as_ptr()),
                    stop_buf.as_mut_ptr().cast(),
                    EVENT_TRACE_CONTROL_STOP,
                )
            };
            self.session_handle.Value = 0;
        }
        if self.trace_handle.Value != 0 && self.trace_handle.Value != u64::MAX {
            // SAFETY: Close trace consumer handle.
            let _ = unsafe { CloseTrace(self.trace_handle) };
            self.trace_handle.Value = 0;
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for ActiveEtwSession {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

// ---------------------------------------------------------------------------
// FpsSensorController (Foreground Watcher + ETW Lifecycle)
// ---------------------------------------------------------------------------

pub struct FpsSensorController {
    running: Arc<AtomicBool>,
    blacklist: Arc<Mutex<Vec<String>>>,
    ctx: Arc<EtwCallbackCtx>,
    watcher: Mutex<Option<JoinHandle<()>>>,
}

impl FpsSensorController {
    pub fn new(on_update: Option<Arc<dyn Fn(FpsData) + Send + Sync>>) -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            blacklist: Arc::new(Mutex::new(
                DEFAULT_PROCESS_BLACKLIST
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
            )),
            ctx: Arc::new(EtwCallbackCtx {
                target_pid: AtomicU32::new(0),
                calculator: Mutex::new(FpsCalculator::new()),
                latest: Mutex::new(FpsData::empty()),
                on_update,
            }),
            watcher: Mutex::new(None),
        }
    }

    pub fn current_data(&self) -> FpsData {
        self.ctx
            .latest
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    pub fn start_monitoring(&self) {
        if self.running.swap(true, Ordering::AcqRel) {
            return;
        }
        let running = Arc::clone(&self.running);
        let blacklist = Arc::clone(&self.blacklist);
        let ctx = Arc::clone(&self.ctx);

        let handle = thread::spawn(move || {
            let mut active_session: Option<ActiveEtwSession> = None;
            let mut last_pid: Option<u32> = None;

            while running.load(Ordering::Acquire) {
                let bl = blacklist.lock().map(|g| g.clone()).unwrap_or_default();
                let fg = get_foreground_process(&bl);

                match fg {
                    Some(proc) if Some(proc.pid) != last_pid => {
                        if let Some(sess) = active_session.take() {
                            sess.stop();
                        }
                        reset_fps_data(&ctx);
                        match ActiveEtwSession::start(proc.pid, Arc::clone(&ctx)) {
                            Ok(sess) => {
                                debug!("FPS ETW attached to {} (PID {})", proc.name, proc.pid);
                                active_session = Some(sess);
                                last_pid = Some(proc.pid);
                            }
                            Err(err) => {
                                warn!("FPS ETW session failed for PID {}: {}", proc.pid, err);
                                last_pid = None;
                            }
                        }
                    }
                    None if active_session.is_some() => {
                        if let Some(sess) = active_session.take() {
                            sess.stop();
                        }
                        reset_fps_data(&ctx);
                        last_pid = None;
                    }
                    _ => {}
                }

                // Responsive 1000ms poll split into 100ms slices for fast stop.
                for _ in 0..10 {
                    if !running.load(Ordering::Acquire) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            }

            if let Some(sess) = active_session.take() {
                sess.stop();
            }
            reset_fps_data(&ctx);
        });

        if let Ok(mut w) = self.watcher.lock() {
            *w = Some(handle);
        }
    }

    pub fn stop_monitoring(&self) {
        self.running.store(false, Ordering::Release);
        if let Ok(mut w) = self.watcher.lock()
            && let Some(handle) = w.take()
        {
            let _ = handle.join();
        }
    }
}

impl Drop for FpsSensorController {
    fn drop(&mut self) {
        self.stop_monitoring();
    }
}

fn reset_fps_data(ctx: &EtwCallbackCtx) {
    ctx.target_pid.store(0, Ordering::Release);
    if let Ok(mut calc) = ctx.calculator.lock() {
        calc.reset();
    }
    let empty = FpsData::empty();
    if let Ok(mut latest) = ctx.latest.lock() {
        *latest = empty.clone();
    }
    if let Some(ref cb) = ctx.on_update {
        cb(empty);
    }
}

#[cfg(test)]
#[allow(clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn fps_calculator_computes_exact_avg_frametime_and_1_percent_low() {
        let mut calc = FpsCalculator::new();
        let mut ts = 1_000_000_000i64;
        // First event seeds baseline
        assert!(calc.push_timestamp_ticks(ts).is_none());

        // Feed 495 frames at 10ms (100 FPS -> 100_000 ticks) and 5 stutter frames at 20ms (50 FPS -> 200_000 ticks)
        let mut last_res = None;
        for i in 0..FPS_SAMPLE_COUNT {
            let delta = if i < 5 { 200_000 } else { 100_000 };
            ts += delta;
            last_res = calc.push_timestamp_ticks(ts);
            if i + 1 < FPS_SAMPLE_COUNT {
                // Gate: no callback until 500 frames observed so 1% low is populated
                assert!(last_res.is_none());
            }
        }
        let res = last_res;
        assert!(res.is_some());
        if let Some(r) = res {
            // 5 slowest frames are 50 FPS -> 1% low (5 of 500) == 50.0 FPS
            assert!((r.one_percent_low_fps - 50.0).abs() < 0.01);
            // Last frame delta was 10ms
            assert!((r.frame_time_ms - 10.0).abs() < 0.01);
            // Total ticks = 5*200_000 + 495*100_000 = 50_500_000 (5.05s) -> 499 / 5.05 ~= 98.81 FPS
            assert!((r.fps - (499.0 / 5.05)).abs() < 0.05);

            let formatted = FpsData::from_result(r);
            assert_eq!(formatted.fps, "99");
            assert_eq!(formatted.low_fps, "50");
            assert_eq!(formatted.frame_time, "10.0");
        }
    }

    #[test]
    fn blacklist_has_exact_25_entries_and_case_insensitive_matching() {
        assert_eq!(DEFAULT_PROCESS_BLACKLIST.len(), 25);
        let bl: Vec<String> = DEFAULT_PROCESS_BLACKLIST
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        assert!(is_process_blacklisted("EXPLORER.EXE", &bl));
        assert!(is_process_blacklisted("Lenovo Legion Toolkit", &bl));
        assert!(is_process_blacklisted("dwm", &bl));
        assert!(!is_process_blacklisted("eldenring.exe", &bl));
    }

    #[test]
    fn dxgkrnl_guid_matches_exact_windows_provider_uuid() {
        assert_eq!(
            DXGKRNL_PROVIDER_GUID,
            GUID::from_values(
                0x802e_c45a,
                0x1e99,
                0x4b83,
                [0x99, 0x20, 0x87, 0xc9, 0x82, 0x77, 0xba, 0x9d]
            )
        );
    }
}
