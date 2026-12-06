//! GPU state monitoring, deactivation, P-State locking, GPU overclocking (V/F curve + PState 2.0),
//! DirectX per-app GPU preferences, and AMD Ryzen OC safety guards.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

use llt_core::settings::schemas::GPUOverclockSettingsStore;
use llt_core::settings::store::SettingsStore;
use llt_core::settings::types::{GPUOverclockInfo, PStatePinMode};
use serde::{Deserialize, Serialize};
use tracing::{debug, info, warn};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteValueW,
    RegSetValueExW,
};
use windows::core::PCWSTR;

use crate::nvapi::{
    ClockBoostRange, CoprocPowerState, Gc6DebugInfoV2, NvApi, NvApiError,
    PerformanceStates20ClockEntryV1, PerformanceStates20InfoV1, PerformanceStates20ParameterDelta,
    PhysicalGpuHandle, PrivateClockBoostLockV2, PrivateRatedTdpControlV1, PublicClockDomain,
    VfPoint, gc6_blocker, status as nv_status,
};

pub const AUTO_PSTATE_ID: i32 = -1;
pub const RATED_TDP_PSTATE_ID: i32 = -2;

pub const FALLBACK_CORE_MIN_MHZ: i32 = -500;
pub const FALLBACK_CORE_MAX_MHZ: i32 = 500;
pub const FALLBACK_MEMORY_MIN_MHZ: i32 = -3000;
pub const FALLBACK_MEMORY_MAX_MHZ: i32 = 3000;
pub const FALLBACK_VOLTAGE_MIN_MV: i32 = 700;
pub const FALLBACK_VOLTAGE_MAX_MV: i32 = 1200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GPUState {
    #[default]
    Unknown,
    NvidiaGpuNotFound,
    MonitorConnected,
    Active,
    Inactive,
    PoweredOff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GpuPreference {
    #[default]
    Default = 0,
    Integrated = 1,
    Discrete = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PStateApplyResult {
    Applied,
    Skipped,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveGpuProcess {
    pub pid: u32,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GPUStatus {
    pub state: GPUState,
    pub performance_state: Option<String>,
    pub processes: Vec<ActiveGpuProcess>,
    pub sleep_blocker_reason: Option<String>,
}

impl GPUStatus {
    pub fn process_count(&self) -> usize {
        self.processes.len()
    }
}

/// Filters `dwm.exe` and `explorer.exe` (case-insensitive, matching `NVAPIExtensions.GetActiveProcesses`).
pub fn filter_active_gpu_processes(raw: &[(u32, String)]) -> Vec<ActiveGpuProcess> {
    raw.iter()
        .filter(|(pid, name)| {
            if *pid == 0 {
                return false;
            }
            let file_name = Path::new(name)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(name);
            !file_name.eq_ignore_ascii_case("dwm.exe")
                && !file_name.eq_ignore_ascii_case("explorer.exe")
                && !file_name.eq_ignore_ascii_case("dwm")
                && !file_name.eq_ignore_ascii_case("explorer")
        })
        .map(|(pid, name)| ActiveGpuProcess {
            pid: *pid,
            name: name.clone(),
        })
        .collect()
}

/// Formats GC6 sleep blocker diagnostics matching `GPUController.DoRefreshAsync`.
pub fn format_gc6_blocker_reason(info: &Gc6DebugInfoV2) -> Option<String> {
    if !info.has_vbios_support() {
        return Some("VBIOS does not support GC6".to_string());
    }
    if !info.has_sbios_support() {
        return Some("SBIOS does not support GC6".to_string());
    }
    let flags = info.blocker_flags;
    if flags == gc6_blocker::NONE {
        return None;
    }

    let mut reasons: Vec<&'static str> = Vec::new();
    let table: &[(u32, &str)] = &[
        (gc6_blocker::MISC, "Misc"),
        (gc6_blocker::SOFTWARE_DISABLED, "SoftwareDisabled"),
        (gc6_blocker::DDI_ACQUIRE, "DdiAcquire"),
        (gc6_blocker::BUS_SCAN, "BusScan"),
        (gc6_blocker::POWER_EVENT, "PowerEvent"),
        (gc6_blocker::PS_RULE, "PsRule"),
        (gc6_blocker::ACPI, "Acpi"),
        (gc6_blocker::DEVICE, "Device"),
        (gc6_blocker::OUTSTANDING_LOCK, "OutstandingLock"),
        (gc6_blocker::CPU_VISIBLE_SURFACE, "CpuVisibleSurface"),
        (gc6_blocker::SRLESS_MONITOR, "SrlessMonitor"),
        (gc6_blocker::AUDIO_MONITOR, "AudioMonitor"),
        (gc6_blocker::FLIP, "Flip"),
        (gc6_blocker::COMMAND_BUFFER, "CommandBuffer"),
        (gc6_blocker::DEFERRED_WORK, "DeferredWork"),
        (gc6_blocker::SR_INACTIVE, "SrInactive"),
        (gc6_blocker::REF_RESOURCE_MANAGER, "RefResourceManager"),
        (gc6_blocker::REF_MS_HYBRID, "RefMsHybrid"),
    ];
    for &(bit, label) in table {
        if (flags & bit) != 0 {
            reasons.push(label);
        }
    }
    if reasons.is_empty() {
        Some(format!("0x{flags:X}"))
    } else {
        Some(reasons.join(", "))
    }
}

struct GpuControllerInner {
    status: GPUStatus,
    gpu_instance_id: Option<String>,
}

/// Pure-Rust `GPUController` matching `LenovoLegionToolkit.Lib/Controllers/GPUController.cs`.
pub struct GpuController {
    inner: Mutex<GpuControllerInner>,
}

impl Default for GpuController {
    fn default() -> Self {
        Self::new()
    }
}

impl GpuController {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(GpuControllerInner {
                status: GPUStatus::default(),
                gpu_instance_id: None,
            }),
        }
    }

    pub fn last_status(&self) -> GPUStatus {
        self.inner
            .lock()
            .map(|g| g.status.clone())
            .unwrap_or_default()
    }

    pub fn last_state(&self) -> GPUState {
        self.inner
            .lock()
            .map(|g| g.status.state)
            .unwrap_or(GPUState::Unknown)
    }

    /// Runs the full `DoRefreshAsync` decision pipeline.
    ///
    /// - `should_keep_dgpu_asleep`: when true (e.g. during dGPU eject retry), returns
    ///   `GPUState::PoweredOff` without touching NVAPI.
    /// - `hybrid_mode_is_off`: true when system is in dGPU-only mode (`HybridModeState::Off`).
    /// - `locked_pstate_id` / `pin_mode`: re-applied automatically on dGPU wake-up.
    pub fn refresh(
        &self,
        should_keep_dgpu_asleep: bool,
        hybrid_mode_is_off: bool,
        locked_pstate_id: i32,
        pin_mode: PStatePinMode,
    ) -> GPUStatus {
        let old_state = self.last_state();

        // 1. Eject / sleep gate — never wake dGPU!
        if should_keep_dgpu_asleep {
            let st = GPUStatus {
                state: GPUState::PoweredOff,
                ..Default::default()
            };
            self.store_status(st.clone(), None);
            return st;
        }

        if let Err(err) = NvApi::initialize() {
            debug!("GPUController: NVAPI initialize skipped/failed: {}", err);
            let st = GPUStatus {
                state: GPUState::NvidiaGpuNotFound,
                ..Default::default()
            };
            self.store_status(st.clone(), None);
            return st;
        }

        // 2. Locate laptop physical GPU
        let gpu = match NvApi::get_laptop_gpu() {
            Ok(h) => h,
            Err(_) => {
                let st = GPUStatus {
                    state: GPUState::NvidiaGpuNotFound,
                    ..Default::default()
                };
                self.store_status(st.clone(), None);
                return st;
            }
        };

        // 3. Zero-wake power check via CoprocInfo (Gc6 / GcOff -> PoweredOff)
        if let Ok(coproc) = NvApi::get_coproc_info(gpu)
            && matches!(
                coproc.power_state,
                CoprocPowerState::Gc6 | CoprocPowerState::GcOff
            )
        {
            let st = GPUStatus {
                state: GPUState::PoweredOff,
                ..Default::default()
            };
            self.store_status(st.clone(), None);
            return st;
        }

        // 4. Current P-state query
        let perf_state = match NvApi::get_current_pstate(gpu) {
            Ok(p) => Some(format!("PoweredOn, P{p}")),
            Err(err) if err.is_powered_off() => {
                let st = GPUStatus {
                    state: GPUState::PoweredOff,
                    ..Default::default()
                };
                self.store_status(st.clone(), None);
                return st;
            }
            Err(_) => None,
        };

        // 5. Cached PnP DeviceID lookup
        let cached_id = self
            .inner
            .lock()
            .ok()
            .and_then(|g| g.gpu_instance_id.clone());
        let pnp_instance_id = cached_id.or_else(|| resolve_gpu_pnp_instance_id(gpu));

        // 6. Active processes (excluding dwm.exe & explorer.exe)
        let active_processes = match NvApi::query_active_apps(gpu) {
            Ok(raw) => filter_active_gpu_processes(&raw),
            Err(err) => {
                warn!("GPUController: QueryActiveApps failed: {}", err);
                NvApi::set_initialized(false);
                let st = GPUStatus {
                    state: GPUState::Unknown,
                    ..Default::default()
                };
                self.store_status(st.clone(), pnp_instance_id);
                return st;
            }
        };

        // 7. State classification
        let new_state = if hybrid_mode_is_off {
            GPUState::MonitorConnected
        } else if !active_processes.is_empty() {
            GPUState::Active
        } else if NvApi::is_display_connected(gpu) {
            GPUState::MonitorConnected
        } else {
            GPUState::Inactive
        };

        // 8. GC6 sleep blocker diagnostics when Inactive
        let sleep_blocker_reason = if new_state == GPUState::Inactive {
            NvApi::get_gc6_debug_info(gpu)
                .ok()
                .and_then(|info| format_gc6_blocker_reason(&info))
        } else {
            None
        };

        let status = GPUStatus {
            state: new_state,
            performance_state: perf_state,
            processes: active_processes,
            sleep_blocker_reason,
        };
        self.store_status(status.clone(), pnp_instance_id);

        // 9. Re-apply locked P-state on wake-up transition
        let was_asleep = matches!(
            old_state,
            GPUState::PoweredOff | GPUState::Unknown | GPUState::NvidiaGpuNotFound
        );
        let is_awake = matches!(
            new_state,
            GPUState::Active | GPUState::Inactive | GPUState::MonitorConnected
        );
        if was_asleep && is_awake && is_pstate_selection_active(locked_pstate_id) {
            let _ = Self::apply_pstate(locked_pstate_id, pin_mode, should_keep_dgpu_asleep);
        }

        status
    }

    fn store_status(&self, status: GPUStatus, instance_id: Option<String>) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.status = status;
            if instance_id.is_some() {
                guard.gpu_instance_id = instance_id;
            }
        }
    }

    /// Terminates active GPU process trees (matching `GPUController.KillGPUProcessesAsync`).
    pub fn kill_gpu_processes(&self) -> Result<usize, String> {
        let (state, instance_id, processes) = {
            let guard = self
                .inner
                .lock()
                .map_err(|_| "GPUController lock poisoned".to_string())?;
            (
                guard.status.state,
                guard.gpu_instance_id.clone(),
                guard.status.processes.clone(),
            )
        };
        if state != GPUState::Active || instance_id.is_none() || processes.is_empty() {
            return Ok(0);
        }

        let mut killed = 0usize;
        for proc in &processes {
            let res = Command::new("taskkill")
                .args(["/F", "/T", "/PID", &proc.pid.to_string()])
                .output();
            match res {
                Ok(out) if out.status.success() => killed += 1,
                Ok(out) => warn!(
                    "taskkill failed for PID {} ({}): {}",
                    proc.pid,
                    proc.name,
                    String::from_utf8_lossy(&out.stderr).trim()
                ),
                Err(err) => warn!("taskkill spawn failed for PID {}: {}", proc.pid, err),
            }
        }
        Ok(killed)
    }

    /// Restarts the dGPU device node via `pnputil /restart-device "{instance_id}"`.
    pub fn restart_gpu(&self) -> Result<(), String> {
        let (state, instance_id) = {
            let guard = self
                .inner
                .lock()
                .map_err(|_| "GPUController lock poisoned".to_string())?;
            (guard.status.state, guard.gpu_instance_id.clone())
        };
        if !matches!(state, GPUState::Active | GPUState::Inactive) {
            return Err(format!("Cannot restart GPU in state {state:?}"));
        }
        let Some(dev_id) = instance_id.filter(|s| !s.is_empty()) else {
            return Err("GPU PnP instance ID unknown".to_string());
        };
        let out = Command::new("pnputil")
            .args(["/restart-device", &dev_id])
            .output()
            .map_err(|e| format!("failed to launch pnputil: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "pnputil /restart-device failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        info!("Restarted GPU device {}", dev_id);
        Ok(())
    }

    /// Returns sorted P-State IDs that have a Graphics clock domain in `GetPstates20`.
    pub fn get_supported_pstates(gpu: PhysicalGpuHandle) -> Vec<u32> {
        let Ok(ps) = NvApi::get_pstates20(gpu) else {
            return Vec::new();
        };
        let mut set = BTreeSet::new();
        let n_ps = (ps.base.num_pstates as usize).min(16);
        let n_clk = (ps.base.num_clocks as usize).min(8);
        for state in &ps.base.pstates[..n_ps] {
            if state.state_id > 15 {
                continue;
            }
            if state.clocks[..n_clk]
                .iter()
                .any(|c| c.domain_id == PublicClockDomain::Graphics as i32)
            {
                set.insert(state.state_id);
            }
        }
        set.into_iter().collect()
    }

    /// Applies P-State lock, Rated TDP mode (`-2`), or Auto/Dynamic reset (`-1`).
    pub fn apply_pstate(
        pstate_id: i32,
        pin_mode: PStatePinMode,
        should_keep_dgpu_asleep: bool,
    ) -> PStateApplyResult {
        if should_keep_dgpu_asleep {
            return PStateApplyResult::Skipped;
        }
        if NvApi::initialize().is_err() {
            return PStateApplyResult::Skipped;
        }
        let Ok(gpu) = NvApi::get_laptop_gpu() else {
            return PStateApplyResult::Skipped;
        };

        if pstate_id == RATED_TDP_PSTATE_ID {
            let _ = NvApi::set_clock_boost_lock(gpu, &PrivateClockBoostLockV2::dynamic_reset());
            return match NvApi::set_rated_tdp_control(
                gpu,
                &PrivateRatedTdpControlV1::enable_rated_tdp(),
            ) {
                Ok(()) => PStateApplyResult::Applied,
                Err(err) => {
                    warn!("SetRatedTdpControl(Enable) failed: {}", err);
                    PStateApplyResult::Failed
                }
            };
        }

        if pstate_id < 0 {
            let _ = NvApi::set_rated_tdp_control(gpu, &PrivateRatedTdpControlV1::clear_rated_tdp());
            let _ = NvApi::set_clock_boost_lock(gpu, &PrivateClockBoostLockV2::dynamic_reset());
            return match NvApi::enable_dynamic_pstates(gpu) {
                Ok(()) => PStateApplyResult::Applied,
                Err(err) => {
                    warn!("EnableDynamicPstates failed: {}", err);
                    PStateApplyResult::Failed
                }
            };
        }

        let target = pstate_id as u32;
        let supported = Self::get_supported_pstates(gpu);
        if !supported.contains(&target) {
            return PStateApplyResult::Skipped;
        }

        let pin_khz = match pin_mode {
            PStatePinMode::None => 0,
            PStatePinMode::Min | PStatePinMode::Max => {
                find_pstate_pin_freq_khz(gpu, target, pin_mode)
            }
        };

        if let Err(err) =
            NvApi::set_rated_tdp_control(gpu, &PrivateRatedTdpControlV1::clear_rated_tdp())
            && !matches!(err, NvApiError::Status(nv_status::NOT_SUPPORTED))
        {
            warn!("ClearRatedTdp failed before P-state lock: {}", err);
        }

        let lock = if pin_khz == 0 {
            PrivateClockBoostLockV2::pstate_lock(target)
        } else {
            PrivateClockBoostLockV2::pstate_and_frequency_lock(target, pin_khz)
        };
        match NvApi::set_clock_boost_lock(gpu, &lock) {
            Ok(()) => PStateApplyResult::Applied,
            Err(err) => {
                warn!("SetClockBoostLock(P{}) failed: {}", target, err);
                PStateApplyResult::Failed
            }
        }
    }

    /// Reads/writes `HKCU\SOFTWARE\Microsoft\DirectX\UserGpuPreferences` for an executable path.
    pub fn set_directx_gpu_preference(exe_path: &str, pref: GpuPreference) -> Result<(), String> {
        let subkey: Vec<u16> = "SOFTWARE\\Microsoft\\DirectX\\UserGpuPreferences\0"
            .encode_utf16()
            .collect();
        let name: Vec<u16> = exe_path.encode_utf16().chain(std::iter::once(0)).collect();

        let mut hkey = Default::default();
        // SAFETY: Valid NUL-terminated subkey string and out HKEY.
        let rc = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                Some(0),
                PCWSTR::null(),
                Default::default(),
                KEY_SET_VALUE,
                None,
                &mut hkey,
                None,
            )
        };
        if rc.is_err() {
            return Err(format!("RegCreateKeyExW failed: {rc:?}"));
        }

        let res = match pref {
            GpuPreference::Default => {
                // SAFETY: Valid open HKEY and NUL-terminated value name.
                let _ = unsafe { RegDeleteValueW(hkey, PCWSTR(name.as_ptr())) };
                Ok(())
            }
            GpuPreference::Integrated | GpuPreference::Discrete => {
                let val_str = format!("GpuPreference={};", pref as u32);
                let val_wide: Vec<u16> = val_str.encode_utf16().chain(std::iter::once(0)).collect();
                let bytes: &[u8] = unsafe {
                    std::slice::from_raw_parts(val_wide.as_ptr().cast::<u8>(), val_wide.len() * 2)
                };
                // SAFETY: Valid open HKEY and UTF-16 NUL-terminated REG_SZ payload.
                let wr = unsafe {
                    RegSetValueExW(hkey, PCWSTR(name.as_ptr()), Some(0), REG_SZ, Some(bytes))
                };
                if wr.is_err() {
                    Err(format!("RegSetValueExW failed: {wr:?}"))
                } else {
                    Ok(())
                }
            }
        };
        // SAFETY: Always close opened registry handle.
        let _ = unsafe { RegCloseKey(hkey) };
        res
    }
}

pub fn is_pstate_selection_active(pstate_id: i32) -> bool {
    pstate_id >= 0 || pstate_id == RATED_TDP_PSTATE_ID
}

fn find_pstate_pin_freq_khz(gpu: PhysicalGpuHandle, state_id: u32, pin_mode: PStatePinMode) -> u32 {
    let Ok(ps) = NvApi::get_pstates20(gpu) else {
        return 0;
    };
    let n_ps = (ps.base.num_pstates as usize).min(16);
    let n_clk = (ps.base.num_clocks as usize).min(8);
    for st in &ps.base.pstates[..n_ps] {
        if st.state_id != state_id {
            continue;
        }
        for clk in &st.clocks[..n_clk] {
            if clk.domain_id == PublicClockDomain::Graphics as i32 {
                return match pin_mode {
                    PStatePinMode::Min => clk.min_freq_khz(),
                    PStatePinMode::Max => clk.max_freq_khz(),
                    PStatePinMode::None => 0,
                };
            }
        }
    }
    0
}

fn resolve_gpu_pnp_instance_id(gpu: PhysicalGpuHandle) -> Option<String> {
    let pci = NvApi::get_gpu_pci_id(gpu).ok()?;
    let escaped = pci.replace('\\', "\\\\");
    let query = format!("SELECT DeviceID FROM Win32_PnpEntity WHERE DeviceID LIKE '{escaped}%'");
    let rows = llt_hw::wmi::query(llt_hw::wmi::NS_CIMV2, &query).ok()?;
    rows.into_iter().find_map(|r| {
        r.get("DeviceID")
            .and_then(llt_hw::wmi::WmiValue::as_str)
            .map(str::to_string)
    })
}

// ---------------------------------------------------------------------------
// GPUOverclockController (Dual Path: V/F Curve Primary + PState 2.0 Fallback)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GpuOverclockRanges {
    pub core_min_mhz: i32,
    pub core_max_mhz: i32,
    pub memory_min_mhz: i32,
    pub memory_max_mhz: i32,
    pub voltage_min_mv: i32,
    pub voltage_max_mv: i32,
}

impl Default for GpuOverclockRanges {
    fn default() -> Self {
        Self {
            core_min_mhz: FALLBACK_CORE_MIN_MHZ,
            core_max_mhz: FALLBACK_CORE_MAX_MHZ,
            memory_min_mhz: FALLBACK_MEMORY_MIN_MHZ,
            memory_max_mhz: FALLBACK_MEMORY_MAX_MHZ,
            voltage_min_mv: FALLBACK_VOLTAGE_MIN_MV,
            voltage_max_mv: FALLBACK_VOLTAGE_MAX_MV,
        }
    }
}

/// Pure V/F curve delta calculation matching `GPUOverclockController.ApplyClockCurve`.
///
/// Returns `(new_deltas_khz, anchor_voltage_uv)` where `anchor_voltage_uv` is `Some(uV)`
/// when `voltage_lock_mv > 0` matched an anchor point on the graphics curve.
pub fn compute_vf_curve_deltas(
    struct_version: u32,
    graphics_range: &ClockBoostRange,
    memory_range: Option<&ClockBoostRange>,
    points: &[VfPoint; 254],
    current_deltas_khz: &[i32; 255],
    info: GPUOverclockInfo,
    max_core_delta_khz: i32,
) -> ([i32; 255], Option<u32>) {
    let clock_multiplier =
        if struct_version == 2 || graphics_range.range_maximum_khz != 2 * max_core_delta_khz {
            1
        } else {
            2
        };
    let core_offset_khz = info.core_delta_mhz * 1000 * clock_multiplier;
    let mem_offset_khz = info.memory_delta_mhz * 1000;

    let gfx_first = graphics_range.first_point_index().min(253);
    let gfx_last = graphics_range.last_point_index().min(253);
    let mem_bounds = memory_range.map(|r| {
        (
            r.first_point_index().min(254),
            r.last_point_index().min(254),
        )
    });

    let target_voltage_mv = if info.voltage_lock_mv > 0 {
        info.voltage_lock_mv
    } else {
        info.voltage_cap_mv
    };

    let anchor = if target_voltage_mv > 0 && gfx_first <= gfx_last {
        (gfx_first..=gfx_last).find(|&i| {
            let uv = points[i].voltage_uv;
            uv > 0 && (uv / 1000) as i32 >= target_voltage_mv
        })
    } else {
        None
    };

    let anchor_stock_khz = anchor.map(|idx| points[idx].freq_khz as i32 - current_deltas_khz[idx]);
    let anchor_target_khz = anchor_stock_khz.map(|stock| stock + core_offset_khz);

    let mut out = *current_deltas_khz;
    for i in 0..255usize {
        if let Some((m_first, m_last)) = mem_bounds
            && i >= m_first
            && i <= m_last
        {
            out[i] = mem_offset_khz;
        } else if i >= gfx_first && i <= gfx_last {
            let mut delta = core_offset_khz;
            if let (Some(a_stock), Some(a_target)) = (anchor_stock_khz, anchor_target_khz) {
                let stock = points[i].freq_khz as i32 - current_deltas_khz[i];
                if stock > a_stock {
                    delta = (a_target - stock).max(graphics_range.range_minimum_khz);
                }
            }
            out[i] = delta;
        }
    }

    let lock_uv = if info.voltage_lock_mv > 0 {
        anchor.map(|idx| points[idx].voltage_uv)
    } else {
        None
    };
    (out, lock_uv)
}

pub struct GpuOverclockController {
    store: SettingsStore<GPUOverclockSettingsStore>,
}

impl GpuOverclockController {
    pub fn new(store: SettingsStore<GPUOverclockSettingsStore>) -> Self {
        Self { store }
    }

    pub fn get_state(&self) -> (bool, GPUOverclockInfo) {
        let st = self.store.get();
        (st.enabled, st.info)
    }

    pub fn save_state(&self, enabled: bool, info: GPUOverclockInfo) -> Result<(), String> {
        self.store.set(GPUOverclockSettingsStore { enabled, info });
        self.store.synchronize().map_err(|e| e.to_string())
    }

    /// Checks `debug_mode || (NVAPI.IsAvailable() && LENOVO_GAMEZONE_DATA.IsSupportGpuOC() > 0)`.
    pub fn is_supported(&self, debug_mode: bool) -> bool {
        if debug_mode {
            return true;
        }
        if !NvApi::is_available() {
            return false;
        }
        let supported = llt_hw::lenovo_wmi::gamezone::is_support_gpu_oc()
            .map(|v| v > 0)
            .unwrap_or(false);
        if !supported {
            let _ = self.save_state(false, GPUOverclockInfo::default());
        }
        supported
    }

    pub fn get_ranges() -> GpuOverclockRanges {
        let mut ranges = GpuOverclockRanges::default();
        if NvApi::initialize().is_err() {
            return ranges;
        }
        let Ok(gpu) = NvApi::get_laptop_gpu() else {
            return ranges;
        };

        if let Ok(ps) = NvApi::get_pstates20(gpu) {
            let n_ps = (ps.base.num_pstates as usize).min(16);
            let n_clk = (ps.base.num_clocks as usize).min(8);
            if let Some(p0) = ps.base.pstates[..n_ps].iter().find(|s| s.state_id == 0) {
                for clk in &p0.clocks[..n_clk] {
                    let min_mhz = clk.freq_delta_khz.range_min / 1000;
                    let max_mhz = clk.freq_delta_khz.range_max / 1000;
                    if (min_mhz != 0 || max_mhz != 0) && min_mhz <= max_mhz {
                        if clk.domain_id == PublicClockDomain::Graphics as i32 {
                            ranges.core_min_mhz = min_mhz;
                            ranges.core_max_mhz = max_mhz;
                        } else if clk.domain_id == PublicClockDomain::Memory as i32 {
                            ranges.memory_min_mhz = min_mhz;
                            ranges.memory_max_mhz = max_mhz;
                        }
                    }
                }
            }
        }

        if let Ok(boost_ranges) = NvApi::get_clock_boost_ranges(gpu)
            && let Some(gfx) = find_boost_range(&boost_ranges.ranges, PublicClockDomain::Graphics)
            && let Ok((_ver, vf)) = NvApi::get_vf_points(gpu)
        {
            let first = gfx.first_point_index().min(253);
            let last = gfx.last_point_index().min(253);
            if first <= last {
                let mut v_min = i32::MAX;
                let mut v_max = i32::MIN;
                for pt in &vf.points[first..=last] {
                    if pt.voltage_uv > 0 {
                        let mv = (pt.voltage_uv / 1000) as i32;
                        v_min = v_min.min(mv);
                        v_max = v_max.max(mv);
                    }
                }
                if v_min <= v_max && v_min != i32::MAX {
                    ranges.voltage_min_mv = v_min;
                    ranges.voltage_max_mv = v_max;
                }
            }
        }
        ranges
    }

    /// Applies saved GPU overclock state with Vantage/Sleep guards and crash-loop recovery.
    pub fn apply_state(
        &self,
        force: bool,
        should_keep_dgpu_asleep: bool,
        lenovo_software_enabled: bool,
    ) -> bool {
        if lenovo_software_enabled || should_keep_dgpu_asleep {
            return false;
        }
        let (mut enabled, mut info) = self.get_state();
        if force {
            if !enabled {
                info = GPUOverclockInfo::default();
            }
            enabled = true;
        }
        if !enabled {
            return false;
        }

        if let Err(err) = NvApi::initialize() {
            warn!("GPUOverclock: NVAPI initialize failed: {}", err);
            return false;
        }
        let gpu = match NvApi::get_laptop_gpu() {
            Ok(g) => g,
            Err(_) => return false,
        };

        let ranges = Self::get_ranges();
        let clamped = GPUOverclockInfo {
            core_delta_mhz: info
                .core_delta_mhz
                .clamp(ranges.core_min_mhz, ranges.core_max_mhz),
            memory_delta_mhz: info
                .memory_delta_mhz
                .clamp(ranges.memory_min_mhz, ranges.memory_max_mhz),
            voltage_lock_mv: info.voltage_lock_mv,
            voltage_cap_mv: info.voltage_cap_mv,
        };

        match apply_overclock_to_gpu(gpu, clamped, ranges.core_max_mhz * 1000) {
            Ok(applied) => applied,
            Err(err) if err.is_power_or_handle_loss() => {
                debug!("GPUOverclock skipped (dGPU powered off/lost): {}", err);
                false
            }
            Err(err) => {
                warn!("GPUOverclock failed ({}); resetting to Zero", err);
                if clamped != GPUOverclockInfo::default() {
                    let _ = self.save_state(false, GPUOverclockInfo::default());
                }
                false
            }
        }
    }

    /// Reads currently active GPU overclock offsets + voltage lock/cap from hardware.
    pub fn read_overclock_info() -> Option<GPUOverclockInfo> {
        NvApi::initialize().ok()?;
        let gpu = NvApi::get_laptop_gpu().ok()?;

        let mut core_mhz = 0i32;
        let mut mem_mhz = 0i32;
        let mut voltage_lock_mv = 0i32;
        let mut voltage_cap_mv = 0i32;

        if let Ok(boost_ranges) = NvApi::get_clock_boost_ranges(gpu)
            && let Some(gfx) = find_boost_range(&boost_ranges.ranges, PublicClockDomain::Graphics)
            && let Ok((ver, vf)) = NvApi::get_vf_points(gpu)
            && let Ok(table) = NvApi::get_clock_boost_table(gpu, ver)
        {
            let g_first = gfx.first_point_index().min(253);
            let g_last = gfx.last_point_index().min(253);
            if g_first <= g_last {
                if let Some(entry) = table.gpu_deltas[g_first..=g_last]
                    .iter()
                    .find(|d| d.point_mode == 0)
                {
                    core_mhz = entry.frequency_delta_khz / 1000;
                }
                for i in (g_first + 1)..=g_last {
                    if table.gpu_deltas[i].frequency_delta_khz
                        < table.gpu_deltas[i - 1].frequency_delta_khz
                    {
                        voltage_cap_mv = (vf.points[i - 1].voltage_uv / 1000) as i32;
                        break;
                    }
                }
            }
            if let Some(mem) = find_boost_range(&boost_ranges.ranges, PublicClockDomain::Memory) {
                let m_first = mem.first_point_index().min(254);
                let m_last = mem.last_point_index().min(254);
                if m_first <= m_last
                    && let Some(entry) = table.gpu_deltas[m_first..=m_last]
                        .iter()
                        .find(|d| d.point_mode == 0)
                {
                    mem_mhz = entry.frequency_delta_khz / 1000;
                }
            }
        } else if let Ok(ps) = NvApi::get_pstates20(gpu) {
            let n_ps = (ps.base.num_pstates as usize).min(16);
            let n_clk = (ps.base.num_clocks as usize).min(8);
            if let Some(p0) = ps.base.pstates[..n_ps].iter().find(|s| s.state_id == 0) {
                for clk in &p0.clocks[..n_clk] {
                    if clk.domain_id == PublicClockDomain::Graphics as i32 {
                        core_mhz = clk.freq_delta_khz.delta_value / 1000;
                    } else if clk.domain_id == PublicClockDomain::Memory as i32 {
                        mem_mhz = clk.freq_delta_khz.delta_value / 1000;
                    }
                }
            }
        }

        let mut lock_req = PrivateClockBoostLockV2::query_voltage_lock();
        if NvApi::get_clock_boost_lock(gpu, &mut lock_req).is_ok()
            && lock_req.count > 0
            && lock_req.locks[0].lock_mode == 3
        {
            voltage_lock_mv = (lock_req.locks[0].voltage_in_micro_v / 1000) as i32;
        }

        Some(GPUOverclockInfo {
            core_delta_mhz: core_mhz,
            memory_delta_mhz: mem_mhz,
            voltage_lock_mv,
            voltage_cap_mv,
        })
    }
}

fn find_boost_range(
    ranges: &[ClockBoostRange; 32],
    domain: PublicClockDomain,
) -> Option<&ClockBoostRange> {
    ranges
        .iter()
        .find(|r| r.clock_domain == domain as i32 && r.last_point_index() != 0)
}

fn apply_overclock_to_gpu(
    gpu: PhysicalGpuHandle,
    info: GPUOverclockInfo,
    max_core_delta_khz: i32,
) -> Result<bool, NvApiError> {
    if let Ok(boost_ranges) = NvApi::get_clock_boost_ranges(gpu)
        && let Some(gfx) = find_boost_range(&boost_ranges.ranges, PublicClockDomain::Graphics)
    {
        let mem = find_boost_range(&boost_ranges.ranges, PublicClockDomain::Memory);
        let (ver, vf) = NvApi::get_vf_points(gpu)?;
        let table = NvApi::get_clock_boost_table(gpu, ver)?;
        let mut current = [0i32; 255];
        for (dst, src) in current.iter_mut().zip(table.gpu_deltas.iter()) {
            *dst = src.frequency_delta_khz;
        }
        let (new_deltas, lock_uv) = compute_vf_curve_deltas(
            ver,
            gfx,
            mem,
            &vf.points,
            &current,
            info,
            max_core_delta_khz,
        );
        NvApi::set_clock_boost_table(gpu, ver, &new_deltas)?;
        let lock_req = match lock_uv {
            Some(uv) => PrivateClockBoostLockV2::voltage_lock(uv),
            None => PrivateClockBoostLockV2::voltage_reset(),
        };
        NvApi::set_clock_boost_lock(gpu, &lock_req)?;
        return Ok(true);
    }

    // Path B — Legacy PState 2.0 fallback
    let _ = NvApi::enable_overclocked_pstates(gpu);
    let mut ps = Box::new(PerformanceStates20InfoV1 {
        num_pstates: 1,
        num_clocks: 2,
        num_base_voltages: 0,
        ..Default::default()
    });
    ps.pstates[0].state_id = 0; // P0_3DPerformance
    ps.pstates[0].clocks[0] = PerformanceStates20ClockEntryV1 {
        domain_id: PublicClockDomain::Graphics as i32,
        clock_type: 0,
        flags: 0,
        freq_delta_khz: PerformanceStates20ParameterDelta {
            delta_value: info.core_delta_mhz * 1000,
            range_min: 0,
            range_max: 0,
        },
        data: [0; 5],
    };
    ps.pstates[0].clocks[1] = PerformanceStates20ClockEntryV1 {
        domain_id: PublicClockDomain::Memory as i32,
        clock_type: 0,
        flags: 0,
        freq_delta_khz: PerformanceStates20ParameterDelta {
            delta_value: info.memory_delta_mhz * 1000,
            range_min: 0,
            range_max: 0,
        },
        data: [0; 5],
    };
    NvApi::set_pstates20(gpu, &ps)?;
    Ok(!(info.voltage_lock_mv > 0 || info.voltage_cap_mv > 0))
}

// ---------------------------------------------------------------------------
// AMD Ryzen OC Safety Guard & Encoding Parity (`AmdOverclockingController.cs`)
// ---------------------------------------------------------------------------

pub const AMD_ABNORMAL_SHUTDOWN_THRESHOLD: u32 = 3;
pub const DOWNCORE_CMD_DEFAULT: u32 = 0x8000;
pub const DOWNCORE_CCD1_DISABLE_ALL: u32 = 0x81FF;
pub const DOWNCORE_CCD1_ENABLE_ALL: u32 = 0x8100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CpuProfileMode {
    X3DGaming,
    Productivity,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AmdSystemStatus {
    #[serde(rename = "Status")]
    pub status: String,
    #[serde(rename = "AbnormalCount")]
    pub abnormal_count: u32,
}

impl Default for AmdSystemStatus {
    fn default() -> Self {
        Self {
            status: "Stopped".to_string(),
            abnormal_count: 0,
        }
    }
}

impl AmdSystemStatus {
    /// Evaluates startup state matching `AmdOverclockingController` crash-loop guard.
    /// Returns `true` (`do_not_apply`) if abnormal shutdowns hit `THRESHOLD` (3).
    pub fn record_startup(&mut self) -> bool {
        if self.status.eq_ignore_ascii_case("Running") {
            self.abnormal_count = self.abnormal_count.saturating_add(1);
            if self.abnormal_count >= AMD_ABNORMAL_SHUTDOWN_THRESHOLD {
                self.abnormal_count = 0;
                self.status = "Running".to_string();
                return true;
            }
        }
        self.status = "Running".to_string();
        false
    }

    pub fn record_clean_shutdown(&mut self) {
        self.status = "Stopped".to_string();
        self.abnormal_count = 0;
    }
}

/// Encodes per-core Curve Optimizer SMU bitmask (`EncodeCoreMarginBitmask` parity).
pub fn encode_amd_core_margin_bitmask(core_index: u32, is_apu: bool) -> u32 {
    if is_apu {
        core_index
    } else {
        (((core_index / 8) << 8) | (core_index % 8)) << 20
    }
}

#[cfg(test)]
#[allow(clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn active_gpu_process_filter_excludes_dwm_and_explorer() {
        let raw = vec![
            (100, "C:\\Windows\\System32\\dwm.exe".to_string()),
            (200, "C:\\Windows\\explorer.exe".to_string()),
            (300, "C:\\Games\\cyberpunk2077.exe".to_string()),
            (0, "System".to_string()),
        ];
        let filtered = filter_active_gpu_processes(&raw);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].pid, 300);
    }

    #[test]
    fn vf_curve_flattening_and_voltage_lock_match_csharp() {
        let mut range = ClockBoostRange {
            clock_domain: PublicClockDomain::Graphics as i32,
            range_minimum_khz: -500_000,
            range_maximum_khz: 500_000,
            point_index_range: 3 << 8, // points 0..=3
            ..Default::default()
        };
        assert_eq!(range.first_point_index(), 0);
        assert_eq!(range.last_point_index(), 3);

        let mut points = [VfPoint::default(); 254];
        // Stock frequencies (kHz) and voltages (uV): 1500@800mV, 1700@900mV, 1900@1000mV, 2100@1100mV
        points[0] = VfPoint {
            freq_khz: 1_500_000,
            voltage_uv: 800_000,
            reserved: [0; 5],
        };
        points[1] = VfPoint {
            freq_khz: 1_700_000,
            voltage_uv: 900_000,
            reserved: [0; 5],
        };
        points[2] = VfPoint {
            freq_khz: 1_900_000,
            voltage_uv: 1_000_000,
            reserved: [0; 5],
        };
        points[3] = VfPoint {
            freq_khz: 2_100_000,
            voltage_uv: 1_100_000,
            reserved: [0; 5],
        };
        let current = [0i32; 255];

        // +100 MHz core, cap at 900 mV (anchor = point 1, target = 1800 MHz)
        let info = GPUOverclockInfo {
            core_delta_mhz: 100,
            memory_delta_mhz: 250,
            voltage_lock_mv: 900,
            voltage_cap_mv: 0,
        };
        let (deltas, lock_uv) =
            compute_vf_curve_deltas(2, &range, None, &points, &current, info, 500_000);
        assert_eq!(lock_uv, Some(900_000));
        assert_eq!(deltas[0], 100_000); // below anchor -> +100 MHz
        assert_eq!(deltas[1], 100_000); // anchor -> 1700 + 100 = 1800 MHz
        assert_eq!(deltas[2], -100_000); // 1900 -> flattened to 1800 MHz
        assert_eq!(deltas[3], -300_000); // 2100 -> flattened to 1800 MHz

        // Test v1 double-delta heuristic when range_maximum == 2 * max_core_delta_khz
        range.range_maximum_khz = 1_000_000;
        let (deltas_v1, _) = compute_vf_curve_deltas(
            1,
            &range,
            None,
            &points,
            &current,
            GPUOverclockInfo {
                core_delta_mhz: 100,
                ..Default::default()
            },
            500_000,
        );
        assert_eq!(deltas_v1[0], 200_000);
    }

    #[test]
    fn amd_crash_loop_guard_and_bitmask_encoding_match_csharp() {
        let mut st = AmdSystemStatus::default();
        assert!(!st.record_startup()); // clean start -> Running, count=0
        assert!(!st.record_startup()); // abnormal #1
        assert!(!st.record_startup()); // abnormal #2
        assert!(st.record_startup()); // abnormal #3 -> do_not_apply=true, reset count=0
        assert_eq!(st.abnormal_count, 0);

        assert_eq!(encode_amd_core_margin_bitmask(5, true), 5);
        assert_eq!(encode_amd_core_margin_bitmask(0, false), 0);
        assert_eq!(encode_amd_core_margin_bitmask(9, false), 0x1010_0000);
    }

    #[test]
    fn gc6_blocker_formatting_handles_vbios_sbios_and_bitflags() {
        let no_vbios = Gc6DebugInfoV2 {
            flags: 0x4,
            blocker_flags: 0,
            ..Default::default()
        };
        assert_eq!(
            format_gc6_blocker_reason(&no_vbios).as_deref(),
            Some("VBIOS does not support GC6")
        );

        let blocked = Gc6DebugInfoV2 {
            flags: 0x5,
            blocker_flags: gc6_blocker::AUDIO_MONITOR | gc6_blocker::FLIP,
            ..Default::default()
        };
        assert_eq!(
            format_gc6_blocker_reason(&blocked).as_deref(),
            Some("AudioMonitor, Flip")
        );
    }
}
