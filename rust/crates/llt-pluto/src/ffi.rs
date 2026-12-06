use std::ffi::{CStr, c_char, c_void};

#[repr(C)]
pub(crate) struct LltPlutoVm {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum LltPlutoStatus {
    Ok = 0,
    ErrCompile = 1,
    ErrRuntime = 2,
    ErrTimeout = 3,
    ErrMemory = 4,
    ErrInternal = 5,
}

pub(crate) const HOST_OP_LOG: i32 = 0;
pub(crate) const HOST_OP_GET_FEATURE: i32 = 1;
pub(crate) const HOST_OP_SET_FEATURE: i32 = 2;
pub(crate) const HOST_OP_RUN_ACTION: i32 = 3;
pub(crate) const HOST_OP_NOTIFY: i32 = 4;
pub(crate) const HOST_OP_VERSION: i32 = 5;
pub(crate) const HOST_OP_SLEEP: i32 = 6;
pub(crate) const HOST_OP_PRINT: i32 = 7;

pub(crate) type LltHostCallback = unsafe extern "C" fn(
    user_data: *mut c_void,
    op: i32,
    arg1: *const c_char,
    arg1_len: usize,
    arg2: *const c_char,
    arg2_len: usize,
    out_buf: *mut c_char,
    out_cap: usize,
    out_len: *mut usize,
) -> i32;

unsafe extern "C" {
    pub(crate) fn llt_pluto_new(
        host_cb: LltHostCallback,
        user_data: *mut c_void,
        timeout_ms: u64,
        max_instructions: u64,
    ) -> *mut LltPlutoVm;

    pub(crate) fn llt_pluto_free(vm: *mut LltPlutoVm);

    pub(crate) fn llt_pluto_reset_limits(
        vm: *mut LltPlutoVm,
        timeout_ms: u64,
        max_instructions: u64,
    );

    pub(crate) fn llt_pluto_eval(
        vm: *mut LltPlutoVm,
        chunk_name: *const c_char,
        chunk_name_len: usize,
        source: *const c_char,
        source_len: usize,
        result_buf: *mut c_char,
        result_cap: usize,
        result_len: *mut usize,
    ) -> LltPlutoStatus;

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn llt_pluto_call_global(
        vm: *mut LltPlutoVm,
        func_name: *const c_char,
        func_name_len: usize,
        arg1: *const c_char,
        arg1_len: usize,
        has_arg1: i32,
        arg2: *const c_char,
        arg2_len: usize,
        has_arg2: i32,
        called: *mut i32,
        result_buf: *mut c_char,
        result_cap: usize,
        result_len: *mut usize,
    ) -> LltPlutoStatus;

    pub(crate) fn llt_pluto_version() -> *const c_char;
}

pub(crate) fn pluto_version_str() -> &'static str {
    // SAFETY: llt_pluto_version returns a static NUL-terminated ASCII string from PLUTO_VERSION.
    let ptr = unsafe { llt_pluto_version() };
    if ptr.is_null() {
        return "unknown";
    }
    // SAFETY: ptr is non-null and points to a static NUL-terminated string literal.
    unsafe { CStr::from_ptr(ptr) }.to_str().unwrap_or("unknown")
}
