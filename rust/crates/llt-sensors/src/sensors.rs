//! Unified Lenovo `SensorsController` (`FanTableProfiles` 0..5 + `FanTestDataProfile`),
//! `GetSystemTimes` CPU utilization, `CallNtPowerInformation` base clock, PDH `% Processor Performance`,
//! WMI fan/temp queries, and NVAPI GPU sensor aggregation.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use llt_hw::lenovo_wmi::{CapabilityId, other_method};
use llt_hw::wmi::{self, NS_WMI, WmiValue};
use serde::{Deserialize, Serialize};
use tracing::debug;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PdhAddEnglishCounterW,
    PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterValue, PdhOpenQueryW,
};
use windows::Win32::System::Power::{CallNtPowerInformation, ProcessorInformation};
use windows::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::core::PCWSTR;

use crate::gpu::GPUState;
use crate::nvapi::{ClockType, NvApi, PublicClockDomain};

pub const GENERIC_MAX_TEMPERATURE: i32 = 100;
const CPU_UTIL_MIN_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SensorData {
    pub utilization: i32,
    pub max_utilization: i32,
    pub core_clock: i32,
    pub max_core_clock: i32,
    pub memory_clock: i32,
    pub max_memory_clock: i32,
    pub temperature: i32,
    pub max_temperature: i32,
    pub fan_speed: i32,
    pub max_fan_speed: i32,
}

impl SensorData {
    pub const EMPTY: Self = Self {
        utilization: -1,
        max_utilization: -1,
        core_clock: -1,
        max_core_clock: -1,
        memory_clock: -1,
        max_memory_clock: -1,
        temperature: -1,
        max_temperature: -1,
        fan_speed: -1,
        max_fan_speed: -1,
    };
}

impl Default for SensorData {
    fn default() -> Self {
        Self::EMPTY
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FanData {
    pub fan_id: i32,
    pub display_number: i32,
    pub speed: i32,
    pub max_speed: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FanSpeedTable {
    pub cpu_fan_speed: i32,
    pub gpu_fan_speed: i32,
    pub system_fans: Vec<FanData>,
}

impl Default for FanSpeedTable {
    fn default() -> Self {
        Self {
            cpu_fan_speed: -1,
            gpu_fan_speed: -1,
            system_fans: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SensorsData {
    pub cpu: SensorData,
    pub gpu: SensorData,
    pub motherboard_temperature: i32,
    pub system_fans: Vec<FanData>,
}

impl Default for SensorsData {
    fn default() -> Self {
        Self::empty()
    }
}

impl SensorsData {
    pub fn empty() -> Self {
        Self {
            cpu: SensorData::EMPTY,
            gpu: SensorData::EMPTY,
            motherboard_temperature: -1,
            system_fans: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GpuInfo {
    pub utilization: i32,
    pub core_clock: i32,
    pub max_core_clock: i32,
    pub memory_clock: i32,
    pub max_memory_clock: i32,
    pub temperature: i32,
    pub max_temperature: i32,
}

impl GpuInfo {
    pub const EMPTY: Self = Self {
        utilization: -1,
        core_clock: -1,
        max_core_clock: -1,
        memory_clock: -1,
        max_memory_clock: -1,
        temperature: -1,
        max_temperature: -1,
    };
}

// ---------------------------------------------------------------------------
// Declarative Fan Table Profiles (exact parity with `SensorsController.cs`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FanTableEndpoint {
    pub sensor_id: u8,
    pub fan_id: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SystemFanDefinition {
    pub sensor_id: u8,
    pub fan_id: u8,
    pub speed_capability: CapabilityId,
    pub display_number: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueSource {
    None,
    Capability,
    FanMethod,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaxFanSpeedSource {
    CurrentTable,
    DefaultTable,
    FanTestData,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SensorProfile {
    pub cpu: FanTableEndpoint,
    pub gpu: FanTableEndpoint,
    pub required: Vec<FanTableEndpoint>,
    pub system_fans: Vec<SystemFanDefinition>,
    pub temperature_source: ValueSource,
    pub fan_speed_source: ValueSource,
    pub max_fan_speed_source: MaxFanSpeedSource,
    pub cpu_temp_sensor_id: u8,
    pub gpu_temp_sensor_id: u8,
    pub has_motherboard_temperature: bool,
}

pub fn fan_table_profiles() -> Vec<SensorProfile> {
    vec![
        // Profile 0
        SensorProfile {
            cpu: FanTableEndpoint {
                sensor_id: 4,
                fan_id: 1,
            },
            gpu: FanTableEndpoint {
                sensor_id: 5,
                fan_id: 2,
            },
            required: vec![],
            system_fans: vec![
                SystemFanDefinition {
                    sensor_id: 1,
                    fan_id: 4,
                    speed_capability: CapabilityId::SystemCurrentFanSpeed,
                    display_number: 1,
                },
                SystemFanDefinition {
                    sensor_id: 5,
                    fan_id: 5,
                    speed_capability: CapabilityId::ExtraSystemCurrentFanSpeed,
                    display_number: 2,
                },
            ],
            temperature_source: ValueSource::Capability,
            fan_speed_source: ValueSource::Capability,
            max_fan_speed_source: MaxFanSpeedSource::CurrentTable,
            cpu_temp_sensor_id: 0,
            gpu_temp_sensor_id: 0,
            has_motherboard_temperature: true,
        },
        // Profile 1
        SensorProfile {
            cpu: FanTableEndpoint {
                sensor_id: 1,
                fan_id: 1,
            },
            gpu: FanTableEndpoint {
                sensor_id: 5,
                fan_id: 2,
            },
            required: vec![],
            system_fans: vec![SystemFanDefinition {
                sensor_id: 4,
                fan_id: 4,
                speed_capability: CapabilityId::SystemCurrentFanSpeed,
                display_number: 1,
            }],
            temperature_source: ValueSource::Capability,
            fan_speed_source: ValueSource::Capability,
            max_fan_speed_source: MaxFanSpeedSource::CurrentTable,
            cpu_temp_sensor_id: 0,
            gpu_temp_sensor_id: 0,
            has_motherboard_temperature: true,
        },
        // Profile 2
        SensorProfile {
            cpu: FanTableEndpoint {
                sensor_id: 1,
                fan_id: 1,
            },
            gpu: FanTableEndpoint {
                sensor_id: 5,
                fan_id: 2,
            },
            required: vec![FanTableEndpoint {
                sensor_id: 4,
                fan_id: 1,
            }],
            system_fans: vec![],
            temperature_source: ValueSource::Capability,
            fan_speed_source: ValueSource::Capability,
            max_fan_speed_source: MaxFanSpeedSource::CurrentTable,
            cpu_temp_sensor_id: 0,
            gpu_temp_sensor_id: 0,
            has_motherboard_temperature: true,
        },
        // Profile 3
        SensorProfile {
            cpu: FanTableEndpoint {
                sensor_id: 4,
                fan_id: 1,
            },
            gpu: FanTableEndpoint {
                sensor_id: 5,
                fan_id: 2,
            },
            required: vec![],
            system_fans: vec![],
            temperature_source: ValueSource::Capability,
            fan_speed_source: ValueSource::Capability,
            max_fan_speed_source: MaxFanSpeedSource::CurrentTable,
            cpu_temp_sensor_id: 0,
            gpu_temp_sensor_id: 0,
            has_motherboard_temperature: false,
        },
        // Profile 4
        SensorProfile {
            cpu: FanTableEndpoint {
                sensor_id: 3,
                fan_id: 0,
            },
            gpu: FanTableEndpoint {
                sensor_id: 4,
                fan_id: 1,
            },
            required: vec![],
            system_fans: vec![],
            temperature_source: ValueSource::FanMethod,
            fan_speed_source: ValueSource::FanMethod,
            max_fan_speed_source: MaxFanSpeedSource::CurrentTable,
            cpu_temp_sensor_id: 3,
            gpu_temp_sensor_id: 4,
            has_motherboard_temperature: false,
        },
        // Profile 5
        SensorProfile {
            cpu: FanTableEndpoint {
                sensor_id: 0,
                fan_id: 0,
            },
            gpu: FanTableEndpoint {
                sensor_id: 0,
                fan_id: 1,
            },
            required: vec![],
            system_fans: vec![],
            temperature_source: ValueSource::FanMethod,
            fan_speed_source: ValueSource::FanMethod,
            max_fan_speed_source: MaxFanSpeedSource::DefaultTable,
            cpu_temp_sensor_id: 3,
            gpu_temp_sensor_id: 4,
            has_motherboard_temperature: false,
        },
    ]
}

pub fn fan_test_data_profile() -> SensorProfile {
    SensorProfile {
        cpu: FanTableEndpoint {
            sensor_id: 0,
            fan_id: 1,
        },
        gpu: FanTableEndpoint {
            sensor_id: 0,
            fan_id: 2,
        },
        required: vec![],
        system_fans: vec![],
        temperature_source: ValueSource::None,
        fan_speed_source: ValueSource::Capability,
        max_fan_speed_source: MaxFanSpeedSource::FanTestData,
        cpu_temp_sensor_id: 0,
        gpu_temp_sensor_id: 0,
        has_motherboard_temperature: false,
    }
}

/// Selects the first matching profile from `fan_table_profiles()` given discovered `(sensor_id, fan_id)` endpoints.
pub fn select_fan_table_profile(endpoints: &HashSet<FanTableEndpoint>) -> Option<SensorProfile> {
    for mut profile in fan_table_profiles() {
        if !endpoints.contains(&profile.cpu) || !endpoints.contains(&profile.gpu) {
            continue;
        }
        if !profile.required.iter().all(|req| endpoints.contains(req)) {
            continue;
        }
        if !profile.system_fans.is_empty() {
            profile.system_fans.retain(|sf| {
                endpoints.contains(&FanTableEndpoint {
                    sensor_id: sf.sensor_id,
                    fan_id: sf.fan_id,
                })
            });
            if profile.system_fans.is_empty() {
                continue;
            }
        }
        return Some(profile);
    }
    None
}

// ---------------------------------------------------------------------------
// Native Win32 CPU Metrics (`GetSystemTimes`, `CallNtPowerInformation`, PDH)
// ---------------------------------------------------------------------------

/// Native `PROCESSOR_POWER_INFORMATION` (`ntpoapi.h`), size = 24 bytes.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct ProcessorPowerInformation {
    pub number: u32,
    pub max_mhz: u32,
    pub current_mhz: u32,
    pub mhz_limit: u32,
    pub max_idle_state: u32,
    pub current_idle_state: u32,
}

#[inline]
fn filetime_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

/// Computes CPU utilization percentage from `GetSystemTimes` deltas (exact C# formula).
pub fn compute_cpu_utilization_percent(
    prev_idle: u64,
    prev_kernel: u64,
    prev_user: u64,
    curr_idle: u64,
    curr_kernel: u64,
    curr_user: u64,
    max_utilization: i32,
) -> Option<i32> {
    let idle_delta = curr_idle.saturating_sub(prev_idle);
    let kernel_delta = curr_kernel.saturating_sub(prev_kernel);
    let user_delta = curr_user.saturating_sub(prev_user);
    let total_sys = kernel_delta.saturating_add(user_delta);
    if total_sys == 0 {
        return None;
    }
    let busy = total_sys.saturating_sub(idle_delta);
    let pct = ((busy as f64 / total_sys as f64) * 100.0).round() as i32;
    Some(pct.clamp(0, max_utilization))
}

/// Queries CPU base clock (max `MaxMhz` across up to 32 logical processors) via `CallNtPowerInformation`.
pub fn query_cpu_base_clock_mhz() -> i32 {
    let mut sys_info = SYSTEM_INFO::default();
    // SAFETY: `sys_info` is valid out pointer.
    unsafe { GetSystemInfo(&mut sys_info) };
    let count = (sys_info.dwNumberOfProcessors as usize).clamp(1, 32);
    let mut infos = vec![ProcessorPowerInformation::default(); count];
    let byte_len = (count * size_of::<ProcessorPowerInformation>()) as u32;
    // SAFETY: Output buffer is properly sized for `count` `ProcessorPowerInformation` structs.
    let status = unsafe {
        CallNtPowerInformation(
            ProcessorInformation,
            None,
            0,
            Some(infos.as_mut_ptr().cast::<c_void>()),
            byte_len,
        )
    };
    if status.0 != 0 {
        return 0;
    }
    infos.iter().map(|p| p.max_mhz).max().unwrap_or(0) as i32
}

/// Exception-safe PDH counter wrapper matching `SafePerformanceCounter.cs`.
pub struct SafePdhCounter {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}

// SAFETY: `SafePdhCounter` is always accessed behind a `Mutex`.
unsafe impl Send for SafePdhCounter {}

impl SafePdhCounter {
    pub fn open(counter_path: &str) -> Option<Self> {
        let mut query = PDH_HQUERY::default();
        // SAFETY: Valid out handle pointer.
        if unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) } != 0 {
            return None;
        }
        let wide: Vec<u16> = counter_path
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut counter = PDH_HCOUNTER::default();
        // SAFETY: Valid PDH query handle and NUL-terminated English counter path.
        if unsafe { PdhAddEnglishCounterW(query, PCWSTR(wide.as_ptr()), 0, &mut counter) } != 0 {
            // SAFETY: Close query on failure.
            let _ = unsafe { PdhCloseQuery(query) };
            return None;
        }
        // Prime first sample.
        // SAFETY: Valid PDH query handle.
        let _ = unsafe { PdhCollectQueryData(query) };
        Some(Self { query, counter })
    }

    pub fn next_value(&self) -> Option<f64> {
        // SAFETY: Valid PDH query handle.
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return None;
        }
        let mut val = PDH_FMT_COUNTERVALUE::default();
        // SAFETY: Valid PDH counter handle and output value pointer.
        if unsafe { PdhGetFormattedCounterValue(self.counter, PDH_FMT_DOUBLE, None, &mut val) } != 0
        {
            return None;
        }
        // SAFETY: `PDH_FMT_DOUBLE` populates `Anonymous.doubleValue`.
        let v = unsafe { val.Anonymous.doubleValue };
        if v.is_finite() { Some(v) } else { None }
    }
}

impl Drop for SafePdhCounter {
    fn drop(&mut self) {
        if !self.query.is_invalid() {
            // SAFETY: Query handle owned exclusively by this struct.
            let _ = unsafe { PdhCloseQuery(self.query) };
        }
    }
}

// ---------------------------------------------------------------------------
// SensorsController
// ---------------------------------------------------------------------------

#[derive(Default)]
struct CpuUtilState {
    prev_idle: u64,
    prev_kernel: u64,
    prev_user: u64,
    last_update: Option<Instant>,
    cached: i32,
}

#[derive(Default)]
struct SensorsCache {
    profile: Option<SensorProfile>,
    probed: bool,
    cpu_base_clock: Option<i32>,
    cpu_max_core_clock: Option<i32>,
    cpu_max_fan_speed: Option<i32>,
    gpu_max_fan_speed: Option<i32>,
    system_max_fan_speeds: HashMap<(u8, u8), i32>,
    perf_counter: Option<SafePdhCounter>,
}

pub struct SensorsController {
    cpu_util: Mutex<CpuUtilState>,
    cache: Mutex<SensorsCache>,
}

impl Default for SensorsController {
    fn default() -> Self {
        Self::new()
    }
}

impl SensorsController {
    pub fn new() -> Self {
        Self {
            cpu_util: Mutex::new(CpuUtilState::default()),
            cache: Mutex::new(SensorsCache::default()),
        }
    }

    /// Primes PDH `% Processor Performance` counter and `GetSystemTimes` baseline.
    pub fn prepare(&self) {
        if let Ok(mut guard) = self.cache.lock() {
            guard.perf_counter =
                SafePdhCounter::open("\\Processor Information(_Total)\\% Processor Performance");
        }
        if let Some((idle, kernel, user)) = read_system_times()
            && let Ok(mut u) = self.cpu_util.lock()
        {
            u.prev_idle = idle;
            u.prev_kernel = kernel;
            u.prev_user = user;
            u.last_update = Some(Instant::now());
        }
    }

    pub fn is_supported(&self) -> bool {
        if let Ok(guard) = self.cache.lock()
            && guard.probed
        {
            return guard.profile.is_some();
        }
        let discovered = discover_sensor_profile();
        let supported = discovered.is_some();
        if let Ok(mut guard) = self.cache.lock() {
            guard.profile = discovered;
            guard.probed = true;
        }
        supported
    }

    pub fn active_profile(&self) -> Option<SensorProfile> {
        let _ = self.is_supported();
        self.cache.lock().ok().and_then(|g| g.profile.clone())
    }

    pub fn get_cpu_utilization(&self, max_utilization: i32) -> i32 {
        let Ok(mut state) = self.cpu_util.lock() else {
            return -1;
        };
        if let Some(last) = state.last_update
            && last.elapsed() < CPU_UTIL_MIN_INTERVAL
        {
            return state.cached;
        }
        let Some((idle, kernel, user)) = read_system_times() else {
            return state.cached;
        };
        if state.last_update.is_some()
            && let Some(pct) = compute_cpu_utilization_percent(
                state.prev_idle,
                state.prev_kernel,
                state.prev_user,
                idle,
                kernel,
                user,
                max_utilization,
            )
        {
            state.cached = pct;
        }
        state.prev_idle = idle;
        state.prev_kernel = kernel;
        state.prev_user = user;
        state.last_update = Some(Instant::now());
        state.cached
    }

    pub fn get_cpu_base_clock(&self) -> i32 {
        if let Ok(guard) = self.cache.lock()
            && let Some(v) = guard.cpu_base_clock
        {
            return v;
        }
        let mhz = query_cpu_base_clock_mhz();
        if mhz > 0
            && let Ok(mut guard) = self.cache.lock()
        {
            guard.cpu_base_clock = Some(mhz);
        }
        mhz
    }

    pub fn get_cpu_core_clock(&self) -> i32 {
        let base = self.get_cpu_base_clock();
        if base <= 0 {
            return -1;
        }
        let perf = self
            .cache
            .lock()
            .ok()
            .and_then(|mut g| {
                if g.perf_counter.is_none() {
                    g.perf_counter = SafePdhCounter::open(
                        "\\Processor Information(_Total)\\% Processor Performance",
                    );
                }
                g.perf_counter.as_ref().and_then(|c| c.next_value())
            })
            .unwrap_or(-1.0);
        if !perf.is_finite() || perf <= 0.0 {
            return -1;
        }
        let clock = ((base as f64) * (perf / 100.0)) as i32;
        if clock < 1 { -1 } else { clock }
    }

    pub fn get_cpu_max_core_clock(&self) -> i32 {
        if let Ok(guard) = self.cache.lock()
            && let Some(v) = guard.cpu_max_core_clock
        {
            return v;
        }
        let freq = query_wmi_cpu_frequency().unwrap_or_else(|| self.get_cpu_base_clock());
        if freq > 0
            && let Ok(mut guard) = self.cache.lock()
        {
            guard.cpu_max_core_clock = Some(freq);
        }
        freq
    }

    pub fn get_fan_speeds(&self) -> FanSpeedTable {
        let Some(profile) = self.active_profile() else {
            return FanSpeedTable::default();
        };
        let cpu = read_fan_speed(
            profile.fan_speed_source,
            CapabilityId::CpuCurrentFanSpeed,
            profile.cpu.fan_id,
        );
        let gpu = read_fan_speed(
            profile.fan_speed_source,
            CapabilityId::GpuCurrentFanSpeed,
            profile.gpu.fan_id,
        );
        let system_fans = self.read_system_fans(&profile);
        FanSpeedTable {
            cpu_fan_speed: cpu,
            gpu_fan_speed: gpu,
            system_fans,
        }
    }

    /// Reads complete CPU, GPU, Motherboard, and System Fan telemetry with per-metric fault isolation.
    /// Even when `LENOVO_FAN_TABLE_DATA` / `LENOVO_FAN_TEST_DATA` yields no profile (common on
    /// newer LOQ/Legion firmware), still collects CPU util/clock, NVAPI GPU metrics, and direct
    /// `LENOVO_OTHER_METHOD` CapabilityId fallback values.
    pub fn get_data(&self, should_keep_dgpu_asleep: bool, gpu_state: GPUState) -> SensorsData {
        let profile = self.active_profile();

        let cpu_util = self.get_cpu_utilization(100);
        let cpu_clock = self.get_cpu_core_clock();
        let cpu_max_clock = self.get_cpu_max_core_clock();
        let gpu_info = query_nvapi_gpu_info(should_keep_dgpu_asleep, gpu_state);

        let (
            cpu_temp,
            cpu_fan,
            cpu_max_fan,
            gpu_temp,
            gpu_fan,
            gpu_max_fan,
            mobo_temp,
            system_fans,
        ) = if let Some(ref profile) = profile {
            let cpu_temp = read_temperature(
                profile.temperature_source,
                CapabilityId::CpuCurrentTemperature,
                profile.cpu_temp_sensor_id,
            );
            let cpu_fan = read_fan_speed(
                profile.fan_speed_source,
                CapabilityId::CpuCurrentFanSpeed,
                profile.cpu.fan_id,
            );
            let cpu_max_fan = self.get_cached_max_fan_speed(
                profile.max_fan_speed_source,
                profile.cpu,
                MaxFanSlot::Cpu,
            );
            let gpu_temp = if gpu_info.temperature >= 0 {
                gpu_info.temperature
            } else {
                read_temperature(
                    profile.temperature_source,
                    CapabilityId::GpuCurrentTemperature,
                    profile.gpu_temp_sensor_id,
                )
            };
            let gpu_fan = read_fan_speed(
                profile.fan_speed_source,
                CapabilityId::GpuCurrentFanSpeed,
                profile.gpu.fan_id,
            );
            let gpu_max_fan = self.get_cached_max_fan_speed(
                profile.max_fan_speed_source,
                profile.gpu,
                MaxFanSlot::Gpu,
            );
            let mobo_temp = if profile.has_motherboard_temperature {
                other_method::get_feature_value(CapabilityId::MotherboardCurrentTemperature)
                    .unwrap_or(-1)
            } else {
                -1
            };
            let system_fans = self.read_system_fans(profile);
            (
                cpu_temp,
                cpu_fan,
                cpu_max_fan,
                gpu_temp,
                gpu_fan,
                gpu_max_fan,
                mobo_temp,
                system_fans,
            )
        } else {
            let cpu_temp = read_temperature(
                ValueSource::Capability,
                CapabilityId::CpuCurrentTemperature,
                0,
            );
            let cpu_fan =
                read_fan_speed(ValueSource::Capability, CapabilityId::CpuCurrentFanSpeed, 0);
            let gpu_temp = if gpu_info.temperature >= 0 {
                gpu_info.temperature
            } else {
                read_temperature(
                    ValueSource::Capability,
                    CapabilityId::GpuCurrentTemperature,
                    0,
                )
            };
            let gpu_fan =
                read_fan_speed(ValueSource::Capability, CapabilityId::GpuCurrentFanSpeed, 0);
            let mobo_temp =
                other_method::get_feature_value(CapabilityId::MotherboardCurrentTemperature)
                    .unwrap_or(-1);
            (
                cpu_temp,
                cpu_fan,
                -1,
                gpu_temp,
                gpu_fan,
                -1,
                mobo_temp,
                Vec::new(),
            )
        };

        let gpu_max_temp = if gpu_info.max_temperature >= 0 {
            gpu_info.max_temperature
        } else {
            GENERIC_MAX_TEMPERATURE
        };

        SensorsData {
            cpu: SensorData {
                utilization: cpu_util,
                max_utilization: 100,
                core_clock: cpu_clock,
                max_core_clock: cpu_max_clock,
                memory_clock: -1,
                max_memory_clock: -1,
                temperature: cpu_temp,
                max_temperature: GENERIC_MAX_TEMPERATURE,
                fan_speed: cpu_fan,
                max_fan_speed: cpu_max_fan,
            },
            gpu: SensorData {
                utilization: gpu_info.utilization,
                max_utilization: 100,
                core_clock: gpu_info.core_clock,
                max_core_clock: gpu_info.max_core_clock,
                memory_clock: gpu_info.memory_clock,
                max_memory_clock: gpu_info.max_memory_clock,
                temperature: gpu_temp,
                max_temperature: gpu_max_temp,
                fan_speed: gpu_fan,
                max_fan_speed: gpu_max_fan,
            },
            motherboard_temperature: mobo_temp,
            system_fans,
        }
    }

    fn read_system_fans(&self, profile: &SensorProfile) -> Vec<FanData> {
        profile
            .system_fans
            .iter()
            .map(|sf| {
                let speed =
                    read_fan_speed(profile.fan_speed_source, sf.speed_capability, sf.fan_id);
                let max_speed = self.get_cached_max_fan_speed(
                    profile.max_fan_speed_source,
                    FanTableEndpoint {
                        sensor_id: sf.sensor_id,
                        fan_id: sf.fan_id,
                    },
                    MaxFanSlot::System(sf.sensor_id, sf.fan_id),
                );
                FanData {
                    fan_id: sf.fan_id as i32,
                    display_number: sf.display_number,
                    speed,
                    max_speed,
                }
            })
            .collect()
    }

    fn get_cached_max_fan_speed(
        &self,
        source: MaxFanSpeedSource,
        endpoint: FanTableEndpoint,
        slot: MaxFanSlot,
    ) -> i32 {
        if let Ok(guard) = self.cache.lock() {
            let hit = match slot {
                MaxFanSlot::Cpu => guard.cpu_max_fan_speed,
                MaxFanSlot::Gpu => guard.gpu_max_fan_speed,
                MaxFanSlot::System(s, f) => guard.system_max_fan_speeds.get(&(s, f)).copied(),
            };
            if let Some(v) = hit {
                return v;
            }
        }
        let val = query_max_fan_speed(source, endpoint).unwrap_or(-1);
        if val > 0
            && let Ok(mut guard) = self.cache.lock()
        {
            match slot {
                MaxFanSlot::Cpu => guard.cpu_max_fan_speed = Some(val),
                MaxFanSlot::Gpu => guard.gpu_max_fan_speed = Some(val),
                MaxFanSlot::System(s, f) => {
                    guard.system_max_fan_speeds.insert((s, f), val);
                }
            }
        }
        val
    }
}

#[derive(Clone, Copy)]
enum MaxFanSlot {
    Cpu,
    Gpu,
    System(u8, u8),
}

/// Queries NVAPI GPU metrics (utilization, current/boost clocks with RAM-type divider + P0 OC delta, thermal).
pub fn query_nvapi_gpu_info(should_keep_dgpu_asleep: bool, gpu_state: GPUState) -> GpuInfo {
    if should_keep_dgpu_asleep || gpu_state == GPUState::PoweredOff {
        return GpuInfo::EMPTY;
    }
    if NvApi::initialize().is_err() {
        return GpuInfo::EMPTY;
    }
    let Ok(gpu) = NvApi::get_laptop_gpu() else {
        return GpuInfo::EMPTY;
    };

    let utilization = NvApi::get_dynamic_pstates_info(gpu)
        .map(|u| {
            let gpu_pct = u.utilization[0].percentage as i32;
            let vid_pct = u.utilization[2].percentage as i32;
            gpu_pct.max(vid_pct).min(100)
        })
        .unwrap_or(-1);

    let ram_div = NvApi::get_ram_type(gpu)
        .map(|r| r.clock_divisor())
        .unwrap_or(1);

    let (core_clock, memory_clock) = NvApi::get_clock_frequencies(gpu, ClockType::Current)
        .map(|c| {
            let gfx = c.domains[PublicClockDomain::Graphics as usize].frequency_khz as i32 / 1000;
            let mem = (c.domains[PublicClockDomain::Memory as usize].frequency_khz as i32 / 1000)
                / ram_div;
            (gfx, mem)
        })
        .unwrap_or((-1, -1));

    let (mut max_core_clock, mut max_memory_clock) =
        NvApi::get_clock_frequencies(gpu, ClockType::Boost)
            .map(|c| {
                let gfx =
                    c.domains[PublicClockDomain::Graphics as usize].frequency_khz as i32 / 1000;
                let mem = (c.domains[PublicClockDomain::Memory as usize].frequency_khz as i32
                    / 1000)
                    / ram_div;
                (gfx, mem)
            })
            .unwrap_or((-1, -1));

    if let Ok(ps) = NvApi::get_pstates20(gpu) {
        let n_ps = (ps.base.num_pstates as usize).min(16);
        let n_clk = (ps.base.num_clocks as usize).min(8);
        if let Some(p0) = ps.base.pstates[..n_ps].iter().find(|s| s.state_id == 0) {
            if n_clk > 0 && max_core_clock >= 0 {
                max_core_clock += p0.clocks[0].freq_delta_khz.delta_value / 1000;
            }
            if n_clk > 1 && max_memory_clock >= 0 {
                max_memory_clock += p0.clocks[1].freq_delta_khz.delta_value / 1000;
            }
        }
    }

    let (temperature, max_temperature) = NvApi::get_thermal_settings(gpu)
        .map(|t| {
            if t.count > 0 {
                (t.sensors[0].current_temp, t.sensors[0].default_max_temp)
            } else {
                (-1, -1)
            }
        })
        .unwrap_or((-1, -1));

    GpuInfo {
        utilization,
        core_clock,
        max_core_clock,
        memory_clock,
        max_memory_clock,
        temperature,
        max_temperature,
    }
}

fn read_system_times() -> Option<(u64, u64, u64)> {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: Valid output FILETIME pointers.
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    Some((
        filetime_to_u64(idle),
        filetime_to_u64(kernel),
        filetime_to_u64(user),
    ))
}

fn discover_sensor_profile() -> Option<SensorProfile> {
    if let Ok(rows) = wmi::query(
        NS_WMI,
        "SELECT Sensor_ID, Fan_Id FROM LENOVO_FAN_TABLE_DATA",
    ) {
        let mut endpoints = HashSet::new();
        for row in rows {
            if let (Some(sensor_id), Some(fan_id)) = (
                row.get("Sensor_ID").and_then(WmiValue::as_u32),
                row.get("Fan_Id").and_then(WmiValue::as_u32),
            ) {
                endpoints.insert(FanTableEndpoint {
                    sensor_id: sensor_id as u8,
                    fan_id: fan_id as u8,
                });
            }
        }
        if let Some(profile) = select_fan_table_profile(&endpoints) {
            return Some(profile);
        }
    }

    // Fallback: LENOVO_FAN_TEST_DATA (fan 1 or fan 2 present)
    if let Ok(rows) = wmi::query(NS_WMI, "SELECT FanId FROM LENOVO_FAN_TEST_DATA") {
        for row in rows {
            if let Some(ids) = row.get("FanId").and_then(WmiValue::as_u32_vec)
                && (ids.contains(&1) || ids.contains(&2))
            {
                return Some(fan_test_data_profile());
            }
        }
    }
    None
}

fn read_temperature(source: ValueSource, capability_id: CapabilityId, sensor_id: u8) -> i32 {
    let raw = match source {
        ValueSource::None => return -1,
        ValueSource::Capability => other_method::get_feature_value(capability_id).unwrap_or(-1),
        ValueSource::FanMethod => query_wmi_fan_method_temp(sensor_id).unwrap_or(-1),
    };
    if raw < 1 { -1 } else { raw }
}

fn read_fan_speed(source: ValueSource, capability_id: CapabilityId, fan_id: u8) -> i32 {
    match source {
        ValueSource::None => -1,
        ValueSource::Capability => other_method::get_feature_value(capability_id).unwrap_or(-1),
        ValueSource::FanMethod => query_wmi_fan_method_speed(fan_id).unwrap_or(-1),
    }
}

fn query_wmi_fan_method_temp(sensor_id: u8) -> Option<i32> {
    let res = wmi::call_method(
        NS_WMI,
        "SELECT * FROM LENOVO_FAN_METHOD",
        "Fan_GetCurrentSensorTemperature",
        &[("SensorID", WmiValue::I32(sensor_id as i32))],
    )
    .ok()?;
    res.get("CurrentSensorTemperature")
        .and_then(WmiValue::as_i32)
}

fn query_wmi_fan_method_speed(fan_id: u8) -> Option<i32> {
    let res = wmi::call_method(
        NS_WMI,
        "SELECT * FROM LENOVO_FAN_METHOD",
        "Fan_GetCurrentFanSpeed",
        &[("FanID", WmiValue::I32(fan_id as i32))],
    )
    .ok()?;
    res.get("CurrentFanSpeed").and_then(WmiValue::as_i32)
}

fn query_wmi_cpu_frequency() -> Option<i32> {
    let res = wmi::call_method(
        NS_WMI,
        "SELECT * FROM LENOVO_GAMEZONE_DATA",
        "GetCPUFrequency",
        &[],
    )
    .ok()?;
    let val = res.get("Data").and_then(WmiValue::as_i32)?;
    let low = val & 0xFFFF;
    let high = (val >> 16) & 0xFFFF;
    let freq = low.max(high);
    if freq > 0 { Some(freq) } else { None }
}

fn query_max_fan_speed(source: MaxFanSpeedSource, endpoint: FanTableEndpoint) -> Option<i32> {
    match source {
        MaxFanSpeedSource::CurrentTable | MaxFanSpeedSource::DefaultTable => {
            let prop = if source == MaxFanSpeedSource::CurrentTable {
                "CurrentFanMaxSpeed"
            } else {
                "DefaultFanMaxSpeed"
            };
            let query = format!(
                "SELECT {prop} FROM LENOVO_FAN_TABLE_DATA WHERE Sensor_ID = {} AND Fan_Id = {}",
                endpoint.sensor_id, endpoint.fan_id
            );
            let rows = wmi::query(NS_WMI, &query).ok()?;
            rows.into_iter()
                .filter_map(|r| r.get(prop).and_then(WmiValue::as_i32))
                .max()
                .filter(|&v| v > 0)
        }
        MaxFanSpeedSource::FanTestData => {
            let rows = wmi::query(
                NS_WMI,
                "SELECT FanId, FanMaxSpeed FROM LENOVO_FAN_TEST_DATA",
            )
            .ok()?;
            for row in rows {
                if let (Some(ids), Some(speeds)) = (
                    row.get("FanId").and_then(WmiValue::as_u32_vec),
                    row.get("FanMaxSpeed").and_then(WmiValue::as_u32_vec),
                ) && let Some(idx) = ids.iter().position(|&id| id == endpoint.fan_id as u32)
                    && let Some(&spd) = speeds.get(idx)
                {
                    let v = spd as i32;
                    if v > -1 {
                        debug!("FanTestData max speed for fan {} = {}", endpoint.fan_id, v);
                        return Some(v);
                    }
                }
            }
            None
        }
    }
}

#[cfg(test)]
#[allow(clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn processor_power_information_abi_size_matches_windows_ntpoapi() {
        assert_eq!(size_of::<ProcessorPowerInformation>(), 24);
    }

    #[test]
    fn fan_table_profile_selection_matches_priority_and_system_fan_filtering() {
        // Profile 0 with only SystemFan #1 present (extra fan #2 absent -> filtered to 1)
        let mut ep0 = HashSet::new();
        ep0.insert(FanTableEndpoint {
            sensor_id: 4,
            fan_id: 1,
        });
        ep0.insert(FanTableEndpoint {
            sensor_id: 5,
            fan_id: 2,
        });
        ep0.insert(FanTableEndpoint {
            sensor_id: 1,
            fan_id: 4,
        });
        let p0 = select_fan_table_profile(&ep0);
        assert!(p0.is_some());
        if let Some(p) = p0 {
            assert_eq!(p.system_fans.len(), 1);
            assert_eq!(p.system_fans[0].display_number, 1);
            assert!(p.has_motherboard_temperature);
        }

        // Profile 3 when (4,1) and (5,2) present without system fans
        let mut ep3 = HashSet::new();
        ep3.insert(FanTableEndpoint {
            sensor_id: 4,
            fan_id: 1,
        });
        ep3.insert(FanTableEndpoint {
            sensor_id: 5,
            fan_id: 2,
        });
        let p3 = select_fan_table_profile(&ep3);
        assert!(p3.is_some());
        if let Some(p) = p3 {
            assert!(p.system_fans.is_empty());
            assert!(!p.has_motherboard_temperature);
        }

        // Profile 4 legacy FanMethod
        let mut ep4 = HashSet::new();
        ep4.insert(FanTableEndpoint {
            sensor_id: 3,
            fan_id: 0,
        });
        ep4.insert(FanTableEndpoint {
            sensor_id: 4,
            fan_id: 1,
        });
        let p4 = select_fan_table_profile(&ep4);
        assert!(p4.is_some());
        if let Some(p) = p4 {
            assert_eq!(p.temperature_source, ValueSource::FanMethod);
            assert_eq!(p.cpu_temp_sensor_id, 3);
            assert_eq!(p.gpu_temp_sensor_id, 4);
        }
    }

    #[test]
    fn cpu_utilization_and_live_base_clock_work() {
        let pct = compute_cpu_utilization_percent(100, 200, 100, 125, 250, 150, 100);
        // kernel_delta=50, user_delta=50 => total=100, idle_delta=25 => busy=75 => 75%
        assert_eq!(pct, Some(75));

        let base = query_cpu_base_clock_mhz();
        assert!(base > 0, "expected positive CPU base clock MHz on host");
    }
}
