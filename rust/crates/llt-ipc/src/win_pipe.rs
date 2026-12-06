use std::ffi::c_void;
use std::mem::size_of;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_IO_PENDING, ERROR_MORE_DATA, ERROR_OPERATION_ABORTED, ERROR_PIPE_BUSY,
    ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE, HLOCAL,
    INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE, FlushFileBuffers, OPEN_EXISTING,
    PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_MESSAGE,
    PIPE_TYPE_MESSAGE, PIPE_WAIT, SetNamedPipeHandleState, WaitNamedPipeW,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, OpenProcessToken, SetEvent, WaitForMultipleObjects,
    WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

use crate::protocol::{IpcRequest, IpcResponse, MAX_MESSAGE_SIZE, PIPE_NAME};
use crate::{IpcError, IpcHandler};

const READ_CHUNK_SIZE: usize = 1024;
const CLIENT_CONNECT_RETRIES: usize = 3;
const CLIENT_CONNECT_TIMEOUT_MS: u32 = 500;
const CLIENT_READ_TIMEOUT: Duration = Duration::from_secs(30);
const SERVER_TRANSPORT_TIMEOUT: Duration = Duration::from_secs(10);

struct OwnedHandle(HANDLE);

// SAFETY: Win32 pipe/event kernel handles may be transferred, signaled, and closed across threads.
unsafe impl Send for OwnedHandle {}
unsafe impl Sync for OwnedHandle {}

impl OwnedHandle {
    fn is_valid(&self) -> bool {
        !self.0.is_invalid() && self.0 != INVALID_HANDLE_VALUE && !self.0.0.is_null()
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if self.is_valid() {
            // SAFETY: `self.0` is an owned Win32 HANDLE closed exactly once on drop.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

struct OwnedSecurityDescriptor(PSECURITY_DESCRIPTOR);

impl Drop for OwnedSecurityDescriptor {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            // SAFETY: `self.0.0` was allocated by `ConvertStringSecurityDescriptorToSecurityDescriptorW`
            // and must be freed via `LocalFree`.
            unsafe {
                let _ = LocalFree(Some(HLOCAL(self.0.0)));
            }
        }
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn pipe_full_path(pipe_name: &str) -> Vec<u16> {
    to_wide_null(&format!(r"\\.\pipe\{pipe_name}"))
}

fn create_manual_reset_event() -> Result<OwnedHandle, IpcError> {
    // SAFETY: Creating an unnamed manual-reset Win32 event with default security.
    let h = unsafe { CreateEventW(None, true, false, None) }
        .map_err(|e| IpcError::Io(format!("CreateEventW failed: {e}")))?;
    Ok(OwnedHandle(h))
}

fn current_user_sid_string() -> Result<String, IpcError> {
    let mut token = HANDLE::default();
    // SAFETY: `GetCurrentProcess` returns a pseudo-handle; `OpenProcessToken` fills `token`.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }
        .map_err(|e| IpcError::Io(format!("OpenProcessToken failed: {e}")))?;
    let token = OwnedHandle(token);

    let mut needed: u32 = 0;
    // SAFETY: First call queries required buffer size for `TokenUser`.
    let _ = unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &mut needed) };
    if needed == 0 {
        return Err(IpcError::Io(
            "GetTokenInformation returned 0 bytes for TokenUser".to_string(),
        ));
    }

    let mut buf = vec![0u8; needed as usize];
    // SAFETY: `buf` has length `needed` as reported by `GetTokenInformation`.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(buf.as_mut_ptr().cast::<c_void>()),
            needed,
            &mut needed,
        )
    }
    .map_err(|e| IpcError::Io(format!("GetTokenInformation failed: {e}")))?;

    // SAFETY: `buf` contains a valid `TOKEN_USER` populated by `GetTokenInformation`.
    let token_user = unsafe { &*buf.as_ptr().cast::<TOKEN_USER>() };
    let mut sid_wstr = PWSTR::null();
    // SAFETY: `token_user.User.Sid` is valid while `buf` is alive; `sid_wstr` is freed via `LocalFree`.
    unsafe { ConvertSidToStringSidW(token_user.User.Sid, &mut sid_wstr) }
        .map_err(|e| IpcError::Io(format!("ConvertSidToStringSidW failed: {e}")))?;

    // SAFETY: `sid_wstr` is a valid NUL-terminated UTF-16 string allocated by `ConvertSidToStringSidW`.
    let sid_str = unsafe { sid_wstr.to_string() }
        .map_err(|e| IpcError::Io(format!("invalid UTF-16 SID: {e}")));
    // SAFETY: `sid_wstr.0` was allocated by `ConvertSidToStringSidW` and must be freed via `LocalFree`.
    unsafe {
        let _ = LocalFree(Some(HLOCAL(sid_wstr.0.cast::<c_void>())));
    }
    sid_str
}

fn create_current_user_sd() -> Result<OwnedSecurityDescriptor, IpcError> {
    let sid = current_user_sid_string()?;
    // Protected DACL granting Read+Write strictly to the current user SID, plus Medium Integrity
    // Label (`S:(ML;;NW;;;ME)`) so non-elevated `llt.exe` (Medium IL) can communicate with
    // elevated `Lenovo Legion Toolkit.exe` (High IL) for the same user.
    let sddl = to_wide_null(&format!("D:P(A;;GRGW;;;{sid})S:(ML;;NW;;;ME)"));
    let mut sd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: `sddl` is NUL-terminated UTF-16; `sd` is wrapped immediately in `OwnedSecurityDescriptor`.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl.as_ptr()),
            SDDL_REVISION_1,
            &mut sd,
            None,
        )
    }
    .map_err(|e| IpcError::Io(format!("ConvertStringSecurityDescriptor failed: {e}")))?;
    Ok(OwnedSecurityDescriptor(sd))
}

fn write_message_overlapped(
    handle: HANDLE,
    payload: &[u8],
    timeout: Duration,
    cancel_event: Option<HANDLE>,
) -> Result<(), IpcError> {
    if payload.len() > MAX_MESSAGE_SIZE {
        return Err(IpcError::MessageTooLarge {
            actual: payload.len(),
            max: MAX_MESSAGE_SIZE,
        });
    }

    let io_event = create_manual_reset_event()?;
    let mut overlapped = OVERLAPPED {
        hEvent: io_event.0,
        ..Default::default()
    };

    let mut written: u32 = 0;
    // SAFETY: `handle` is an overlapped named pipe; pass `None` for `lpNumberOfBytesWritten` per
    // Win32 overlapped I/O contract and always obtain the count via `GetOverlappedResult`.
    let res = unsafe { WriteFile(handle, Some(payload), None, Some(&mut overlapped)) };

    match res {
        Ok(()) => {
            // SAFETY: Synchronous overlapped completion; retrieve exact byte count.
            unsafe { GetOverlappedResult(handle, &overlapped, &mut written, true) }
                .map_err(|e| IpcError::Io(format!("GetOverlappedResult failed: {e}")))?;
        }
        Err(err) => {
            let code = unsafe { GetLastError() };
            if code != ERROR_IO_PENDING {
                return Err(IpcError::Io(format!("WriteFile failed: {err}")));
            }
            wait_overlapped(
                handle,
                &mut overlapped,
                io_event.0,
                timeout,
                cancel_event,
                &mut written,
            )?;
        }
    }

    if written as usize != payload.len() {
        return Err(IpcError::Io(format!(
            "short pipe write: wrote {written} of {} bytes",
            payload.len()
        )));
    }

    // SAFETY: Flushes pipe buffer so client can read the complete message before server disconnects.
    let _ = unsafe { FlushFileBuffers(handle) };
    Ok(())
}

fn read_message_overlapped(
    handle: HANDLE,
    timeout: Duration,
    cancel_event: Option<HANDLE>,
) -> Result<Vec<u8>, IpcError> {
    let deadline = Instant::now() + timeout;
    let mut message = Vec::new();
    let mut chunk = [0u8; READ_CHUNK_SIZE];

    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(IpcError::Timeout);
        }

        let io_event = create_manual_reset_event()?;
        let mut overlapped = OVERLAPPED {
            hEvent: io_event.0,
            ..Default::default()
        };

        let mut bytes_read: u32 = 0;
        // SAFETY: `handle` is an overlapped message-mode named pipe; pass `None` for
        // `lpNumberOfBytesRead` per Win32 overlapped I/O contract and retrieve exact transferred
        // bytes via `GetOverlappedResult`.
        let res = unsafe { ReadFile(handle, Some(&mut chunk), None, Some(&mut overlapped)) };

        let more_data = match res {
            Ok(()) => {
                // SAFETY: Synchronous overlapped completion; retrieve transferred byte count.
                unsafe { GetOverlappedResult(handle, &overlapped, &mut bytes_read, true) }
                    .map_err(|e| IpcError::Io(format!("GetOverlappedResult failed: {e}")))?;
                false
            }
            Err(err) => {
                let code = unsafe { GetLastError() };
                if code == ERROR_MORE_DATA {
                    // SAFETY: Overlapped read completed synchronously with partial message;
                    // `GetOverlappedResult` populates `bytes_read` even when it returns ERROR_MORE_DATA.
                    let gor =
                        unsafe { GetOverlappedResult(handle, &overlapped, &mut bytes_read, true) };
                    if let Err(gor_err) = gor {
                        let gor_code = unsafe { GetLastError() };
                        if gor_code != ERROR_MORE_DATA {
                            return Err(IpcError::Io(format!(
                                "GetOverlappedResult failed: {gor_err}"
                            )));
                        }
                    }
                    true
                } else if code == ERROR_IO_PENDING {
                    wait_overlapped_read(
                        handle,
                        &mut overlapped,
                        io_event.0,
                        remaining,
                        cancel_event,
                        &mut bytes_read,
                    )?
                } else {
                    return Err(IpcError::Io(format!("ReadFile failed: {err}")));
                }
            }
        };

        if bytes_read == 0 {
            return Err(IpcError::UnexpectedEof);
        }

        let new_len = message.len().saturating_add(bytes_read as usize);
        if new_len > MAX_MESSAGE_SIZE {
            return Err(IpcError::MessageTooLarge {
                actual: new_len,
                max: MAX_MESSAGE_SIZE,
            });
        }
        message.extend_from_slice(&chunk[..bytes_read as usize]);

        if !more_data {
            return Ok(message);
        }
    }
}

fn wait_overlapped(
    handle: HANDLE,
    overlapped: &mut OVERLAPPED,
    io_event: HANDLE,
    timeout: Duration,
    cancel_event: Option<HANDLE>,
    transferred: &mut u32,
) -> Result<(), IpcError> {
    let wait_ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);
    let wait_status = if let Some(cancel) = cancel_event {
        let handles = [io_event, cancel];
        // SAFETY: Both handles are valid Win32 event handles for the duration of the wait.
        unsafe { WaitForMultipleObjects(&handles, false, wait_ms) }
    } else {
        // SAFETY: `io_event` is a valid Win32 event handle.
        unsafe { WaitForSingleObject(io_event, wait_ms) }
    };

    if wait_status == WAIT_OBJECT_0 {
        // SAFETY: IO signaled completion; retrieve final byte count and error status.
        unsafe { GetOverlappedResult(handle, overlapped, transferred, true) }
            .map_err(|e| IpcError::Io(format!("GetOverlappedResult failed: {e}")))?;
        return Ok(());
    }

    // Cancel pending overlapped IO before stack buffers (`overlapped`, data buffer) are dropped.
    // SAFETY: `CancelIoEx` cancels the pending operation referencing `overlapped`; we then wait for
    // the kernel to finish using `overlapped` via `GetOverlappedResult(..., true)`.
    unsafe {
        let _ = CancelIoEx(handle, Some(overlapped));
        let _ = GetOverlappedResult(handle, overlapped, transferred, true);
    }

    if wait_status == WAIT_TIMEOUT {
        Err(IpcError::Timeout)
    } else {
        Err(IpcError::Cancelled)
    }
}

fn wait_overlapped_read(
    handle: HANDLE,
    overlapped: &mut OVERLAPPED,
    io_event: HANDLE,
    timeout: Duration,
    cancel_event: Option<HANDLE>,
    transferred: &mut u32,
) -> Result<bool, IpcError> {
    let wait_ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);
    let wait_status = if let Some(cancel) = cancel_event {
        let handles = [io_event, cancel];
        // SAFETY: Both handles are valid Win32 event handles.
        unsafe { WaitForMultipleObjects(&handles, false, wait_ms) }
    } else {
        // SAFETY: `io_event` is a valid Win32 event handle.
        unsafe { WaitForSingleObject(io_event, wait_ms) }
    };

    if wait_status == WAIT_OBJECT_0 {
        // SAFETY: IO completed; check result and `ERROR_MORE_DATA`.
        let res = unsafe { GetOverlappedResult(handle, overlapped, transferred, true) };
        return match res {
            Ok(()) => Ok(false),
            Err(err) => {
                let code = unsafe { GetLastError() };
                if code == ERROR_MORE_DATA {
                    Ok(true)
                } else {
                    Err(IpcError::Io(format!("GetOverlappedResult failed: {err}")))
                }
            }
        };
    }

    // SAFETY: Always cancel and drain overlapped IO before returning so stack memory stays valid.
    unsafe {
        let _ = CancelIoEx(handle, Some(overlapped));
        let _ = GetOverlappedResult(handle, overlapped, transferred, true);
    }

    if wait_status == WAIT_TIMEOUT {
        Err(IpcError::Timeout)
    } else {
        Err(IpcError::Cancelled)
    }
}

pub struct IpcClient {
    pipe_name: String,
    read_timeout: Duration,
}

impl Default for IpcClient {
    fn default() -> Self {
        Self::new(PIPE_NAME)
    }
}

impl IpcClient {
    pub fn new(pipe_name: impl Into<String>) -> Self {
        Self {
            pipe_name: pipe_name.into(),
            read_timeout: CLIENT_READ_TIMEOUT,
        }
    }

    pub fn with_read_timeout(mut self, timeout: Duration) -> Self {
        self.read_timeout = timeout;
        self
    }

    fn connect(&self) -> Result<OwnedHandle, IpcError> {
        let wide_path = pipe_full_path(&self.pipe_name);
        let mut remaining_retries = CLIENT_CONNECT_RETRIES;

        loop {
            // SAFETY: Opening existing local named pipe with overlapped message mode.
            let open_res = unsafe {
                CreateFileW(
                    PCWSTR(wide_path.as_ptr()),
                    GENERIC_READ.0 | GENERIC_WRITE.0,
                    FILE_SHARE_NONE,
                    None,
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    None,
                )
            };

            match open_res {
                Ok(handle) => {
                    let owned = OwnedHandle(handle);
                    let mode = PIPE_READMODE_MESSAGE;
                    // SAFETY: Setting pipe handle read mode to `PIPE_READMODE_MESSAGE`.
                    unsafe { SetNamedPipeHandleState(owned.0, Some(&mode), None, None) }.map_err(
                        |e| IpcError::Io(format!("SetNamedPipeHandleState failed: {e}")),
                    )?;
                    return Ok(owned);
                }
                Err(_) => {
                    let err = unsafe { GetLastError() };
                    if err == ERROR_PIPE_BUSY {
                        // SAFETY: Wait up to 500ms for a pipe instance to become available.
                        let _ = unsafe {
                            WaitNamedPipeW(PCWSTR(wide_path.as_ptr()), CLIENT_CONNECT_TIMEOUT_MS)
                        };
                    } else if remaining_retries > 0 {
                        std::thread::sleep(Duration::from_millis(u64::from(
                            CLIENT_CONNECT_TIMEOUT_MS,
                        )));
                    }

                    if remaining_retries == 0 {
                        return Err(IpcError::ConnectFailed);
                    }
                    remaining_retries -= 1;
                }
            }
        }
    }

    pub fn send(&self, req: &IpcRequest) -> Result<IpcResponse, IpcError> {
        let pipe = self.connect()?;
        let json = serde_json::to_vec(req)
            .map_err(|e| IpcError::Serialization(format!("failed to serialize request: {e}")))?;
        write_message_overlapped(pipe.0, &json, self.read_timeout, None)?;
        let raw = read_message_overlapped(pipe.0, self.read_timeout, None)?;
        let text = String::from_utf8(raw)
            .map_err(|e| IpcError::Serialization(format!("invalid UTF-8 response: {e}")))?;
        let res: IpcResponse = serde_json::from_str(&text)
            .map_err(|e| IpcError::Serialization(format!("failed to parse response: {e}")))?;
        Ok(res)
    }

    pub fn send_checked(&self, req: &IpcRequest) -> Result<Option<String>, IpcError> {
        let res = self.send(req)?;
        if !res.success {
            return Err(IpcError::Remote(
                res.message.unwrap_or_else(|| "Unknown failure".to_string()),
            ));
        }
        Ok(res.message)
    }

    pub fn send_query(&self, req: &IpcRequest) -> Result<String, IpcError> {
        self.send_checked(req)?
            .ok_or_else(|| IpcError::Remote("Missing return message".to_string()))
    }
}

pub struct ServerStopHandle {
    stopped: Arc<AtomicBool>,
    cancel_event: Arc<OwnedHandle>,
}

impl ServerStopHandle {
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        if self.cancel_event.is_valid() {
            // SAFETY: `Arc<OwnedHandle>` keeps the kernel event handle alive until all stop handles drop.
            unsafe {
                let _ = SetEvent(self.cancel_event.0);
            }
        }
    }
}

pub struct IpcServerHandle {
    stop_handle: ServerStopHandle,
    join: Option<std::thread::JoinHandle<()>>,
}

impl IpcServerHandle {
    pub fn stop_handle(&self) -> ServerStopHandle {
        ServerStopHandle {
            stopped: Arc::clone(&self.stop_handle.stopped),
            cancel_event: Arc::clone(&self.stop_handle.cancel_event),
        }
    }

    pub fn stop_and_join(mut self) {
        self.stop_handle.stop();
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for IpcServerHandle {
    fn drop(&mut self) {
        self.stop_handle.stop();
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

pub struct IpcServer;

impl IpcServer {
    pub fn start<H: IpcHandler + 'static>(
        pipe_name: impl Into<String>,
        handler: Arc<H>,
    ) -> Result<IpcServerHandle, IpcError> {
        let pipe_name = pipe_name.into();
        let cancel_event = Arc::new(create_manual_reset_event()?);
        let cancel_bg = Arc::clone(&cancel_event);
        let stopped = Arc::new(AtomicBool::new(false));
        let stopped_bg = Arc::clone(&stopped);

        // Verify security descriptor creation eagerly on caller thread so permission errors surface immediately.
        let _ = create_current_user_sd()?;

        let join = std::thread::Builder::new()
            .name(format!("llt-ipc-{pipe_name}"))
            .spawn(move || {
                run_server_loop(&pipe_name, handler, &stopped_bg, cancel_bg.0);
            })
            .map_err(|e| IpcError::Io(format!("failed to spawn IPC server thread: {e}")))?;

        Ok(IpcServerHandle {
            stop_handle: ServerStopHandle {
                stopped,
                cancel_event,
            },
            join: Some(join),
        })
    }
}

fn run_server_loop<H: IpcHandler>(
    pipe_name: &str,
    handler: Arc<H>,
    stopped: &AtomicBool,
    cancel_event: HANDLE,
) {
    let wide_path = pipe_full_path(pipe_name);

    while !stopped.load(Ordering::SeqCst) {
        let sd = match create_current_user_sd() {
            Ok(sd) => sd,
            Err(e) => {
                tracing::error!("IPC security descriptor error: {e}");
                std::thread::sleep(Duration::from_millis(250));
                continue;
            }
        };

        let sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0.0,
            bInheritHandle: false.into(),
        };

        // SAFETY: `wide_path` is NUL-terminated UTF-16; `sa` points to `sd` which outlives `CreateNamedPipeW`.
        let pipe_raw = unsafe {
            CreateNamedPipeW(
                PCWSTR(wide_path.as_ptr()),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT,
                1,
                0,
                0,
                0,
                Some(&sa),
            )
        };

        if pipe_raw == INVALID_HANDLE_VALUE {
            tracing::error!("CreateNamedPipeW failed for {pipe_name}");
            std::thread::sleep(Duration::from_millis(250));
            continue;
        }
        let pipe = OwnedHandle(pipe_raw);

        if !wait_for_client(pipe.0, cancel_event, stopped) {
            break;
        }

        handle_single_connection(pipe.0, handler.as_ref(), cancel_event);

        // SAFETY: Disconnect server end cleanly before closing handle.
        unsafe {
            let _ = DisconnectNamedPipe(pipe.0);
        }
    }
}

fn wait_for_client(pipe: HANDLE, cancel_event: HANDLE, stopped: &AtomicBool) -> bool {
    let io_event = match create_manual_reset_event() {
        Ok(e) => e,
        Err(_) => return false,
    };
    let mut overlapped = OVERLAPPED {
        hEvent: io_event.0,
        ..Default::default()
    };

    // SAFETY: Overlapped `ConnectNamedPipe` on valid server pipe handle.
    let res = unsafe { ConnectNamedPipe(pipe, Some(&mut overlapped)) };
    if res.is_ok() {
        return true;
    }

    let err = unsafe { GetLastError() };
    if err == ERROR_PIPE_CONNECTED {
        return true;
    }
    if err != ERROR_IO_PENDING {
        return !stopped.load(Ordering::SeqCst);
    }

    let handles = [io_event.0, cancel_event];
    // SAFETY: Wait until a client connects or `cancel_event` is signaled.
    let wait = unsafe { WaitForMultipleObjects(&handles, false, u32::MAX) };
    if wait == WAIT_OBJECT_0 {
        let mut dummy: u32 = 0;
        // SAFETY: Connection completed; finalize overlapped result.
        let ok = unsafe { GetOverlappedResult(pipe, &overlapped, &mut dummy, true) }.is_ok();
        return ok && !stopped.load(Ordering::SeqCst);
    }

    // Cancelled: abort pending `ConnectNamedPipe` before `overlapped` leaves scope.
    let mut dummy: u32 = 0;
    // SAFETY: Cancel and drain pending overlapped operation on `pipe`.
    unsafe {
        let _ = CancelIoEx(pipe, Some(&overlapped));
        let _ = GetOverlappedResult(pipe, &overlapped, &mut dummy, true);
    }
    let _ = ERROR_OPERATION_ABORTED;
    false
}

fn handle_single_connection<H: IpcHandler>(pipe: HANDLE, handler: &H, cancel_event: HANDLE) {
    let raw = match read_message_overlapped(pipe, SERVER_TRANSPORT_TIMEOUT, Some(cancel_event)) {
        Ok(bytes) => bytes,
        Err(e) => {
            tracing::debug!("IPC read failed: {e}");
            std::thread::sleep(Duration::from_millis(50));
            return;
        }
    };

    let text = match String::from_utf8(raw) {
        Ok(s) => s,
        Err(e) => {
            tracing::debug!("IPC request invalid UTF-8: {e}");
            return;
        }
    };

    let req: IpcRequest = match serde_json::from_str(&text) {
        Ok(r) => r,
        Err(e) => {
            tracing::debug!("IPC request JSON parse failed: {e}");
            return;
        }
    };

    if req.operation.is_none() {
        // Parity with C# IpcServer: missing Operation closes pipe without writing a response.
        tracing::debug!("IPC request missing Operation field");
        return;
    }

    // Handler runs with no transport timeout (mirrors C# Timeout.InfiniteTimeSpan).
    let response = match handler.handle(&req) {
        Ok(msg) => IpcResponse::ok(msg),
        Err(err) => IpcResponse::err(err),
    };

    if let Ok(payload) = serde_json::to_vec(&response)
        && let Err(e) =
            write_message_overlapped(pipe, &payload, SERVER_TRANSPORT_TIMEOUT, Some(cancel_event))
    {
        tracing::debug!("IPC write response failed: {e}");
    }
}

#[cfg(test)]
mod abi_tests {
    use super::*;

    #[test]
    fn win32_security_attributes_size_matches_x64_abi() {
        #[cfg(target_pointer_width = "64")]
        assert_eq!(size_of::<SECURITY_ATTRIBUTES>(), 24);
    }
}
