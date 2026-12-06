//! Pure-Rust hardware sensor group telemetry (`SensorsGroupController` + `Providers/*` parity).
//!
//! Replaces LibreHardwareMonitor (.NET) with native Win32/NVAPI/DXGI/WMI/Storage IOCTL collectors
//! while keeping identical `HardwareSensorSnapshot`, `HardwareUpdateScope`, `PowerMonitor`,
//! `PawnIOHelper`, GPU sleep-guard, and hardware name stripping semantics.

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use llt_core::settings::schemas::HardwareSensorSettingsStore;
use llt_core::settings::types::SensorItem;
use llt_hw::battery::{BatteryReader, BatterySnapshot};
use llt_hw::drivers::DriverHub;
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::IOCTL_STORAGE_QUERY_PROPERTY;
use windows::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegGetValueW, RegOpenKeyExW,
};
use windows::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_MANAGER_CONNECT,
    SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_STATUS,
};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::core::PCWSTR;

use crate::gpu::GPUState;
use crate::nvapi::NvApi;
use crate::sensors::{SensorsController, SensorsData, query_nvapi_gpu_info};

pub const BYTES_PER_GB: f32 = 1024.0 * 1024.0 * 1024.0;
pub const MIN_UPDATE_INTERVAL: Duration = Duration::from_millis(100);
pub const MIN_ACTIVE_GPU_POWER_W: f32 = 10.0;
pub const PAWNIO_MIN_VERSION: (u32, u32, u32, u32) = (2, 2, 0, 0);
const PAWNIO_CACHE_TTL: Duration = Duration::from_secs(10);

/// Bitflags matching `HardwareUpdateScope` in `Enums.cs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct HardwareUpdateScope(pub u32);

impl HardwareUpdateScope {
    pub const NONE: Self = Self(0);
    pub const CPU: Self = Self(1);
    pub const GPU: Self = Self(2);
    pub const MEMORY: Self = Self(4);
    pub const FANS: Self = Self(8);
    pub const STORAGE: Self = Self(16);
    pub const ALL_NON_STORAGE: Self = Self(15);
    pub const ALL: Self = Self(31);

    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LibreHardwareMonitorInitialState {
    #[default]
    Fail = 0,
    Initialized = 1,
    Success = 2,
    PawnIONotInstalled = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PawnIOState {
    #[default]
    NotInstalled,
    Outdated,
    ServiceNotRunning,
    Installed,
}

/// Immutable 32-slot sensor snapshot matching `HardwareSensorSnapshot` in `Structs.cs`.
#[derive(Debug, Clone, PartialEq)]
pub struct HardwareSensorSnapshot {
    pub values: [f32; 32],
    pub gpu_name: Option<String>,
    pub cpu_name: Option<String>,
}

impl Default for HardwareSensorSnapshot {
    fn default() -> Self {
        Self::empty()
    }
}

impl HardwareSensorSnapshot {
    pub fn empty() -> Self {
        Self {
            values: [-1.0; 32],
            gpu_name: None,
            cpu_name: None,
        }
    }

    #[inline]
    pub fn index_of(item: SensorItem) -> usize {
        item as usize
    }

    pub fn get(&self, item: SensorItem) -> f32 {
        self.values
            .get(Self::index_of(item))
            .copied()
            .unwrap_or(-1.0)
    }

    pub fn set(&mut self, item: SensorItem, value: f32) {
        if let Some(slot) = self.values.get_mut(Self::index_of(item)) {
            *slot = value;
        }
    }

    pub fn get_cpu_frequency(&self, show_average: bool) -> f32 {
        if show_average {
            let p_avg = self.get(SensorItem::CpuPAverageFrequency);
            if p_avg > 0.0 {
                return p_avg;
            }
            let avg = self.get(SensorItem::CpuAverageFrequency);
            if avg > 0.0 {
                return avg;
            }
        }
        self.get(SensorItem::CpuFrequency)
    }
}

#[inline]
pub fn validate_temp(raw: f32) -> f32 {
    if raw > 0.0 && raw < 150.0 { raw } else { -1.0 }
}

/// CPU power spike/stuck-value filter matching `Providers/PowerMonitor.cs`.
#[derive(Debug, Clone)]
pub struct PowerMonitor {
    cached: f32,
    stuck_count: u32,
}

impl Default for PowerMonitor {
    fn default() -> Self {
        Self {
            cached: -1.0,
            stuck_count: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PowerReading {
    pub value: f32,
    pub reset_needed: bool,
}

impl PowerMonitor {
    pub const MAX_VALID_W: f32 = 400.0;
    pub const MIN_VALID_W: f32 = 0.0;
    pub const MAX_STUCK_RETRIES: u32 = 10;

    pub fn filter(&mut self, raw: f32) -> PowerReading {
        if raw > Self::MAX_VALID_W {
            self.reset();
            return PowerReading {
                value: -1.0,
                reset_needed: true,
            };
        }
        if raw <= Self::MIN_VALID_W {
            return PowerReading {
                value: -1.0,
                reset_needed: false,
            };
        }
        if (raw - self.cached).abs() < f32::EPSILON {
            self.stuck_count = self.stuck_count.saturating_add(1);
            if self.stuck_count >= Self::MAX_STUCK_RETRIES {
                self.reset();
                return PowerReading {
                    value: -1.0,
                    reset_needed: true,
                };
            }
        } else {
            self.cached = raw;
            self.stuck_count = 0;
        }
        PowerReading {
            value: raw,
            reset_needed: false,
        }
    }

    pub fn reset(&mut self) {
        self.cached = -1.0;
        self.stuck_count = 0;
    }
}

/// Hardware name cleaner matching `SensorsGroupController.StripName`.
pub fn strip_hardware_name(name: &str) -> String {
    let mut s = name.trim().to_string();

    // 1. AMD: strip " with Radeon ..." / " w/ Radeon ..." / " with Vega ..." / " w/ Vega ..."
    let lower = s.to_ascii_lowercase();
    for marker in [" with radeon", " w/ radeon", " with vega", " w/ vega"] {
        if let Some(pos) = lower.find(marker) {
            s.truncate(pos);
            break;
        }
    }

    // 2. Intel: strip "\d+(th|st|nd|rd)? Gen"
    let tokens: Vec<&str> = s.split_whitespace().collect();
    let mut cleaned_tokens: Vec<&str> = Vec::with_capacity(tokens.len());
    let mut i = 0usize;
    while i < tokens.len() {
        if i + 1 < tokens.len()
            && tokens[i + 1].eq_ignore_ascii_case("gen")
            && is_ordinal_digits(tokens[i])
        {
            i += 2;
            continue;
        }
        cleaned_tokens.push(tokens[i]);
        i += 1;
    }
    s = cleaned_tokens.join(" ");

    // 3. NVIDIA: extract "GeForce (RTX|GTX) NNNN [Ti|SUPER|Ti SUPER|M]" without "NVIDIA" / "Laptop GPU"
    let lower2 = s.to_ascii_lowercase();
    if let Some(gf_idx) = lower2.find("geforce ") {
        let rest = &s[gf_idx..];
        let words: Vec<&str> = rest.split_whitespace().collect();
        if words.len() >= 3
            && (words[1].eq_ignore_ascii_case("rtx") || words[1].eq_ignore_ascii_case("gtx"))
            && words[2].len() >= 3
            && words[2].len() <= 4
            && words[2].chars().all(|c| c.is_ascii_digit())
        {
            let mut out = format!("{} {} {}", words[0], words[1], words[2]);
            if let Some(&w3) = words.get(3) {
                if w3.eq_ignore_ascii_case("ti") {
                    out.push(' ');
                    out.push_str(w3);
                    if let Some(&w4) = words.get(4)
                        && w4.eq_ignore_ascii_case("super")
                    {
                        out.push(' ');
                        out.push_str(w4);
                    }
                } else if w3.eq_ignore_ascii_case("super") || w3.eq_ignore_ascii_case("m") {
                    out.push(' ');
                    out.push_str(w3);
                }
            }
            return out;
        }
    }

    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_ordinal_digits(token: &str) -> bool {
    let lower = token.to_ascii_lowercase();
    let digits = lower
        .strip_suffix("th")
        .or_else(|| lower.strip_suffix("st"))
        .or_else(|| lower.strip_suffix("nd"))
        .or_else(|| lower.strip_suffix("rd"))
        .unwrap_or(&lower);
    !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
}

/// GPU discrete vs integrated classification matching `GpuSensorProvider.IsDiscrete`.
pub fn is_discrete_gpu(vendor_id: u32, name: &str, identifier: &str) -> bool {
    match vendor_id {
        0x10DE => true, // NVIDIA
        0x8086 => !identifier.contains("integrated"),
        0x1002 => {
            // AMD Radeon (TM) 780M / Graphics -> integrated
            let lower = name.to_ascii_lowercase();
            let Some(pos) = lower.find("amd radeon") else {
                return true;
            };
            let after = lower[pos + "amd radeon".len()..]
                .trim_start()
                .strip_prefix("(tm)")
                .map(str::trim_start)
                .unwrap_or(lower[pos + "amd radeon".len()..].trim_start());
            if after.starts_with("graphics") {
                return false;
            }
            let first_word = after.split_whitespace().next().unwrap_or("");
            if let Some(num) = first_word.strip_suffix('m')
                && !num.is_empty()
                && num.chars().all(|c| c.is_ascii_digit())
            {
                return false;
            }
            true
        }
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// PawnIO Detection (`PawnIOHelper.cs` parity, 10s cache)
// ---------------------------------------------------------------------------

struct PawnIoCache {
    state: PawnIOState,
    checked_at: Instant,
}

static PAWNIO_CACHE: OnceLock<Mutex<Option<PawnIoCache>>> = OnceLock::new();

pub struct PawnIOHelper;

impl PawnIOHelper {
    pub fn get_state() -> PawnIOState {
        let lock = PAWNIO_CACHE.get_or_init(|| Mutex::new(None));
        if let Ok(guard) = lock.lock()
            && let Some(c) = guard.as_ref()
            && c.checked_at.elapsed() < PAWNIO_CACHE_TTL
        {
            return c.state;
        }
        let state = probe_pawnio_state();
        if let Ok(mut guard) = lock.lock() {
            *guard = Some(PawnIoCache {
                state,
                checked_at: Instant::now(),
            });
        }
        state
    }
}

fn probe_pawnio_state() -> PawnIOState {
    let version = read_reg_sz(
        "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\PawnIO",
        "DisplayVersion",
    );
    let install_dir = read_reg_sz(
        "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\PawnIO",
        "InstallLocation",
    )
    .or_else(|| read_reg_sz("SOFTWARE\\WOW6432Node\\PawnIO", "Install_Dir"));

    if version.is_none() && install_dir.is_none() {
        return PawnIOState::NotInstalled;
    }
    if let Some(ver_str) = version
        && let Some(parsed) = parse_version_tuple(&ver_str)
        && parsed < PAWNIO_MIN_VERSION
    {
        return PawnIOState::Outdated;
    }
    if !is_service_running("PawnIO") {
        return PawnIOState::ServiceNotRunning;
    }
    PawnIOState::Installed
}

pub fn parse_version_tuple(s: &str) -> Option<(u32, u32, u32, u32)> {
    let parts: Vec<u32> = s
        .trim()
        .split('.')
        .filter_map(|p| p.parse::<u32>().ok())
        .collect();
    if parts.is_empty() {
        return None;
    }
    Some((
        *parts.first().unwrap_or(&0),
        *parts.get(1).unwrap_or(&0),
        *parts.get(2).unwrap_or(&0),
        *parts.get(3).unwrap_or(&0),
    ))
}

fn read_reg_sz(subkey: &str, value_name: &str) -> Option<String> {
    let sk: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let vn: Vec<u16> = value_name
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut hkey = Default::default();
    // SAFETY: Valid NUL-terminated subkey string.
    if unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(sk.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
    }
    .is_err()
    {
        return None;
    }
    let mut byte_len = 0u32;
    // SAFETY: Query required buffer size.
    let rc = unsafe {
        RegGetValueW(
            hkey,
            PCWSTR::null(),
            PCWSTR(vn.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut byte_len),
        )
    };
    if rc.is_err() || byte_len < 2 {
        // SAFETY: Always close opened HKEY.
        let _ = unsafe { RegCloseKey(hkey) };
        return None;
    }
    let mut buf = vec![0u16; (byte_len as usize).div_ceil(2)];
    // SAFETY: Properly sized output buffer for `REG_SZ`.
    let rc2 = unsafe {
        RegGetValueW(
            hkey,
            PCWSTR::null(),
            PCWSTR(vn.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast::<c_void>()),
            Some(&mut byte_len),
        )
    };
    // SAFETY: Close HKEY.
    let _ = unsafe { RegCloseKey(hkey) };
    if rc2.is_err() {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

fn is_service_running(service_name: &str) -> bool {
    let wide: Vec<u16> = service_name
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: Valid SCM connect call.
    let Ok(scm) = (unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) })
    else {
        return false;
    };
    // SAFETY: Valid SCM handle and NUL-terminated service name.
    let Ok(svc) = (unsafe { OpenServiceW(scm, PCWSTR(wide.as_ptr()), SERVICE_QUERY_STATUS) })
    else {
        let _ = unsafe { CloseServiceHandle(scm) };
        return false;
    };
    let mut status = SERVICE_STATUS::default();
    // SAFETY: Valid service handle and output status struct.
    let running = unsafe { QueryServiceStatus(svc, &mut status) }.is_ok()
        && status.dwCurrentState == SERVICE_RUNNING;
    // SAFETY: Close both service handles.
    let _ = unsafe { CloseServiceHandle(svc) };
    let _ = unsafe { CloseServiceHandle(scm) };
    running
}

// ---------------------------------------------------------------------------
// Native Memory & Storage Temperature Collectors
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MemoryMetrics {
    pub utilization_pct: f32,
    pub used_gb: f32,
    pub total_gb: f32,
}

/// Reads RAM metrics via Win32 `GlobalMemoryStatusEx`.
pub fn query_memory_metrics() -> Option<MemoryMetrics> {
    let mut st = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `dwLength` initialized to `size_of::<MEMORYSTATUSEX>()` per Win32 ABI.
    unsafe { GlobalMemoryStatusEx(&mut st) }.ok()?;
    let total_gb = st.ullTotalPhys as f32 / BYTES_PER_GB;
    let avail_gb = st.ullAvailPhys as f32 / BYTES_PER_GB;
    let used_gb = (total_gb - avail_gb).max(0.0);
    let util = if total_gb > 0.0 {
        (used_gb / total_gb) * 100.0
    } else {
        st.dwMemoryLoad as f32
    };
    Some(MemoryMetrics {
        utilization_pct: util.clamp(0.0, 100.0),
        used_gb,
        total_gb,
    })
}

#[repr(C)]
struct StoragePropertyQuery {
    property_id: u32,
    query_type: u32,
    additional_parameters: [u8; 4],
}

#[repr(C)]
struct StorageDeviceDescriptorHeader {
    version: u32,
    size: u32,
    device_type: u8,
    device_type_modifier: u8,
    removable_media: u8,
    command_queueing: u8,
    vendor_id_offset: u32,
    product_id_offset: u32,
    product_revision_offset: u32,
    serial_number_offset: u32,
    bus_type: u32,
    raw_properties_length: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct StorageTemperatureInfo {
    index: u16,
    temperature: i16,
    over_threshold: i16,
    under_threshold: i16,
    over_threshold_changeable: u8,
    under_threshold_changeable: u8,
    event_generated: u8,
    reserved0: u8,
    reserved1: u32,
}

#[repr(C)]
struct StorageTemperatureDataDescriptor {
    version: u32,
    size: u32,
    critical_temperature: i16,
    warning_temperature: i16,
    info_count: u16,
    reserved0: [u8; 2],
    reserved1: [u32; 2],
    temperature_info: [StorageTemperatureInfo; 4],
}

const STORAGE_DEVICE_PROPERTY: u32 = 0;
const STORAGE_DEVICE_TEMPERATURE_PROPERTY: u32 = 50;
const PROPERTY_STANDARD_QUERY: u32 = 0;
const BUS_TYPE_USB: u32 = 7;

/// Queries internal non-USB fixed disk temperatures via `IOCTL_STORAGE_QUERY_PROPERTY`.
/// Skips USB and removable drives matching `UpdateVisitor.cs`.
pub fn query_internal_disk_temperatures() -> Vec<f32> {
    let mut temps = Vec::new();
    for idx in 0..8u32 {
        let path = format!("\\\\.\\PhysicalDrive{idx}\0");
        let wide: Vec<u16> = path.encode_utf16().collect();
        // SAFETY: Opening device handle with 0 desired access allows `IOCTL_STORAGE_QUERY_PROPERTY`
        // without requiring elevated raw write permissions on modern Windows.
        let Ok(handle) = (unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        }) else {
            continue;
        };
        let temp = query_drive_temp_if_internal(handle);
        // SAFETY: Close opened drive handle immediately.
        let _ = unsafe { CloseHandle(handle) };
        if let Some(t) = temp {
            temps.push(t);
            if temps.len() >= 2 {
                break;
            }
        }
    }
    temps
}

fn query_drive_temp_if_internal(handle: HANDLE) -> Option<f32> {
    let dev_query = StoragePropertyQuery {
        property_id: STORAGE_DEVICE_PROPERTY,
        query_type: PROPERTY_STANDARD_QUERY,
        additional_parameters: [0; 4],
    };
    let mut desc_buf = vec![0u8; 512];
    let mut returned = 0u32;
    // SAFETY: Properly sized input/output buffers for `IOCTL_STORAGE_QUERY_PROPERTY`.
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&dev_query as *const StoragePropertyQuery).cast()),
            size_of::<StoragePropertyQuery>() as u32,
            Some(desc_buf.as_mut_ptr().cast()),
            desc_buf.len() as u32,
            Some(&mut returned),
            None,
        )
    }
    .is_ok();
    if ok && (returned as usize) >= size_of::<StorageDeviceDescriptorHeader>() {
        // SAFETY: Buffer is at least `size_of::<StorageDeviceDescriptorHeader>()` bytes.
        let hdr = unsafe { &*(desc_buf.as_ptr().cast::<StorageDeviceDescriptorHeader>()) };
        if hdr.removable_media != 0 || hdr.bus_type == BUS_TYPE_USB {
            return None;
        }
    }

    let temp_query = StoragePropertyQuery {
        property_id: STORAGE_DEVICE_TEMPERATURE_PROPERTY,
        query_type: PROPERTY_STANDARD_QUERY,
        additional_parameters: [0; 4],
    };
    let mut temp_desc = StorageTemperatureDataDescriptor {
        version: 0,
        size: 0,
        critical_temperature: 0,
        warning_temperature: 0,
        info_count: 0,
        reserved0: [0; 2],
        reserved1: [0; 2],
        temperature_info: [StorageTemperatureInfo::default(); 4],
    };
    let mut out_bytes = 0u32;
    // SAFETY: Properly sized output struct for `StorageDeviceTemperatureProperty`.
    let tok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&temp_query as *const StoragePropertyQuery).cast()),
            size_of::<StoragePropertyQuery>() as u32,
            Some((&mut temp_desc as *mut StorageTemperatureDataDescriptor).cast()),
            size_of::<StorageTemperatureDataDescriptor>() as u32,
            Some(&mut out_bytes),
            None,
        )
    }
    .is_ok();
    if !tok || temp_desc.info_count == 0 {
        return None;
    }
    let val = temp_desc.temperature_info[0].temperature as f32;
    let validated = validate_temp(val);
    if validated > 0.0 {
        Some(validated)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// SensorsGroupController
// ---------------------------------------------------------------------------

struct GroupState {
    snapshot: HardwareSensorSnapshot,
    last_update: Option<Instant>,
    cached_cpu_name: Option<String>,
    cached_gpu_name: Option<String>,
    power_monitor: PowerMonitor,
    initial_state: LibreHardwareMonitorInitialState,
}

pub struct SensorsGroupController {
    sensors: Arc<SensorsController>,
    battery: BatteryReader,
    drivers: DriverHub,
    state: Mutex<GroupState>,
}

impl SensorsGroupController {
    pub fn new(sensors: Arc<SensorsController>) -> Self {
        Self {
            sensors,
            battery: BatteryReader::default(),
            drivers: DriverHub::default(),
            state: Mutex::new(GroupState {
                snapshot: HardwareSensorSnapshot::empty(),
                last_update: None,
                cached_cpu_name: None,
                cached_gpu_name: None,
                power_monitor: PowerMonitor::default(),
                initial_state: LibreHardwareMonitorInitialState::Success,
            }),
        }
    }

    pub fn initial_state(&self) -> LibreHardwareMonitorInitialState {
        self.state
            .lock()
            .map(|g| g.initial_state)
            .unwrap_or(LibreHardwareMonitorInitialState::Fail)
    }

    pub fn snapshot(&self) -> HardwareSensorSnapshot {
        self.state
            .lock()
            .map(|g| g.snapshot.clone())
            .unwrap_or_default()
    }

    /// Updates hardware telemetry snapshot for the requested `scope`, respecting
    /// `MIN_UPDATE_INTERVAL` (100ms) unless `force == true` and honoring dGPU sleep guards.
    pub fn update(
        &self,
        force: bool,
        scope: HardwareUpdateScope,
        settings: &HardwareSensorSettingsStore,
        should_keep_dgpu_asleep: bool,
        gpu_state: GPUState,
    ) -> HardwareSensorSnapshot {
        self.update_with_precomputed(
            force,
            scope,
            settings,
            should_keep_dgpu_asleep,
            gpu_state,
            None,
            None,
        )
    }

    /// Variant of [`Self::update`] that reuses pre-fetched [`SensorsData`] and [`BatterySnapshot`]
    /// from the caller's polling tick to avoid duplicate WMI/NVAPI/IOCTL round-trips.
    #[allow(clippy::too_many_arguments)]
    pub fn update_with_precomputed(
        &self,
        force: bool,
        scope: HardwareUpdateScope,
        settings: &HardwareSensorSettingsStore,
        should_keep_dgpu_asleep: bool,
        gpu_state: GPUState,
        precomputed_sensors: Option<&SensorsData>,
        precomputed_battery: Option<&BatterySnapshot>,
    ) -> HardwareSensorSnapshot {
        if !force
            && let Ok(guard) = self.state.lock()
            && let Some(last) = guard.last_update
            && last.elapsed() < MIN_UPDATE_INTERVAL
        {
            return guard.snapshot.clone();
        }

        let mut snap = self.snapshot();

        // Resolve cached hardware names lazily
        if snap.cpu_name.is_none() {
            snap.cpu_name = self.resolve_cpu_name();
        }

        let gpu_inactive = should_keep_dgpu_asleep
            || matches!(
                gpu_state,
                GPUState::Inactive | GPUState::PoweredOff | GPUState::NvidiaGpuNotFound
            );

        let owned_sensors;
        let sensors_data: Option<&SensorsData> = if let Some(s) = precomputed_sensors {
            Some(s)
        } else if scope.contains(HardwareUpdateScope::CPU)
            || scope.contains(HardwareUpdateScope::FANS)
        {
            owned_sensors = self.sensors.get_data(should_keep_dgpu_asleep, gpu_state);
            Some(&owned_sensors)
        } else {
            None
        };

        if let Some(data) = sensors_data {
            if scope.contains(HardwareUpdateScope::CPU) {
                snap.set(SensorItem::CpuUtilization, data.cpu.utilization as f32);
                snap.set(SensorItem::CpuFrequency, data.cpu.core_clock as f32);
                snap.set(SensorItem::CpuMaxFrequency, data.cpu.max_core_clock as f32);
                snap.set(
                    SensorItem::CpuTemperature,
                    validate_temp(data.cpu.temperature as f32),
                );
            }
            if scope.contains(HardwareUpdateScope::FANS) {
                snap.set(SensorItem::CpuFanSpeed, data.cpu.fan_speed as f32);
                snap.set(SensorItem::GpuFanSpeed, data.gpu.fan_speed as f32);
                snap.set(
                    SensorItem::MotherboardTemperature,
                    validate_temp(data.motherboard_temperature as f32),
                );
            }
        }

        if scope.contains(HardwareUpdateScope::GPU) {
            let use_igpu = settings.selected_gpu_is_igpu;
            if !use_igpu && gpu_inactive {
                for item in [
                    SensorItem::GpuUtilization,
                    SensorItem::GpuFrequency,
                    SensorItem::GpuCoreTemperature,
                    SensorItem::GpuVramTemperature,
                    SensorItem::GpuPower,
                    SensorItem::GpuVramUsed,
                    SensorItem::GpuVramTotal,
                    SensorItem::GpuVramUtilization,
                ] {
                    snap.set(item, -1.0);
                }
            } else if !use_igpu {
                if let Some(data) = sensors_data {
                    snap.set(SensorItem::GpuUtilization, data.gpu.utilization as f32);
                    snap.set(SensorItem::GpuFrequency, data.gpu.core_clock as f32);
                    snap.set(
                        SensorItem::GpuCoreTemperature,
                        validate_temp(data.gpu.temperature as f32),
                    );
                } else {
                    let info = query_nvapi_gpu_info(should_keep_dgpu_asleep, gpu_state);
                    snap.set(SensorItem::GpuUtilization, info.utilization as f32);
                    snap.set(SensorItem::GpuFrequency, info.core_clock as f32);
                    snap.set(
                        SensorItem::GpuCoreTemperature,
                        validate_temp(info.temperature as f32),
                    );
                }
                if let Ok(gpu) = NvApi::get_laptop_gpu() {
                    if snap.gpu_name.is_none()
                        && let Ok(raw_name) = NvApi::get_full_name(gpu)
                    {
                        let cleaned = strip_hardware_name(&raw_name);
                        snap.gpu_name = Some(cleaned.clone());
                        if let Ok(mut g) = self.state.lock() {
                            g.cached_gpu_name = Some(cleaned);
                        }
                    }
                    if let Ok(mem) = NvApi::get_memory_info(gpu) {
                        let total_kb = mem.v2.v1.dedicated_video_memory_kb as f64;
                        let avail_kb = mem.v2.cur_available_dedicated_video_memory_kb as f64;
                        if total_kb > 0.0 {
                            let used_kb = (total_kb - avail_kb).max(0.0);
                            let total_gb = (total_kb / (1024.0 * 1024.0)) as f32;
                            let used_gb = (used_kb / (1024.0 * 1024.0)) as f32;
                            let util_pct = ((used_kb / total_kb) * 100.0) as f32;
                            snap.set(SensorItem::GpuVramTotal, total_gb);
                            snap.set(SensorItem::GpuVramUsed, used_gb);
                            snap.set(SensorItem::GpuVramUtilization, util_pct);
                        }
                    }
                }
            }
        }

        if scope.contains(HardwareUpdateScope::MEMORY)
            && let Some(mem) = query_memory_metrics()
        {
            snap.set(SensorItem::MemoryUtilization, mem.utilization_pct);
            snap.set(SensorItem::MemoryUsed, mem.used_gb);
            snap.set(SensorItem::MemoryTotal, mem.total_gb);
        }

        if scope.contains(HardwareUpdateScope::STORAGE) {
            let temps = query_internal_disk_temperatures();
            snap.set(
                SensorItem::Disk1Temperature,
                temps.first().copied().unwrap_or(-1.0),
            );
            snap.set(
                SensorItem::Disk2Temperature,
                temps.get(1).copied().unwrap_or(-1.0),
            );
        }

        let owned_bat;
        let bat_opt = if let Some(b) = precomputed_battery {
            Some(b)
        } else {
            owned_bat = self.battery.read(&self.drivers).ok();
            owned_bat.as_ref()
        };
        if let Some(bat) = bat_opt {
            snap.set(SensorItem::BatteryLevel, bat.battery_percentage as f32);
            snap.set(
                SensorItem::BatteryState,
                if bat.is_charging { 1.0 } else { 0.0 },
            );
        }

        if let Ok(mut guard) = self.state.lock() {
            guard.snapshot = snap.clone();
            guard.last_update = Some(Instant::now());
            guard.power_monitor.reset();
        }
        snap
    }

    fn resolve_cpu_name(&self) -> Option<String> {
        if let Ok(guard) = self.state.lock()
            && let Some(ref name) = guard.cached_cpu_name
        {
            return Some(name.clone());
        }
        let rows =
            llt_hw::wmi::query(llt_hw::wmi::NS_CIMV2, "SELECT Name FROM Win32_Processor").ok()?;
        let raw = rows.into_iter().find_map(|r| {
            r.get("Name")
                .and_then(llt_hw::wmi::WmiValue::as_str)
                .map(str::to_string)
        })?;
        let cleaned = strip_hardware_name(&raw);
        if let Ok(mut guard) = self.state.lock() {
            guard.cached_cpu_name = Some(cleaned.clone());
        }
        Some(cleaned)
    }
}

#[cfg(test)]
#[allow(clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn memory_status_ex_abi_size_and_live_query_work() {
        assert_eq!(size_of::<MEMORYSTATUSEX>(), 64);
        let mem = query_memory_metrics();
        assert!(mem.is_some());
        if let Some(m) = mem {
            assert!(m.total_gb > 0.5);
            assert!((0.0..=100.0).contains(&m.utilization_pct));
        }
    }

    #[test]
    fn strip_hardware_name_and_is_discrete_match_csharp_rules() {
        assert_eq!(
            strip_hardware_name("AMD Ryzen 7 7840HS w/ Radeon 780M Graphics"),
            "AMD Ryzen 7 7840HS"
        );
        assert_eq!(
            strip_hardware_name("13th Gen Intel(R) Core(TM) i7-13650HX"),
            "Intel(R) Core(TM) i7-13650HX"
        );
        assert_eq!(
            strip_hardware_name("NVIDIA GeForce RTX 4060 Laptop GPU"),
            "GeForce RTX 4060"
        );
        assert_eq!(
            strip_hardware_name("NVIDIA GeForce RTX 4070 Ti SUPER"),
            "GeForce RTX 4070 Ti SUPER"
        );

        assert!(!is_discrete_gpu(
            0x1002,
            "AMD Radeon(TM) 780M Graphics",
            "/gpu-amd/0"
        ));
        assert!(is_discrete_gpu(0x1002, "AMD Radeon RX 7700S", "/gpu-amd/1"));
        assert!(!is_discrete_gpu(
            0x8086,
            "Intel UHD Graphics",
            "/gpu-intel-integrated/0"
        ));
        assert!(is_discrete_gpu(
            0x10DE,
            "NVIDIA GeForce RTX 4060 Laptop GPU",
            "/gpu-nvidia/0"
        ));
    }

    #[test]
    fn power_monitor_rejects_spikes_and_triggers_reset_on_stuck_values() {
        let mut pm = PowerMonitor::default();
        assert_eq!(
            pm.filter(450.0),
            PowerReading {
                value: -1.0,
                reset_needed: true
            }
        );
        assert_eq!(
            pm.filter(0.0),
            PowerReading {
                value: -1.0,
                reset_needed: false
            }
        );
        assert_eq!(
            pm.filter(45.0),
            PowerReading {
                value: 45.0,
                reset_needed: false
            }
        );
        for _ in 0..9 {
            let r = pm.filter(45.0);
            assert!(!r.reset_needed);
        }
        let tenth = pm.filter(45.0);
        assert!(tenth.reset_needed);
        assert_eq!(tenth.value, -1.0);
    }
}
