mod ffi;
pub mod plugin;

use std::ffi::{c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::slice;
use std::thread;
use std::time::Duration;

use thiserror::Error;

use crate::ffi::{
    HOST_OP_GET_FEATURE, HOST_OP_LOG, HOST_OP_NOTIFY, HOST_OP_PRINT, HOST_OP_RUN_ACTION,
    HOST_OP_SET_FEATURE, HOST_OP_SLEEP, HOST_OP_VERSION, LltPlutoStatus, LltPlutoVm,
};

const RESULT_BUF_CAP: usize = 65_536;

#[derive(Debug, Error)]
pub enum PlutoError {
    #[error("failed to initialize Pluto VM")]
    InitFailed,
    #[error("compile error: {0}")]
    Compile(String),
    #[error("runtime error: {0}")]
    Runtime(String),
    #[error("execution limit exceeded: {0}")]
    Timeout(String),
    #[error("memory limit exceeded: {0}")]
    MemoryLimit(String),
    #[error("internal VM error: {0}")]
    Internal(String),
    #[error("invalid plugin: {0}")]
    InvalidPlugin(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SandboxConfig {
    pub timeout_ms: u64,
    pub max_instructions: u64,
    pub max_sleep_ms: u64,
}

impl Default for SandboxConfig {
    fn default() -> Self {
        Self {
            timeout_ms: 5_000,
            max_instructions: 2_000_000,
            max_sleep_ms: 1_000,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExecutionOutput {
    pub return_value: Option<String>,
    pub stdout: Vec<String>,
    pub logs: Vec<String>,
}

pub trait ScriptHost {
    fn version(&self) -> String {
        env!("CARGO_PKG_VERSION").to_string()
    }

    fn log(&mut self, _message: &str) {}

    fn get_feature(&mut self, name: &str) -> Result<String, String> {
        Err(format!("feature '{name}' is not bound in this host"))
    }

    fn set_feature(&mut self, name: &str, _value: &str) -> Result<(), String> {
        Err(format!("feature '{name}' is not bound in this host"))
    }

    fn run_action(&mut self, name: &str) -> Result<(), String> {
        Err(format!("action '{name}' is not bound in this host"))
    }

    fn notify(&mut self, _title: &str, _body: &str) -> Result<(), String> {
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct NoopHost;

impl ScriptHost for NoopHost {}

struct HostBridgeState<H: ScriptHost> {
    host: H,
    config: SandboxConfig,
    stdout: Vec<String>,
    logs: Vec<String>,
}

pub struct PlutoVm<H: ScriptHost> {
    raw: *mut LltPlutoVm,
    state: Box<HostBridgeState<H>>,
}

// SAFETY: Each `LltPlutoVm` owns an isolated `lua_State*` and heap-pinned `Box<HostBridgeState<H>>`
// with no shared mutable globals; all VM execution requires `&mut self`, so transferring ownership
// across threads is sound whenever `H: Send`.
unsafe impl<H: ScriptHost + Send> Send for PlutoVm<H> {}

impl<H: ScriptHost> PlutoVm<H> {
    pub fn new(host: H, config: SandboxConfig) -> Result<Self, PlutoError> {
        let mut state = Box::new(HostBridgeState {
            host,
            config,
            stdout: Vec::new(),
            logs: Vec::new(),
        });
        let user_data: *mut c_void = (&mut *state as *mut HostBridgeState<H>).cast();

        // SAFETY: `state` is heap-pinned inside `Box` and lives longer than `raw` (dropped after
        // `llt_pluto_free` in `Drop`). `host_trampoline::<H>` catches all Rust panics and never
        // unwinds into C++.
        let raw = unsafe {
            ffi::llt_pluto_new(
                host_trampoline::<H>,
                user_data,
                config.timeout_ms,
                config.max_instructions,
            )
        };
        if raw.is_null() {
            return Err(PlutoError::InitFailed);
        }

        Ok(Self { raw, state })
    }

    pub fn pluto_version() -> &'static str {
        ffi::pluto_version_str()
    }

    pub fn host(&self) -> &H {
        &self.state.host
    }

    pub fn host_mut(&mut self) -> &mut H {
        &mut self.state.host
    }

    pub fn set_limits(&mut self, config: SandboxConfig) {
        self.state.config = config;
        // SAFETY: `self.raw` is valid for the lifetime of `self`.
        unsafe {
            ffi::llt_pluto_reset_limits(self.raw, config.timeout_ms, config.max_instructions);
        }
    }

    pub fn eval(&mut self, chunk_name: &str, source: &str) -> Result<ExecutionOutput, PlutoError> {
        self.state.stdout.clear();
        self.state.logs.clear();

        let mut buf = vec![0u8; RESULT_BUF_CAP];
        let mut out_len: usize = 0;

        // SAFETY: `self.raw` is a valid VM pointer; slices and output buffers are valid for the
        // duration of the synchronous FFI call. C++ catches all exceptions internally.
        let status = unsafe {
            ffi::llt_pluto_eval(
                self.raw,
                chunk_name.as_ptr().cast::<c_char>(),
                chunk_name.len(),
                source.as_ptr().cast::<c_char>(),
                source.len(),
                buf.as_mut_ptr().cast::<c_char>(),
                buf.len(),
                &mut out_len,
            )
        };

        self.finish_call(status, &buf, out_len)
    }

    pub fn call_optional_hook(
        &mut self,
        func_name: &str,
        arg1: Option<&str>,
        arg2: Option<&str>,
    ) -> Result<ExecutionOutput, PlutoError> {
        self.state.stdout.clear();
        self.state.logs.clear();

        let mut buf = vec![0u8; RESULT_BUF_CAP];
        let mut out_len: usize = 0;
        let mut called: i32 = 0;

        let (a1_ptr, a1_len, has_a1) = match arg1 {
            Some(s) => (s.as_ptr().cast::<c_char>(), s.len(), 1),
            None => (std::ptr::null(), 0, 0),
        };
        let (a2_ptr, a2_len, has_a2) = match arg2 {
            Some(s) => (s.as_ptr().cast::<c_char>(), s.len(), 1),
            None => (std::ptr::null(), 0, 0),
        };

        // SAFETY: `self.raw` is valid; input pointers are either valid UTF-8 slices or null with
        // `has_arg* == 0`; output buffers are valid for the synchronous FFI call.
        let status = unsafe {
            ffi::llt_pluto_call_global(
                self.raw,
                func_name.as_ptr().cast::<c_char>(),
                func_name.len(),
                a1_ptr,
                a1_len,
                has_a1,
                a2_ptr,
                a2_len,
                has_a2,
                &mut called,
                buf.as_mut_ptr().cast::<c_char>(),
                buf.len(),
                &mut out_len,
            )
        };

        self.finish_call(status, &buf, out_len)
    }

    fn finish_call(
        &mut self,
        status: LltPlutoStatus,
        buf: &[u8],
        out_len: usize,
    ) -> Result<ExecutionOutput, PlutoError> {
        let bounded_len = out_len.min(buf.len());
        let text = String::from_utf8_lossy(&buf[..bounded_len]).into_owned();
        let stdout = std::mem::take(&mut self.state.stdout);
        let logs = std::mem::take(&mut self.state.logs);

        match status {
            LltPlutoStatus::Ok => Ok(ExecutionOutput {
                return_value: if text.is_empty() { None } else { Some(text) },
                stdout,
                logs,
            }),
            LltPlutoStatus::ErrCompile => Err(PlutoError::Compile(text)),
            LltPlutoStatus::ErrRuntime => Err(PlutoError::Runtime(text)),
            LltPlutoStatus::ErrTimeout => Err(PlutoError::Timeout(text)),
            LltPlutoStatus::ErrMemory => Err(PlutoError::MemoryLimit(text)),
            LltPlutoStatus::ErrInternal => Err(PlutoError::Internal(text)),
        }
    }
}

impl<H: ScriptHost> Drop for PlutoVm<H> {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            // SAFETY: `self.raw` was created by `llt_pluto_new` and is freed exactly once here,
            // before `self.state` is dropped.
            unsafe {
                ffi::llt_pluto_free(self.raw);
            }
            self.raw = std::ptr::null_mut();
        }
    }
}

fn write_c_out(src: &str, out_buf: *mut c_char, out_cap: usize, out_len: *mut usize) {
    if out_buf.is_null() || out_cap == 0 {
        if !out_len.is_null() {
            // SAFETY: caller guarantees `out_len` is valid when non-null.
            unsafe {
                *out_len = 0;
            }
        }
        return;
    }
    let bytes = src.as_bytes();
    let n = bytes.len().min(out_cap - 1);
    // SAFETY: `out_buf` has capacity `out_cap >= n + 1` and does not overlap `bytes`.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), out_buf.cast::<u8>(), n);
        *out_buf.add(n) = 0;
        if !out_len.is_null() {
            *out_len = n;
        }
    }
}

unsafe extern "C" fn host_trampoline<H: ScriptHost>(
    user_data: *mut c_void,
    op: i32,
    arg1: *const c_char,
    arg1_len: usize,
    arg2: *const c_char,
    arg2_len: usize,
    out_buf: *mut c_char,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    if user_data.is_null() {
        write_c_out("null host state", out_buf, out_cap, out_len);
        return -1;
    }

    let result = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `user_data` points to the live `HostBridgeState<H>` owned by `PlutoVm<H>` for the
        // duration of the synchronous FFI call; single-threaded Lua VM guarantees exclusive access.
        let state = unsafe { &mut *user_data.cast::<HostBridgeState<H>>() };

        let s1 = if !arg1.is_null() && arg1_len > 0 {
            // SAFETY: `arg1` points to `arg1_len` valid bytes provided by `pluto_bridge.cpp`.
            let bytes = unsafe { slice::from_raw_parts(arg1.cast::<u8>(), arg1_len) };
            String::from_utf8_lossy(bytes).into_owned()
        } else {
            String::new()
        };

        let s2 = if !arg2.is_null() && arg2_len > 0 {
            // SAFETY: `arg2` points to `arg2_len` valid bytes provided by `pluto_bridge.cpp`.
            let bytes = unsafe { slice::from_raw_parts(arg2.cast::<u8>(), arg2_len) };
            String::from_utf8_lossy(bytes).into_owned()
        } else {
            String::new()
        };

        match op {
            HOST_OP_PRINT => {
                state.stdout.push(s1);
                Ok(String::new())
            }
            HOST_OP_LOG => {
                state.host.log(&s1);
                state.logs.push(s1);
                Ok(String::new())
            }
            HOST_OP_GET_FEATURE => state.host.get_feature(&s1),
            HOST_OP_SET_FEATURE => state.host.set_feature(&s1, &s2).map(|()| String::new()),
            HOST_OP_RUN_ACTION => state.host.run_action(&s1).map(|()| String::new()),
            HOST_OP_NOTIFY => state.host.notify(&s1, &s2).map(|()| String::new()),
            HOST_OP_VERSION => Ok(state.host.version()),
            HOST_OP_SLEEP => match s1.parse::<u64>() {
                Ok(ms) => {
                    if ms > state.config.max_sleep_ms {
                        Err(format!(
                            "sleep({ms}) exceeds sandbox cap of {} ms",
                            state.config.max_sleep_ms
                        ))
                    } else {
                        thread::sleep(Duration::from_millis(ms));
                        Ok(String::new())
                    }
                }
                Err(_) => Err("invalid sleep duration".to_string()),
            },
            _ => Err(format!("unknown host op {op}")),
        }
    }));

    match result {
        Ok(Ok(val)) => {
            write_c_out(&val, out_buf, out_cap, out_len);
            0
        }
        Ok(Err(err)) => {
            write_c_out(&err, out_buf, out_cap, out_len);
            1
        }
        Err(_) => {
            write_c_out("host callback panicked", out_buf, out_cap, out_len);
            2
        }
    }
}

#[cfg(test)]
#[allow(clippy::panic)]
mod tests {
    use std::collections::HashMap;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;
    use crate::plugin::{LoadedPlugin, PluginManifest, PluginPermission};

    #[derive(Default)]
    struct MockHost {
        features: HashMap<String, String>,
        actions: Vec<String>,
        notifications: Vec<(String, String)>,
        logs: Vec<String>,
    }

    impl ScriptHost for MockHost {
        fn version(&self) -> String {
            "2.38.0-rust-test".to_string()
        }

        fn log(&mut self, message: &str) {
            self.logs.push(message.to_string());
        }

        fn get_feature(&mut self, name: &str) -> Result<String, String> {
            self.features
                .get(name)
                .cloned()
                .ok_or_else(|| format!("unknown feature: {name}"))
        }

        fn set_feature(&mut self, name: &str, value: &str) -> Result<(), String> {
            self.features.insert(name.to_string(), value.to_string());
            Ok(())
        }

        fn run_action(&mut self, name: &str) -> Result<(), String> {
            self.actions.push(name.to_string());
            Ok(())
        }

        fn notify(&mut self, title: &str, body: &str) -> Result<(), String> {
            self.notifications
                .push((title.to_string(), body.to_string()));
            Ok(())
        }
    }

    #[test]
    fn pluto_modern_syntax_and_stdlib_work() {
        let mut vm = PlutoVm::new(NoopHost, SandboxConfig::default())
            .unwrap_or_else(|e| panic!("vm init failed: {e}"));

        let script = r#"
            local json = require("pluto:json")
            local total = 0
            for i = 1, 5 do
                total += i
            end
            local label = switch total do
                case 15 -> "fifteen"
                default -> "other"
            end
            local encoded = json.encode({ total = total, label = label })
            print($"result={label}:{total}")
            return encoded
        "#;

        let out = vm
            .eval("=modern", script)
            .unwrap_or_else(|e| panic!("eval failed: {e}"));
        assert_eq!(out.stdout, vec!["result=fifteen:15"]);
        let ret = out.return_value.unwrap_or_default();
        assert!(ret.contains("\"total\":15"), "unexpected json: {ret}");
        assert!(
            ret.contains("\"label\":\"fifteen\""),
            "unexpected json: {ret}"
        );
        assert!(PlutoVm::<NoopHost>::pluto_version().contains("Pluto"));
    }

    #[test]
    fn host_api_bridges_features_actions_and_notifications() {
        let mut host = MockHost::default();
        host.features
            .insert("power-mode".to_string(), "balance".to_string());

        let mut vm = PlutoVm::new(host, SandboxConfig::default())
            .unwrap_or_else(|e| panic!("vm init failed: {e}"));

        let script = r#"
            local mode = llt.get_feature("power-mode")
            llt.log("current=" .. mode)
            if mode == "balance" then
                llt.set_feature("power-mode", "performance")
                llt.run_action("GameBoost")
                llt.notify("LOQ", "Switched to " .. llt.get_feature("power-mode"))
            end
            return llt.version()
        "#;

        let out = vm
            .eval("=host_api", script)
            .unwrap_or_else(|e| panic!("eval failed: {e}"));
        assert_eq!(out.return_value.as_deref(), Some("2.38.0-rust-test"));
        assert_eq!(out.logs, vec!["current=balance"]);
        assert_eq!(
            vm.host().features.get("power-mode").map(String::as_str),
            Some("performance")
        );
        assert_eq!(vm.host().actions, vec!["GameBoost"]);
        assert_eq!(
            vm.host().notifications,
            vec![("LOQ".to_string(), "Switched to performance".to_string())]
        );
    }

    #[test]
    fn sandbox_blocks_dangerous_globals_and_modules() {
        let mut vm = PlutoVm::new(NoopHost, SandboxConfig::default())
            .unwrap_or_else(|e| panic!("vm init failed: {e}"));

        let check_nil = r#"
            assert(io == nil, "io must be nil")
            assert(debug == nil, "debug must be nil")
            assert(package == nil, "package must be nil")
            assert(dofile == nil, "dofile must be nil")
            assert(loadfile == nil, "loadfile must be nil")
            assert(load == nil, "load must be nil")
            assert(os.execute == nil, "os.execute must be nil")
            assert(os.remove == nil, "os.remove must be nil")
            assert(os.getenv == nil, "os.getenv must be nil")
            assert(os.exit == nil, "os.exit must be nil")
            assert(type(os.time()) == "number", "os.time should work")
            return "ok"
        "#;
        let out = vm
            .eval("=sandbox_nil", check_nil)
            .unwrap_or_else(|e| panic!("sandbox check failed: {e}"));
        assert_eq!(out.return_value.as_deref(), Some("ok"));

        for blocked in [
            "io",
            "debug",
            "package",
            "pluto:ffi",
            "pluto:http",
            "pluto:socket",
        ] {
            let err = vm.eval("=blocked", &format!("return require('{blocked}')"));
            assert!(
                matches!(err, Err(PlutoError::Runtime(_))),
                "expected require('{blocked}') to be rejected, got {err:?}"
            );
        }
    }

    #[test]
    fn sandbox_enforces_instruction_limit_on_infinite_loop() {
        let cfg = SandboxConfig {
            timeout_ms: 2_000,
            max_instructions: 20_000,
            max_sleep_ms: 100,
        };
        let mut vm = PlutoVm::new(NoopHost, cfg).unwrap_or_else(|e| panic!("vm init failed: {e}"));

        let err = vm.eval("=loop", "local x = 0; while true do x += 1 end");
        assert!(
            matches!(err, Err(PlutoError::Timeout(_))),
            "expected Timeout error, got {err:?}"
        );
    }

    #[test]
    fn plugin_loader_enforces_manifest_permissions_and_lifecycle() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("llt_pluto_test_plugin_{nanos}"));
        let _ = fs::create_dir_all(&dir);

        let manifest = PluginManifest {
            id: "loq-demo".to_string(),
            name: "LOQ Demo Plugin".to_string(),
            version: "1.0.0".to_string(),
            author: "Tano".to_string(),
            description: "Test plugin".to_string(),
            entry: "main.pluto".to_string(),
            permissions: vec![PluginPermission::ReadFeatures, PluginPermission::Notify],
            min_llt_version: Some("2.38.0".to_string()),
        };
        fs::write(
            dir.join("plugin.json"),
            serde_json::to_string_pretty(&manifest).unwrap_or_default(),
        )
        .unwrap_or_else(|e| panic!("write manifest failed: {e}"));

        let plugin_src = r#"
            function on_load()
                local mode = llt.get_feature("power-mode")
                llt.log("loaded:" .. mode)
            end

            function on_event(name, payload)
                if name == "try_write" then
                    llt.set_feature("power-mode", "quiet")
                end
                llt.notify("evt:" .. name, payload)
                return "handled:" .. name
            end

            function on_unload()
                llt.log("unloaded")
            end
        "#;
        fs::write(dir.join("main.pluto"), plugin_src)
            .unwrap_or_else(|e| panic!("write main.pluto failed: {e}"));

        let mut host = MockHost::default();
        host.features
            .insert("power-mode".to_string(), "quiet".to_string());

        let (mut plugin, load_out) =
            LoadedPlugin::load_from_dir(&dir, host, SandboxConfig::default())
                .unwrap_or_else(|e| panic!("plugin load failed: {e}"));
        assert_eq!(load_out.logs, vec!["loaded:quiet"]);

        let evt_out = plugin
            .on_event("power_changed", "{\"mode\":\"balance\"}")
            .unwrap_or_else(|e| panic!("on_event failed: {e}"));
        assert_eq!(
            evt_out.return_value.as_deref(),
            Some("handled:power_changed")
        );
        assert_eq!(plugin.host().notifications.len(), 1);

        // Plugin does NOT have WriteFeatures permission -> must fail cleanly
        let denied = plugin.on_event("try_write", "{}");
        assert!(
            matches!(denied, Err(PlutoError::Runtime(ref msg)) if msg.contains("write_features")),
            "expected permission error, got {denied:?}"
        );

        let unload_out = plugin
            .unload()
            .unwrap_or_else(|e| panic!("unload failed: {e}"));
        assert_eq!(unload_out.logs, vec!["unloaded"]);

        let _ = fs::remove_dir_all(&dir);
    }
}
