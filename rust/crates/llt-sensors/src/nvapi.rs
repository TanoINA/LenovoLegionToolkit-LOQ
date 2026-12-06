//! Pure-Rust dynamic FFI bindings for `nvapi64.dll` via `nvapi_QueryInterface`.
//!
//! Covers every public, private, and PCF NVAPI call used by Lenovo Legion Toolkit
//! (`SensorsController`, `GPUController`, `GPUOverclockController`, and `GodModeController`).

use std::ffi::c_void;
use std::mem::{size_of, transmute};
use std::sync::{Mutex, OnceLock};

use thiserror::Error;
use tracing::{debug, warn};
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::{PCSTR, PCWSTR};

pub type PhysicalGpuHandle = usize;
pub type DisplayHandle = usize;

pub const MAX_PHYSICAL_GPUS: usize = 64;
pub const MAX_ACTIVE_APPS: usize = 128;
pub const MAX_NVAPI_INIT_RETRIES: usize = 3;

#[inline]
pub const fn make_nvapi_version(struct_size: usize, version: u32) -> u32 {
    (struct_size as u32) | (version << 16)
}

/// Exact `NvAPI_QueryInterface` function IDs verified against `LLT.NvAPIWrapper.Net`.
pub mod fn_id {
    pub const INITIALIZE: u32 = 0x0150_E828;
    pub const UNLOAD: u32 = 0xD22B_DD7E;
    pub const ENUM_PHYSICAL_GPUS: u32 = 0xE5AC_921F;
    pub const GPU_GET_SYSTEM_TYPE: u32 = 0xBAAA_BFCC;
    pub const GET_GPU_ID_FROM_PHYSICAL_GPU: u32 = 0x6533_EA3E;
    pub const ENUM_NVIDIA_DISPLAY_HANDLE: u32 = 0x9ABD_D40D;
    pub const GET_PHYSICAL_GPUS_FROM_DISPLAY: u32 = 0x34EF_9506;
    pub const GPU_GET_CONNECTED_DISPLAY_IDS: u32 = 0x0078_DBA2;
    pub const GPU_GET_PCI_IDENTIFIERS: u32 = 0x2DDF_B66E;
    pub const GPU_GET_FULL_NAME: u32 = 0xCEEE_8E9F;
    pub const GPU_GET_RAM_TYPE: u32 = 0x57F7_CAAC;
    pub const GPU_GET_MEMORY_INFO: u32 = 0x07F9_B368;
    pub const GPU_GET_DYNAMIC_PSTATES_INFO_EX: u32 = 0x60DE_D2ED;
    pub const GPU_GET_ALL_CLOCK_FREQUENCIES: u32 = 0xDCB6_16C3;
    pub const GPU_GET_THERMAL_SETTINGS: u32 = 0xE364_0A56;
    pub const GPU_GET_CURRENT_PSTATE: u32 = 0x927D_A4F6;
    pub const GPU_GET_PSTATES_INFO_EX: u32 = 0x843C_0256;
    pub const GPU_GET_PSTATES20: u32 = 0x6FF8_1213;
    pub const GPU_SET_PSTATES20: u32 = 0x0F4D_AE6B;

    // Private NVAPI functions
    pub const GPU_ENABLE_DYNAMIC_PSTATES: u32 = 0xFA57_9A0F;
    pub const GPU_ENABLE_OVERCLOCKED_PSTATES: u32 = 0xB23B_70EE;
    pub const GPU_QUERY_ACTIVE_APPS: u32 = 0x65B1_C5F5;
    pub const GPU_GET_COPROC_INFO: u32 = 0x0191_85BE;
    pub const GPU_GET_GC6_DEBUG_INFO: u32 = 0x7BF8_5571;
    pub const GPU_SET_RATED_TDP_CONTROL: u32 = 0xC9E9_BB33;
    pub const GPU_GET_CLOCK_BOOST_MASK: u32 = 0x507B_4B59;
    pub const GPU_GET_CLOCK_BOOST_RANGES: u32 = 0x64B4_3A6A;
    pub const GPU_GET_CLIENT_CLK_VF_POINTS_STATUS: u32 = 0x2153_7AD4;
    pub const GPU_GET_CLOCK_BOOST_TABLE: u32 = 0x23F1_B133;
    pub const GPU_SET_CLOCK_BOOST_TABLE: u32 = 0x0733_E009;
    pub const GPU_GET_CLOCK_BOOST_LOCK: u32 = 0xE440_B867;
    pub const GPU_SET_CLOCK_BOOST_LOCK: u32 = 0x3944_2CFB;

    // NVAPI PCF power control
    pub const PCF_MODE1_INITIALIZE: u32 = 0xAD29_8D3F;
    pub const PCF_MODE1_UNLOAD: u32 = 0xD7C6_1344;
    pub const PCF_GLOBAL_UNLOAD: u32 = 0xD22B_DD7E;
    pub const PCF_GET_MASTER_INFO: u32 = 0x1071_DBD3;
    pub const PCF_CONTROLLER_GET_CONTROL: u32 = 0x9345_6591;
    pub const PCF_CONTROLLER_SET_CONTROL: u32 = 0xB787_34AB;
    pub const PCF_DYNAMIC_BOOST_GET_STATUS: u32 = 0xC800_68A1;
    pub const PCF_DYNAMIC_BOOST_SET_STATUS: u32 = 0x1504_FC3D;
}

pub mod status {
    pub const OK: i32 = 0;
    pub const ERROR: i32 = -1;
    pub const LIBRARY_NOT_FOUND: i32 = -2;
    pub const NO_IMPLEMENTATION: i32 = -3;
    pub const API_NOT_INITIALIZED: i32 = -4;
    pub const INVALID_ARGUMENT: i32 = -5;
    pub const NVIDIA_DEVICE_NOT_FOUND: i32 = -6;
    pub const END_ENUMERATION: i32 = -7;
    pub const INVALID_HANDLE: i32 = -8;
    pub const INCOMPATIBLE_STRUCTURE_VERSION: i32 = -9;
    pub const HANDLE_INVALIDATED: i32 = -10;
    pub const EXPECTED_PHYSICAL_GPU_HANDLE: i32 = -101;
    pub const NOT_SUPPORTED: i32 = -104;
    pub const PORT_ID_NOT_FOUND: i32 = -105;
    pub const GPU_NOT_POWERED: i32 = -220;
}

#[derive(Debug, Error)]
pub enum NvApiError {
    #[error("nvapi64.dll not available")]
    LibraryNotFound,
    #[error("NVAPI function 0x{0:08X} not exported")]
    FunctionNotFound(u32),
    #[error("NVAPI returned error status {0}")]
    Status(i32),
    #[error("no NVIDIA laptop GPU found")]
    NoLaptopGpu,
}

impl NvApiError {
    pub fn is_power_or_handle_loss(&self) -> bool {
        matches!(
            self,
            Self::Status(
                status::GPU_NOT_POWERED
                    | status::PORT_ID_NOT_FOUND
                    | status::NVIDIA_DEVICE_NOT_FOUND
                    | status::HANDLE_INVALIDATED
            )
        )
    }

    pub fn is_powered_off(&self) -> bool {
        matches!(
            self,
            Self::Status(status::GPU_NOT_POWERED | status::PORT_ID_NOT_FOUND)
        )
    }
}

#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemType {
    Unknown = 0,
    Laptop = 1,
    Desktop = 2,
}

impl SystemType {
    pub fn from_raw(v: i32) -> Self {
        match v {
            1 => Self::Laptop,
            2 => Self::Desktop,
            _ => Self::Unknown,
        }
    }
}

#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublicClockDomain {
    Graphics = 0,
    Memory = 4,
    Voltage = 6,
    Processor = 7,
    Video = 8,
    Undefined = 32,
}

#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockType {
    Current = 0,
    Base = 1,
    Boost = 2,
}

#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuRamType {
    Unknown = 0,
    Gddr5 = 8,
    Gddr5x = 10,
    Gddr6 = 14,
    Gddr6x = 15,
    Gddr7 = 16,
}

impl GpuRamType {
    pub fn from_raw(v: u32) -> Self {
        match v {
            8 => Self::Gddr5,
            10 => Self::Gddr5x,
            14 => Self::Gddr6,
            15 => Self::Gddr6x,
            16 => Self::Gddr7,
            _ => Self::Unknown,
        }
    }

    /// Memory clock divisor matching `AbstractSensorsController.GetGPUInfoAsync`.
    pub fn clock_divisor(self) -> i32 {
        match self {
            Self::Gddr5 | Self::Gddr5x => 2,
            Self::Gddr6 | Self::Gddr6x => 4,
            Self::Gddr7 => 8,
            Self::Unknown => 1,
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoprocPowerState {
    GcOff = 0,
    Active = 1,
    Gc6 = 2,
    Idle = 3,
    Unknown = 0xFF,
}

impl CoprocPowerState {
    pub fn from_raw(v: u8) -> Self {
        match v {
            0 => Self::GcOff,
            1 => Self::Active,
            2 => Self::Gc6,
            3 => Self::Idle,
            _ => Self::Unknown,
        }
    }
}

pub mod gc6_blocker {
    pub const NONE: u32 = 0;
    pub const MISC: u32 = 0x1;
    pub const SOFTWARE_DISABLED: u32 = 0x2;
    pub const DDI_ACQUIRE: u32 = 0x4;
    pub const BUS_SCAN: u32 = 0x8;
    pub const POWER_EVENT: u32 = 0x10;
    pub const PS_RULE: u32 = 0x20;
    pub const ACPI: u32 = 0x40;
    pub const DEVICE: u32 = 0x80;
    pub const OUTSTANDING_LOCK: u32 = 0x100;
    pub const CPU_VISIBLE_SURFACE: u32 = 0x200;
    pub const SRLESS_MONITOR: u32 = 0x400;
    pub const AUDIO_MONITOR: u32 = 0x800;
    pub const FLIP: u32 = 0x1000;
    pub const COMMAND_BUFFER: u32 = 0x2000;
    pub const DEFERRED_WORK: u32 = 0x4000;
    pub const SR_INACTIVE: u32 = 0x8000;
    pub const REF_RESOURCE_MANAGER: u32 = 0x10000;
    pub const REF_MS_HYBRID: u32 = 0x20000;
}

// ---------------------------------------------------------------------------
// Native C Structs (sizes & version words verified against NvAPIWrapper.dll)
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PrivateActiveApplicationV2 {
    pub version: u32,
    pub process_id: u32,
    pub process_name: [u8; 256],
}

impl Default for PrivateActiveApplicationV2 {
    fn default() -> Self {
        Self {
            version: make_nvapi_version(size_of::<Self>(), 2),
            process_id: 0,
            process_name: [0; 256],
        }
    }
}

impl PrivateActiveApplicationV2 {
    pub fn process_name_str(&self) -> String {
        let len = self
            .process_name
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(self.process_name.len());
        String::from_utf8_lossy(&self.process_name[..len]).into_owned()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoprocInfo {
    pub status: u32,
    pub flags: u32,
    pub power_state: CoprocPowerState,
    pub not_enter_gc6_reason: u32,
    pub not_enter_gcoff_reason: u32,
    pub rtd3_flags: u32,
    pub gc6_flags: u32,
    pub gcoff_version: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CoprocInfoV7 {
    pub version: u32,
    pub body: [u8; 92],
}

impl Default for CoprocInfoV7 {
    fn default() -> Self {
        Self {
            version: make_nvapi_version(size_of::<Self>(), 7),
            body: [0; 92],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CoprocInfoV8 {
    pub version: u32,
    pub body: [u8; 104],
}

impl Default for CoprocInfoV8 {
    fn default() -> Self {
        Self {
            version: make_nvapi_version(size_of::<Self>(), 8),
            body: [0; 104],
        }
    }
}

fn parse_coproc_body(body: &[u8]) -> CoprocInfo {
    let read_u32 = |abs_off: usize| -> u32 {
        let idx = abs_off.saturating_sub(4);
        body.get(idx..idx + 4)
            .and_then(|s| s.try_into().ok())
            .map(u32::from_le_bytes)
            .unwrap_or(0)
    };
    // Offset +0x24 in the full struct is index 0x20 inside `body`.
    let raw_power = body.get(0x20).copied().unwrap_or(0xFF);
    CoprocInfo {
        status: read_u32(0x04),
        flags: read_u32(0x08),
        power_state: CoprocPowerState::from_raw(raw_power),
        not_enter_gc6_reason: read_u32(0x28),
        not_enter_gcoff_reason: read_u32(0x2C),
        rtd3_flags: read_u32(0x30),
        gc6_flags: read_u32(0x38),
        gcoff_version: read_u32(0x3C),
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Gc6DebugInfoV2 {
    pub version: u32,
    pub flags: u32,
    pub blocker_flags: u32,
}

impl Default for Gc6DebugInfoV2 {
    fn default() -> Self {
        Self {
            version: make_nvapi_version(size_of::<Self>(), 2),
            flags: 0,
            blocker_flags: 0,
        }
    }
}

impl Gc6DebugInfoV2 {
    pub fn has_vbios_support(&self) -> bool {
        (self.flags & 0x3) != 0
    }

    pub fn has_sbios_support(&self) -> bool {
        (self.flags & 0x4) != 0
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct PrivateRatedTdpControlV1 {
    pub version: u32,
    pub flag: u32,
    pub mode: u32,
}

impl PrivateRatedTdpControlV1 {
    pub fn enable_rated_tdp() -> Self {
        Self {
            version: make_nvapi_version(size_of::<Self>(), 1),
            flag: 1,
            mode: 3,
        }
    }

    pub fn clear_rated_tdp() -> Self {
        Self {
            version: make_nvapi_version(size_of::<Self>(), 1),
            flag: 1,
            mode: 0,
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct ClockBoostLockEntry {
    pub clock_domain: i32,
    pub mode: u32,
    pub lock_mode: u32,
    pub value: u32,
    pub voltage_in_micro_v: u32,
    pub flag: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PrivateClockBoostLockV2 {
    pub version: u32,
    pub unknown: u32,
    pub count: u32,
    pub locks: [ClockBoostLockEntry; 32],
}

impl Default for PrivateClockBoostLockV2 {
    fn default() -> Self {
        Self {
            version: make_nvapi_version(size_of::<Self>(), 2),
            unknown: 0,
            count: 0,
            locks: [ClockBoostLockEntry::default(); 32],
        }
    }
}

impl PrivateClockBoostLockV2 {
    pub fn query_voltage_lock() -> Self {
        let mut s = Self {
            count: 1,
            ..Default::default()
        };
        s.locks[0].clock_domain = PublicClockDomain::Voltage as i32;
        s
    }

    pub fn voltage_lock(voltage_uv: u32) -> Self {
        let mut s = Self {
            count: 1,
            ..Default::default()
        };
        s.locks[0] = ClockBoostLockEntry {
            clock_domain: PublicClockDomain::Voltage as i32,
            mode: 0,
            lock_mode: 3, // Manual
            value: 0,
            voltage_in_micro_v: voltage_uv,
            flag: 0,
        };
        s
    }

    pub fn voltage_reset() -> Self {
        let mut s = Self {
            count: 1,
            ..Default::default()
        };
        s.locks[0].clock_domain = PublicClockDomain::Voltage as i32;
        s
    }

    pub fn pstate_lock(state_id: u32) -> Self {
        let mut s = Self {
            count: 4,
            ..Default::default()
        };
        s.locks[0].clock_domain = 0;
        s.locks[1].clock_domain = 1;
        s.locks[2] = ClockBoostLockEntry {
            clock_domain: 4,
            lock_mode: 1,
            voltage_in_micro_v: state_id,
            ..Default::default()
        };
        s.locks[3] = ClockBoostLockEntry {
            clock_domain: 5,
            lock_mode: 1,
            voltage_in_micro_v: state_id,
            ..Default::default()
        };
        s
    }

    pub fn pstate_and_frequency_lock(state_id: u32, freq_khz: u32) -> Self {
        let mut s = Self::pstate_lock(state_id);
        s.locks[0].lock_mode = 2;
        s.locks[0].voltage_in_micro_v = freq_khz;
        s.locks[1].lock_mode = 2;
        s.locks[1].voltage_in_micro_v = freq_khz;
        s
    }

    pub fn dynamic_reset() -> Self {
        let mut s = Self {
            count: 4,
            ..Default::default()
        };
        s.locks[0].clock_domain = 0;
        s.locks[1].clock_domain = 1;
        s.locks[2].clock_domain = 4;
        s.locks[3].clock_domain = 5;
        s
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ClockBoostMaskEntry {
    pub unknown: [u32; 4],
    pub mem_delta: i32,
    pub gpu_delta: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PrivateClockBoostMasksV1 {
    pub version: u32,
    pub masks: [u32; 8],
    pub unknown1: [u32; 8],
    pub entries: [ClockBoostMaskEntry; 255],
}

impl Default for PrivateClockBoostMasksV1 {
    fn default() -> Self {
        Self {
            version: make_nvapi_version(size_of::<Self>(), 1),
            masks: [0; 8],
            unknown1: [0; 8],
            entries: [ClockBoostMaskEntry::default(); 255],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ClockBoostRange {
    pub unknown1: u32,
    pub clock_domain: i32,
    pub unknown2_9: [u32; 8],
    pub range_maximum_khz: i32,
    pub range_minimum_khz: i32,
    pub point_index_range: i32,
    pub unknown10_14: [u32; 5],
}

impl ClockBoostRange {
    pub fn first_point_index(&self) -> usize {
        (self.point_index_range & 0xFF) as usize
    }

    pub fn last_point_index(&self) -> usize {
        ((self.point_index_range >> 8) & 0xFF) as usize
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PrivateClockBoostRangesV1 {
    pub version: u32,
    pub clock_domain_mask: u32,
    pub unknown: [u32; 8],
    pub ranges: [ClockBoostRange; 32],
}

impl Default for PrivateClockBoostRangesV1 {
    fn default() -> Self {
        Self {
            version: make_nvapi_version(size_of::<Self>(), 1),
            clock_domain_mask: 0,
            unknown: [0; 8],
            ranges: [ClockBoostRange::default(); 32],
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct VfPoint {
    pub freq_khz: u32,
    pub voltage_uv: u32,
    pub reserved: [u32; 5],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PrivateClientClkVfPointsStatusV1 {
    pub version: u32,
    pub reserved_header: [u32; 17],
    pub points: [VfPoint; 254],
    pub reserved_trailing: [u32; 6],
}

impl PrivateClientClkVfPointsStatusV1 {
    pub fn with_version_and_mask(struct_version: u32, mask: &PrivateClockBoostMasksV1) -> Self {
        let mut reserved_header = [0u32; 17];
        reserved_header[0..8].copy_from_slice(&mask.masks);
        reserved_header[8..16].copy_from_slice(&mask.unknown1);
        Self {
            version: make_nvapi_version(size_of::<Self>(), struct_version),
            reserved_header,
            points: [VfPoint::default(); 254],
            reserved_trailing: [0; 6],
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct GpuDeltaEntry {
    pub point_mode: u32,
    pub unknown2_5: [u32; 4],
    pub frequency_delta_khz: i32,
    pub unknown7_9: [u32; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PrivateClockBoostTableV1 {
    pub version: u32,
    pub masks: [u32; 8],
    pub unknown1: [u32; 8],
    pub gpu_deltas: [GpuDeltaEntry; 255],
}

impl PrivateClockBoostTableV1 {
    pub fn with_version_and_mask(struct_version: u32, mask: &PrivateClockBoostMasksV1) -> Self {
        Self {
            version: make_nvapi_version(size_of::<Self>(), struct_version),
            masks: mask.masks,
            unknown1: mask.unknown1,
            gpu_deltas: [GpuDeltaEntry::default(); 255],
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct PerformanceStates20ParameterDelta {
    pub delta_value: i32,
    pub range_min: i32,
    pub range_max: i32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct PerformanceStates20ClockEntryV1 {
    pub domain_id: i32,
    pub clock_type: i32,
    pub flags: u32,
    pub freq_delta_khz: PerformanceStates20ParameterDelta,
    /// Single: `[0] = freq_khz`.
    /// Range: `[0] = min_freq_khz, [1] = max_freq_khz, [2] = voltage_domain_id, [3] = min_uv, [4] = max_uv`.
    pub data: [u32; 5],
}

impl PerformanceStates20ClockEntryV1 {
    pub fn is_range(&self) -> bool {
        self.clock_type == 1
    }

    pub fn single_freq_khz(&self) -> u32 {
        self.data[0]
    }

    pub fn min_freq_khz(&self) -> u32 {
        self.data[0]
    }

    pub fn max_freq_khz(&self) -> u32 {
        if self.is_range() {
            self.data[1]
        } else {
            self.data[0]
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct PerformanceStates20BaseVoltageEntryV1 {
    pub domain_id: i32,
    pub flags: u32,
    pub value_uv: u32,
    pub value_delta: PerformanceStates20ParameterDelta,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PerformanceState20 {
    pub state_id: u32,
    pub flags: u32,
    pub clocks: [PerformanceStates20ClockEntryV1; 8],
    pub base_voltages: [PerformanceStates20BaseVoltageEntryV1; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PerformanceStates20InfoV1 {
    pub version: u32,
    pub flags: u32,
    pub num_pstates: u32,
    pub num_clocks: u32,
    pub num_base_voltages: u32,
    pub pstates: [PerformanceState20; 16],
}

impl Default for PerformanceStates20InfoV1 {
    fn default() -> Self {
        Self {
            version: make_nvapi_version(size_of::<Self>(), 1),
            flags: 0,
            num_pstates: 0,
            num_clocks: 0,
            num_base_voltages: 0,
            pstates: [PerformanceState20::default(); 16],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct OverVoltingSetting {
    pub num_voltages: u32,
    pub voltages: [PerformanceStates20BaseVoltageEntryV1; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PerformanceStates20InfoV2 {
    pub base: PerformanceStates20InfoV1,
    pub ov: OverVoltingSetting,
}

impl PerformanceStates20InfoV2 {
    pub fn with_version(ver: u32) -> Self {
        let mut s = Self {
            base: PerformanceStates20InfoV1::default(),
            ov: OverVoltingSetting::default(),
        };
        s.base.version = make_nvapi_version(size_of::<Self>(), ver);
        s
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct UtilizationDomainInfo {
    pub is_present: u32,
    pub percentage: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DynamicPerformanceStatesInfoV1 {
    pub version: u32,
    pub flags: u32,
    /// `[0] = GPU, [1] = FrameBuffer, [2] = VideoEngine, [3] = BusInterface`.
    pub utilization: [UtilizationDomainInfo; 8],
}

impl Default for DynamicPerformanceStatesInfoV1 {
    fn default() -> Self {
        Self {
            version: make_nvapi_version(size_of::<Self>(), 1),
            flags: 0,
            utilization: [UtilizationDomainInfo::default(); 8],
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct ClockDomainInfo {
    pub is_present: u32,
    pub frequency_khz: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ClockFrequencies {
    pub version: u32,
    pub clock_type: u32,
    pub domains: [ClockDomainInfo; 32],
}

impl ClockFrequencies {
    pub fn with_version_and_type(ver: u32, clock_type: ClockType) -> Self {
        Self {
            version: make_nvapi_version(size_of::<Self>(), ver),
            clock_type: clock_type as u32,
            domains: [ClockDomainInfo::default(); 32],
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct ThermalSensor {
    pub controller: i32,
    pub default_min_temp: i32,
    pub default_max_temp: i32,
    pub current_temp: i32,
    pub target: i32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ThermalSettings {
    pub version: u32,
    pub count: u32,
    pub sensors: [ThermalSensor; 3],
}

impl ThermalSettings {
    pub fn with_version(ver: u32) -> Self {
        Self {
            version: make_nvapi_version(size_of::<Self>(), ver),
            count: 0,
            sensors: [ThermalSensor::default(); 3],
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DisplayDriverMemoryInfoV1 {
    pub version: u32,
    pub dedicated_video_memory_kb: u32,
    pub available_dedicated_video_memory_kb: u32,
    pub system_video_memory_kb: u32,
    pub shared_system_memory_kb: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DisplayDriverMemoryInfoV2 {
    pub v1: DisplayDriverMemoryInfoV1,
    pub cur_available_dedicated_video_memory_kb: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DisplayDriverMemoryInfoV3 {
    pub v2: DisplayDriverMemoryInfoV2,
    pub dedicated_video_memory_evictions_size_kb: u32,
    pub dedicated_video_memory_eviction_count: u32,
}

impl Default for DisplayDriverMemoryInfoV3 {
    fn default() -> Self {
        Self {
            v2: DisplayDriverMemoryInfoV2 {
                v1: DisplayDriverMemoryInfoV1 {
                    version: make_nvapi_version(size_of::<Self>(), 3),
                    dedicated_video_memory_kb: 0,
                    available_dedicated_video_memory_kb: 0,
                    system_video_memory_kb: 0,
                    shared_system_memory_kb: 0,
                },
                cur_available_dedicated_video_memory_kb: 0,
            },
            dedicated_video_memory_evictions_size_kb: 0,
            dedicated_video_memory_eviction_count: 0,
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DisplayIdsV2 {
    pub version: u32,
    pub connection_type: u32,
    pub display_id: u32,
    pub raw_reserved: u32,
}

impl Default for DisplayIdsV2 {
    fn default() -> Self {
        Self {
            version: make_nvapi_version(size_of::<Self>(), 3),
            connection_type: 0,
            display_id: 0,
            raw_reserved: 0,
        }
    }
}

// ---------------------------------------------------------------------------
// Dynamic DLL Loader & Singleton State
// ---------------------------------------------------------------------------

type QueryInterfaceFn = unsafe extern "system" fn(u32) -> *const c_void;

struct NvApiDll {
    _module: HMODULE,
    query_interface: QueryInterfaceFn,
}

// SAFETY: HMODULE and exported `nvapi_QueryInterface` function pointer are process-global
// and safe to invoke across threads.
unsafe impl Send for NvApiDll {}
unsafe impl Sync for NvApiDll {}

impl Drop for NvApiDll {
    fn drop(&mut self) {
        if !self._module.is_invalid() {
            // SAFETY: Module handle came from LoadLibraryW and is owned exclusively here.
            let _ = unsafe { FreeLibrary(self._module) };
        }
    }
}

static NVAPI_DLL: OnceLock<Option<NvApiDll>> = OnceLock::new();
static NVAPI_STATE: OnceLock<Mutex<NvApiCache>> = OnceLock::new();

#[derive(Default)]
struct NvApiCache {
    has_nvidia: Option<bool>,
    is_initialized: bool,
}

fn cache() -> &'static Mutex<NvApiCache> {
    NVAPI_STATE.get_or_init(|| Mutex::new(NvApiCache::default()))
}

fn load_dll() -> Option<&'static NvApiDll> {
    NVAPI_DLL
        .get_or_init(|| {
            let wide: Vec<u16> = "nvapi64.dll\0".encode_utf16().collect();
            // SAFETY: `wide` is NUL-terminated UTF-16.
            let module = unsafe { LoadLibraryW(PCWSTR(wide.as_ptr())) }.ok()?;
            // SAFETY: Export name is NUL-terminated ASCII.
            let proc =
                unsafe { GetProcAddress(module, PCSTR(c"nvapi_QueryInterface".as_ptr().cast())) };
            let Some(func) = proc else {
                // SAFETY: Release loaded library on missing export.
                let _ = unsafe { FreeLibrary(module) };
                return None;
            };
            // SAFETY: `nvapi_QueryInterface` has signature `extern "system" fn(u32) -> *const c_void`.
            let query_interface: QueryInterfaceFn = unsafe { transmute(func) };
            Some(NvApiDll {
                _module: module,
                query_interface,
            })
        })
        .as_ref()
}

fn resolve_raw(id: u32) -> Result<*const c_void, NvApiError> {
    let dll = load_dll().ok_or(NvApiError::LibraryNotFound)?;
    // SAFETY: `query_interface` is a valid exported entry point in `nvapi64.dll`.
    let ptr = unsafe { (dll.query_interface)(id) };
    if ptr.is_null() {
        Err(NvApiError::FunctionNotFound(id))
    } else {
        Ok(ptr)
    }
}

#[inline]
fn check_status(st: i32) -> Result<(), NvApiError> {
    if st == status::OK {
        Ok(())
    } else {
        Err(NvApiError::Status(st))
    }
}

/// High-level safe facade matching `LenovoLegionToolkit.Lib/System/NVAPI.cs`.
pub struct NvApi;

impl NvApi {
    /// Checks `Win32_VideoController` WMI for an active NVIDIA device (`VEN_10DE`).
    ///
    /// Matches C# tri-state guard:
    /// - `Ok(true)` if `VEN_10DE` found with `ConfigManagerErrorCode == 0` and `Status == "OK"`.
    /// - `Ok(false)` if no `VEN_10DE` controller exists (cached).
    /// - Returns `Ok(false)` without poisoning cache when an NVIDIA device exists but is waking/disabled.
    pub fn has_nvidia_device() -> bool {
        if let Ok(guard) = cache().lock()
            && let Some(cached) = guard.has_nvidia
        {
            return cached;
        }

        let probe = probe_wmi_nvidia_controller();
        if let Ok(mut guard) = cache().lock()
            && let Some(definitive) = probe
        {
            guard.has_nvidia = Some(definitive);
        }
        probe.unwrap_or(false)
    }

    pub fn reset_cache() {
        if let Ok(mut guard) = cache().lock() {
            guard.has_nvidia = None;
            guard.is_initialized = false;
        }
    }

    pub fn is_initialized() -> bool {
        cache().lock().map(|g| g.is_initialized).unwrap_or(false)
    }

    pub fn set_initialized(val: bool) {
        if let Ok(mut guard) = cache().lock() {
            guard.is_initialized = val;
        }
    }

    pub fn is_available() -> bool {
        if load_dll().is_none() {
            return false;
        }
        if Self::initialize().is_err() {
            return false;
        }
        Self::get_laptop_gpu().is_ok()
    }

    pub fn initialize() -> Result<(), NvApiError> {
        if Self::is_initialized() {
            return Ok(());
        }
        if load_dll().is_none() {
            return Err(NvApiError::LibraryNotFound);
        }
        if !Self::has_nvidia_device() {
            return Err(NvApiError::Status(status::NVIDIA_DEVICE_NOT_FOUND));
        }

        let ptr = resolve_raw(fn_id::INITIALIZE)?;
        // SAFETY: Validated function pointer for `NvAPI_Initialize`.
        let func: unsafe extern "system" fn() -> i32 = unsafe { transmute(ptr) };

        let mut last_err = status::ERROR;
        for attempt in 0..MAX_NVAPI_INIT_RETRIES {
            // SAFETY: Zero-arg NVAPI init call.
            let st = unsafe { func() };
            if st == status::OK {
                Self::set_initialized(true);
                return Ok(());
            }
            last_err = st;
            if st == status::NVIDIA_DEVICE_NOT_FOUND || st == status::EXPECTED_PHYSICAL_GPU_HANDLE {
                debug!("NVAPI init retry {} after status {}", attempt + 1, st);
                continue;
            }
            break;
        }
        Err(NvApiError::Status(last_err))
    }

    pub fn unload() -> Result<(), NvApiError> {
        if !Self::is_initialized() {
            return Ok(());
        }
        let ptr = resolve_raw(fn_id::UNLOAD)?;
        // SAFETY: Validated function pointer for `NvAPI_Unload`.
        let func: unsafe extern "system" fn() -> i32 = unsafe { transmute(ptr) };
        // SAFETY: Zero-arg NVAPI unload call.
        let st = unsafe { func() };
        Self::set_initialized(false);
        check_status(st)
    }

    pub fn enum_physical_gpus() -> Result<Vec<PhysicalGpuHandle>, NvApiError> {
        let ptr = resolve_raw(fn_id::ENUM_PHYSICAL_GPUS)?;
        // SAFETY: Signature matches `NvAPI_EnumPhysicalGPUs`.
        let func: unsafe extern "system" fn(*mut PhysicalGpuHandle, *mut u32) -> i32 =
            unsafe { transmute(ptr) };
        let mut handles = [0usize; MAX_PHYSICAL_GPUS];
        let mut count = 0u32;
        // SAFETY: Valid output array of 64 handles and count pointer.
        let st = unsafe { func(handles.as_mut_ptr(), &mut count) };
        check_status(st)?;
        let n = (count as usize).min(MAX_PHYSICAL_GPUS);
        Ok(handles[..n].to_vec())
    }

    pub fn get_system_type(gpu: PhysicalGpuHandle) -> Result<SystemType, NvApiError> {
        let ptr = resolve_raw(fn_id::GPU_GET_SYSTEM_TYPE)?;
        // SAFETY: Signature matches `NvAPI_GPU_GetSystemType`.
        let func: unsafe extern "system" fn(PhysicalGpuHandle, *mut i32) -> i32 =
            unsafe { transmute(ptr) };
        let mut raw = 0i32;
        // SAFETY: Valid out pointer.
        check_status(unsafe { func(gpu, &mut raw) })?;
        Ok(SystemType::from_raw(raw))
    }

    /// Returns the first physical NVIDIA GPU with `SystemType::Laptop`, matching `NVAPI.GetGPU()`.
    pub fn get_laptop_gpu() -> Result<PhysicalGpuHandle, NvApiError> {
        for gpu in Self::enum_physical_gpus()? {
            if matches!(Self::get_system_type(gpu), Ok(SystemType::Laptop)) {
                return Ok(gpu);
            }
        }
        Err(NvApiError::NoLaptopGpu)
    }

    pub fn get_gpu_id_u32(gpu: PhysicalGpuHandle) -> Result<u32, NvApiError> {
        let ptr = resolve_raw(fn_id::GET_GPU_ID_FROM_PHYSICAL_GPU)?;
        // SAFETY: Signature matches `NvAPI_GetGPUIDfromPhysicalGPU`.
        let func: unsafe extern "system" fn(PhysicalGpuHandle, *mut u32) -> i32 =
            unsafe { transmute(ptr) };
        let mut id = 0u32;
        // SAFETY: Valid out pointer.
        check_status(unsafe { func(gpu, &mut id) })?;
        Ok(id)
    }

    /// Formats PCI identifier matching `gpu.BusInformation.PCIIdentifiers.ToString()`:
    /// `PCI\VEN_XXXX&DEV_XXXX&SUBSYS_XXXXXXXX&REV_XX`.
    pub fn get_gpu_pci_id(gpu: PhysicalGpuHandle) -> Result<String, NvApiError> {
        let ptr = resolve_raw(fn_id::GPU_GET_PCI_IDENTIFIERS)?;
        // SAFETY: Signature matches `NvAPI_GPU_GetPCIIdentifiers`.
        let func: unsafe extern "system" fn(
            PhysicalGpuHandle,
            *mut u32,
            *mut u32,
            *mut u32,
            *mut u32,
        ) -> i32 = unsafe { transmute(ptr) };
        let (mut dev_id, mut subsys_id, mut rev_id, mut ext_dev_id) = (0u32, 0u32, 0u32, 0u32);
        // SAFETY: Valid out pointers.
        check_status(unsafe {
            func(
                gpu,
                &mut dev_id,
                &mut subsys_id,
                &mut rev_id,
                &mut ext_dev_id,
            )
        })?;
        let vendor = dev_id & 0xFFFF;
        let device = if ext_dev_id != 0 {
            ext_dev_id & 0xFFFF
        } else {
            (dev_id >> 16) & 0xFFFF
        };
        Ok(format!(
            "PCI\\VEN_{vendor:04X}&DEV_{device:04X}&SUBSYS_{subsys_id:08X}&REV_{:02X}",
            rev_id & 0xFF
        ))
    }

    pub fn get_full_name(gpu: PhysicalGpuHandle) -> Result<String, NvApiError> {
        let ptr = resolve_raw(fn_id::GPU_GET_FULL_NAME)?;
        // SAFETY: Signature matches `NvAPI_GPU_GetFullName`.
        let func: unsafe extern "system" fn(PhysicalGpuHandle, *mut u8) -> i32 =
            unsafe { transmute(ptr) };
        let mut buf = [0u8; 64];
        // SAFETY: Buffer is 64 bytes as required by `NvAPI_ShortString`.
        check_status(unsafe { func(gpu, buf.as_mut_ptr()) })?;
        let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        Ok(String::from_utf8_lossy(&buf[..len]).into_owned())
    }

    pub fn get_ram_type(gpu: PhysicalGpuHandle) -> Result<GpuRamType, NvApiError> {
        let ptr = resolve_raw(fn_id::GPU_GET_RAM_TYPE)?;
        // SAFETY: Signature matches `NvAPI_GPU_GetRamType`.
        let func: unsafe extern "system" fn(PhysicalGpuHandle, *mut u32) -> i32 =
            unsafe { transmute(ptr) };
        let mut raw = 0u32;
        // SAFETY: Valid out pointer.
        check_status(unsafe { func(gpu, &mut raw) })?;
        Ok(GpuRamType::from_raw(raw))
    }

    pub fn get_memory_info(
        gpu: PhysicalGpuHandle,
    ) -> Result<DisplayDriverMemoryInfoV3, NvApiError> {
        let ptr = resolve_raw(fn_id::GPU_GET_MEMORY_INFO)?;
        // SAFETY: Signature matches `NvAPI_GPU_GetMemoryInfo`.
        let func: unsafe extern "system" fn(PhysicalGpuHandle, *mut c_void) -> i32 =
            unsafe { transmute(ptr) };

        let mut v3 = DisplayDriverMemoryInfoV3::default();
        // SAFETY: `v3` carries exact V3 version header.
        let st = unsafe { func(gpu, (&mut v3 as *mut DisplayDriverMemoryInfoV3).cast()) };
        if st == status::OK {
            return Ok(v3);
        }
        if st == status::INCOMPATIBLE_STRUCTURE_VERSION {
            let mut v2 = DisplayDriverMemoryInfoV2 {
                v1: DisplayDriverMemoryInfoV1 {
                    version: make_nvapi_version(size_of::<DisplayDriverMemoryInfoV2>(), 2),
                    dedicated_video_memory_kb: 0,
                    available_dedicated_video_memory_kb: 0,
                    system_video_memory_kb: 0,
                    shared_system_memory_kb: 0,
                },
                cur_available_dedicated_video_memory_kb: 0,
            };
            // SAFETY: `v2` carries exact V2 version header.
            if unsafe { func(gpu, (&mut v2 as *mut DisplayDriverMemoryInfoV2).cast()) }
                == status::OK
            {
                return Ok(DisplayDriverMemoryInfoV3 {
                    v2,
                    dedicated_video_memory_evictions_size_kb: 0,
                    dedicated_video_memory_eviction_count: 0,
                });
            }
        }
        Err(NvApiError::Status(st))
    }

    pub fn get_dynamic_pstates_info(
        gpu: PhysicalGpuHandle,
    ) -> Result<DynamicPerformanceStatesInfoV1, NvApiError> {
        let ptr = resolve_raw(fn_id::GPU_GET_DYNAMIC_PSTATES_INFO_EX)?;
        // SAFETY: Signature matches `NvAPI_GPU_GetDynamicPstatesInfoEx`.
        let func: unsafe extern "system" fn(
            PhysicalGpuHandle,
            *mut DynamicPerformanceStatesInfoV1,
        ) -> i32 = unsafe { transmute(ptr) };
        let mut info = DynamicPerformanceStatesInfoV1::default();
        // SAFETY: Struct carries exact V1 version header.
        check_status(unsafe { func(gpu, &mut info) })?;
        Ok(info)
    }

    pub fn get_clock_frequencies(
        gpu: PhysicalGpuHandle,
        clock_type: ClockType,
    ) -> Result<ClockFrequencies, NvApiError> {
        let ptr = resolve_raw(fn_id::GPU_GET_ALL_CLOCK_FREQUENCIES)?;
        // SAFETY: Signature matches `NvAPI_GPU_GetAllClockFrequencies`.
        let func: unsafe extern "system" fn(PhysicalGpuHandle, *mut ClockFrequencies) -> i32 =
            unsafe { transmute(ptr) };
        let mut last = status::INCOMPATIBLE_STRUCTURE_VERSION;
        for ver in [3u32, 2, 1] {
            let mut info = ClockFrequencies::with_version_and_type(ver, clock_type);
            // SAFETY: `info` has exact version word.
            let st = unsafe { func(gpu, &mut info) };
            if st == status::OK {
                return Ok(info);
            }
            last = st;
            if st != status::INCOMPATIBLE_STRUCTURE_VERSION {
                break;
            }
        }
        Err(NvApiError::Status(last))
    }

    pub fn get_thermal_settings(gpu: PhysicalGpuHandle) -> Result<ThermalSettings, NvApiError> {
        let ptr = resolve_raw(fn_id::GPU_GET_THERMAL_SETTINGS)?;
        // SAFETY: Signature matches `NvAPI_GPU_GetThermalSettings`.
        let func: unsafe extern "system" fn(PhysicalGpuHandle, i32, *mut ThermalSettings) -> i32 =
            unsafe { transmute(ptr) };
        let mut last = status::INCOMPATIBLE_STRUCTURE_VERSION;
        for ver in [2u32, 1] {
            let mut info = ThermalSettings::with_version(ver);
            // SAFETY: Sensor target `15` = `All`.
            let st = unsafe { func(gpu, 15, &mut info) };
            if st == status::OK {
                return Ok(info);
            }
            last = st;
            if st != status::INCOMPATIBLE_STRUCTURE_VERSION {
                break;
            }
        }
        Err(NvApiError::Status(last))
    }

    pub fn get_current_pstate(gpu: PhysicalGpuHandle) -> Result<u32, NvApiError> {
        let ptr = resolve_raw(fn_id::GPU_GET_CURRENT_PSTATE)?;
        // SAFETY: Signature matches `NvAPI_GPU_GetCurrentPstate`.
        let func: unsafe extern "system" fn(PhysicalGpuHandle, *mut u32) -> i32 =
            unsafe { transmute(ptr) };
        let mut pstate = 0u32;
        // SAFETY: Valid out pointer.
        check_status(unsafe { func(gpu, &mut pstate) })?;
        Ok(pstate)
    }

    pub fn get_pstates20(
        gpu: PhysicalGpuHandle,
    ) -> Result<Box<PerformanceStates20InfoV2>, NvApiError> {
        let ptr = resolve_raw(fn_id::GPU_GET_PSTATES20)?;
        // SAFETY: Signature matches `NvAPI_GPU_GetPstates20`.
        let func: unsafe extern "system" fn(PhysicalGpuHandle, *mut c_void) -> i32 =
            unsafe { transmute(ptr) };

        for ver in [3u32, 2] {
            let mut info = Box::new(PerformanceStates20InfoV2::with_version(ver));
            // SAFETY: Struct carries exact V3/V2 version header.
            let st = unsafe { func(gpu, (&mut *info as *mut PerformanceStates20InfoV2).cast()) };
            if st == status::OK {
                return Ok(info);
            }
            if st != status::INCOMPATIBLE_STRUCTURE_VERSION {
                return Err(NvApiError::Status(st));
            }
        }

        let mut v1 = Box::new(PerformanceStates20InfoV1::default());
        // SAFETY: Struct carries exact V1 version header.
        check_status(unsafe { func(gpu, (&mut *v1 as *mut PerformanceStates20InfoV1).cast()) })?;
        Ok(Box::new(PerformanceStates20InfoV2 {
            base: *v1,
            ov: OverVoltingSetting::default(),
        }))
    }

    pub fn set_pstates20(
        gpu: PhysicalGpuHandle,
        info: &PerformanceStates20InfoV1,
    ) -> Result<(), NvApiError> {
        let ptr = resolve_raw(fn_id::GPU_SET_PSTATES20)?;
        // SAFETY: Signature matches `NvAPI_GPU_SetPstates20`.
        let func: unsafe extern "system" fn(
            PhysicalGpuHandle,
            *const PerformanceStates20InfoV1,
        ) -> i32 = unsafe { transmute(ptr) };
        // SAFETY: `info` has exact V1 version header.
        check_status(unsafe { func(gpu, info) })
    }

    pub fn enable_dynamic_pstates(gpu: PhysicalGpuHandle) -> Result<(), NvApiError> {
        let ptr = resolve_raw(fn_id::GPU_ENABLE_DYNAMIC_PSTATES)?;
        // SAFETY: Signature matches `NvAPI_GPU_EnableDynamicPstates`.
        let func: unsafe extern "system" fn(PhysicalGpuHandle) -> i32 = unsafe { transmute(ptr) };
        // SAFETY: Valid GPU handle.
        check_status(unsafe { func(gpu) })
    }

    pub fn enable_overclocked_pstates(gpu: PhysicalGpuHandle) -> Result<(), NvApiError> {
        let ptr = resolve_raw(fn_id::GPU_ENABLE_OVERCLOCKED_PSTATES)?;
        // SAFETY: Signature matches `NvAPI_GPU_EnableOverclockedPstates`.
        let func: unsafe extern "system" fn(PhysicalGpuHandle) -> i32 = unsafe { transmute(ptr) };
        // SAFETY: Valid GPU handle.
        check_status(unsafe { func(gpu) })
    }

    pub fn query_active_apps(gpu: PhysicalGpuHandle) -> Result<Vec<(u32, String)>, NvApiError> {
        let ptr = resolve_raw(fn_id::GPU_QUERY_ACTIVE_APPS)?;
        // SAFETY: Signature matches `NvAPI_GPU_QueryActiveApps`.
        let func: unsafe extern "system" fn(
            PhysicalGpuHandle,
            *mut PrivateActiveApplicationV2,
            *mut u32,
        ) -> i32 = unsafe { transmute(ptr) };
        let mut apps = vec![PrivateActiveApplicationV2::default(); MAX_ACTIVE_APPS];
        let mut count = MAX_ACTIVE_APPS as u32;
        // SAFETY: `apps` has 128 elements, each carrying V2 version header.
        check_status(unsafe { func(gpu, apps.as_mut_ptr(), &mut count) })?;
        let n = (count as usize).min(MAX_ACTIVE_APPS);
        Ok(apps[..n]
            .iter()
            .map(|a| (a.process_id, a.process_name_str()))
            .collect())
    }

    pub fn get_coproc_info(gpu: PhysicalGpuHandle) -> Result<CoprocInfo, NvApiError> {
        let ptr = resolve_raw(fn_id::GPU_GET_COPROC_INFO)?;
        // SAFETY: Signature matches `NvAPI_GPU_GetCoprocInfo`.
        let func: unsafe extern "system" fn(PhysicalGpuHandle, *mut c_void) -> i32 =
            unsafe { transmute(ptr) };

        let mut v8 = CoprocInfoV8::default();
        // SAFETY: `v8` carries V8 version header.
        let st = unsafe { func(gpu, (&mut v8 as *mut CoprocInfoV8).cast()) };
        if st == status::OK {
            return Ok(parse_coproc_body(&v8.body));
        }
        if st == status::INCOMPATIBLE_STRUCTURE_VERSION {
            let mut v7 = CoprocInfoV7::default();
            // SAFETY: `v7` carries V7 version header.
            check_status(unsafe { func(gpu, (&mut v7 as *mut CoprocInfoV7).cast()) })?;
            return Ok(parse_coproc_body(&v7.body));
        }
        Err(NvApiError::Status(st))
    }

    pub fn get_gc6_debug_info(gpu: PhysicalGpuHandle) -> Result<Gc6DebugInfoV2, NvApiError> {
        let ptr = resolve_raw(fn_id::GPU_GET_GC6_DEBUG_INFO)?;
        // SAFETY: Signature matches `NvAPI_GPU_GetGC6DebugInfo`.
        let func: unsafe extern "system" fn(PhysicalGpuHandle, *mut Gc6DebugInfoV2) -> i32 =
            unsafe { transmute(ptr) };
        let mut info = Gc6DebugInfoV2::default();
        // SAFETY: `info` carries V2 version header.
        check_status(unsafe { func(gpu, &mut info) })?;
        Ok(info)
    }

    pub fn set_rated_tdp_control(
        gpu: PhysicalGpuHandle,
        ctrl: &PrivateRatedTdpControlV1,
    ) -> Result<(), NvApiError> {
        let ptr = resolve_raw(fn_id::GPU_SET_RATED_TDP_CONTROL)?;
        // SAFETY: Signature matches `NvAPI_GPU_SetRatedTdpControl`.
        let func: unsafe extern "system" fn(
            PhysicalGpuHandle,
            *const PrivateRatedTdpControlV1,
        ) -> i32 = unsafe { transmute(ptr) };
        // SAFETY: `ctrl` carries V1 version header.
        check_status(unsafe { func(gpu, ctrl) })
    }

    pub fn get_clock_boost_lock(
        gpu: PhysicalGpuHandle,
        req: &mut PrivateClockBoostLockV2,
    ) -> Result<(), NvApiError> {
        let ptr = resolve_raw(fn_id::GPU_GET_CLOCK_BOOST_LOCK)?;
        // SAFETY: Signature matches `NvAPI_GPU_GetClockBoostLock`.
        let func: unsafe extern "system" fn(
            PhysicalGpuHandle,
            *mut PrivateClockBoostLockV2,
        ) -> i32 = unsafe { transmute(ptr) };
        // SAFETY: `req` carries V2 version header.
        check_status(unsafe { func(gpu, req) })
    }

    pub fn set_clock_boost_lock(
        gpu: PhysicalGpuHandle,
        req: &PrivateClockBoostLockV2,
    ) -> Result<(), NvApiError> {
        let ptr = resolve_raw(fn_id::GPU_SET_CLOCK_BOOST_LOCK)?;
        // SAFETY: Signature matches `NvAPI_GPU_SetClockBoostLock`.
        let func: unsafe extern "system" fn(
            PhysicalGpuHandle,
            *const PrivateClockBoostLockV2,
        ) -> i32 = unsafe { transmute(ptr) };
        // SAFETY: `req` carries V2 version header.
        check_status(unsafe { func(gpu, req) })
    }

    pub fn get_clock_boost_mask(
        gpu: PhysicalGpuHandle,
    ) -> Result<Box<PrivateClockBoostMasksV1>, NvApiError> {
        let ptr = resolve_raw(fn_id::GPU_GET_CLOCK_BOOST_MASK)?;
        // SAFETY: Signature matches `NvAPI_GPU_GetClockBoostMask`.
        let func: unsafe extern "system" fn(
            PhysicalGpuHandle,
            *mut PrivateClockBoostMasksV1,
        ) -> i32 = unsafe { transmute(ptr) };
        let mut mask = Box::new(PrivateClockBoostMasksV1::default());
        // SAFETY: `mask` carries V1 version header.
        check_status(unsafe { func(gpu, &mut *mask) })?;
        Ok(mask)
    }

    pub fn get_clock_boost_ranges(
        gpu: PhysicalGpuHandle,
    ) -> Result<Box<PrivateClockBoostRangesV1>, NvApiError> {
        let ptr = resolve_raw(fn_id::GPU_GET_CLOCK_BOOST_RANGES)?;
        // SAFETY: Signature matches `NvAPI_GPU_GetClockBoostRanges`.
        let func: unsafe extern "system" fn(
            PhysicalGpuHandle,
            *mut PrivateClockBoostRangesV1,
        ) -> i32 = unsafe { transmute(ptr) };
        let mut ranges = Box::new(PrivateClockBoostRangesV1::default());
        // SAFETY: `ranges` carries V1 version header.
        check_status(unsafe { func(gpu, &mut *ranges) })?;
        Ok(ranges)
    }

    /// Reads client V/F points trying `structVersion = 2` then falling back to `1`.
    pub fn get_vf_points(
        gpu: PhysicalGpuHandle,
    ) -> Result<(u32, Box<PrivateClientClkVfPointsStatusV1>), NvApiError> {
        let mask = Self::get_clock_boost_mask(gpu)?;
        let ptr = resolve_raw(fn_id::GPU_GET_CLIENT_CLK_VF_POINTS_STATUS)?;
        // SAFETY: Signature matches `NvAPI_GPU_GetClientClkVFPointsStatus`.
        let func: unsafe extern "system" fn(
            PhysicalGpuHandle,
            *mut PrivateClientClkVfPointsStatusV1,
        ) -> i32 = unsafe { transmute(ptr) };

        let mut last = status::INCOMPATIBLE_STRUCTURE_VERSION;
        for ver in [2u32, 1] {
            let mut vf = Box::new(PrivateClientClkVfPointsStatusV1::with_version_and_mask(
                ver, &mask,
            ));
            // SAFETY: `vf` carries exact version header & copied mask header.
            let st = unsafe { func(gpu, &mut *vf) };
            if st == status::OK {
                return Ok((ver, vf));
            }
            last = st;
            if st != status::INCOMPATIBLE_STRUCTURE_VERSION {
                break;
            }
        }
        Err(NvApiError::Status(last))
    }

    pub fn get_clock_boost_table(
        gpu: PhysicalGpuHandle,
        struct_version: u32,
    ) -> Result<Box<PrivateClockBoostTableV1>, NvApiError> {
        let mask = Self::get_clock_boost_mask(gpu)?;
        let ptr = resolve_raw(fn_id::GPU_GET_CLOCK_BOOST_TABLE)?;
        // SAFETY: Signature matches `NvAPI_GPU_GetClockBoostTable`.
        let func: unsafe extern "system" fn(
            PhysicalGpuHandle,
            *mut PrivateClockBoostTableV1,
        ) -> i32 = unsafe { transmute(ptr) };
        let mut table = Box::new(PrivateClockBoostTableV1::with_version_and_mask(
            struct_version,
            &mask,
        ));
        // SAFETY: `table` carries exact version header & copied mask.
        check_status(unsafe { func(gpu, &mut *table) })?;
        Ok(table)
    }

    /// Reads current table, overwrites only `frequency_delta_khz` preserving all other fields,
    /// and commits via `NvAPI_GPU_SetClockBoostTable`.
    pub fn set_clock_boost_table(
        gpu: PhysicalGpuHandle,
        struct_version: u32,
        deltas_khz: &[i32; 255],
    ) -> Result<(), NvApiError> {
        let mut table = Self::get_clock_boost_table(gpu, struct_version)?;
        for (entry, &delta) in table.gpu_deltas.iter_mut().zip(deltas_khz.iter()) {
            entry.frequency_delta_khz = delta;
        }
        table.version = make_nvapi_version(size_of::<PrivateClockBoostTableV1>(), struct_version);

        let ptr = resolve_raw(fn_id::GPU_SET_CLOCK_BOOST_TABLE)?;
        // SAFETY: Signature matches `NvAPI_GPU_SetClockBoostTable`.
        let func: unsafe extern "system" fn(
            PhysicalGpuHandle,
            *const PrivateClockBoostTableV1,
        ) -> i32 = unsafe { transmute(ptr) };
        // SAFETY: `table` preserves driver mask and delta flags.
        check_status(unsafe { func(gpu, &*table) })
    }

    /// Checks whether any display is actively connected to `gpu` (matching `NVAPI.IsDisplayConnected`).
    pub fn is_display_connected(gpu: PhysicalGpuHandle) -> bool {
        if let Ok(target_id) = Self::get_gpu_id_u32(gpu)
            && let (Ok(enum_disp_ptr), Ok(gpus_from_disp_ptr)) = (
                resolve_raw(fn_id::ENUM_NVIDIA_DISPLAY_HANDLE),
                resolve_raw(fn_id::GET_PHYSICAL_GPUS_FROM_DISPLAY),
            )
        {
            // SAFETY: Signatures match NVAPI display enumeration functions.
            let enum_disp: unsafe extern "system" fn(u32, *mut DisplayHandle) -> i32 =
                unsafe { transmute(enum_disp_ptr) };
            let gpus_from_disp: unsafe extern "system" fn(
                DisplayHandle,
                *mut PhysicalGpuHandle,
                *mut u32,
            ) -> i32 = unsafe { transmute(gpus_from_disp_ptr) };

            let mut idx = 0u32;
            loop {
                let mut disp: DisplayHandle = 0;
                // SAFETY: Valid out pointer.
                let st = unsafe { enum_disp(idx, &mut disp) };
                if st != status::OK {
                    break;
                }
                let mut handles = [0usize; MAX_PHYSICAL_GPUS];
                let mut count = 0u32;
                // SAFETY: Valid display handle and output array.
                if unsafe { gpus_from_disp(disp, handles.as_mut_ptr(), &mut count) } == status::OK {
                    let n = (count as usize).min(MAX_PHYSICAL_GPUS);
                    for &h in &handles[..n] {
                        if Self::get_gpu_id_u32(h).ok() == Some(target_id) {
                            return true;
                        }
                    }
                }
                idx = idx.saturating_add(1);
                if idx > 64 {
                    break;
                }
            }
        }

        // Fallback: NvAPI_GPU_GetConnectedDisplayIds(gpu, null, &count, 0)
        if let Ok(ptr) = resolve_raw(fn_id::GPU_GET_CONNECTED_DISPLAY_IDS) {
            // SAFETY: Signature matches `NvAPI_GPU_GetConnectedDisplayIds`.
            let func: unsafe extern "system" fn(
                PhysicalGpuHandle,
                *mut DisplayIdsV2,
                *mut u32,
                u32,
            ) -> i32 = unsafe { transmute(ptr) };
            let mut count = 0u32;
            // SAFETY: Passing NULL array queries connected display count.
            if unsafe { func(gpu, std::ptr::null_mut(), &mut count, 0) } == status::OK && count > 0
            {
                return true;
            }
        }
        false
    }
}

/// NVAPI PCF Power Control (`PcfPowerController` parity for AC TPP target offset).
pub struct PcfPowerController {
    controller_index: usize,
    controller_mask: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PcfPowerLimitsMw {
    pub ac_target_tpp_mw: u32,
    pub ac_default_gpu_mw: u32,
    pub ac_min_gpu_mw: u32,
    pub ac_max_gpu_mw: u32,
    pub layout_version: u32,
}

#[derive(Debug, Clone, Copy)]
struct PcfLayout {
    version: u32,
    size: usize,
    stride: usize,
    flag_offset: usize,
    tpp_offset: usize,
    default_gpu_offset: usize,
    min_gpu_offset: usize,
    max_gpu_offset: usize,
}

const PCF_LAYOUTS: [PcfLayout; 2] = [
    PcfLayout {
        version: make_nvapi_version(3208, 1), // 0x00010C88
        size: 3208,
        stride: 100,
        flag_offset: 8,
        tpp_offset: 44,
        default_gpu_offset: 48,
        min_gpu_offset: 52,
        max_gpu_offset: 56,
    },
    PcfLayout {
        version: make_nvapi_version(5696, 2), // 0x00021640
        size: 5696,
        stride: 176,
        flag_offset: 64,
        tpp_offset: 76,
        default_gpu_offset: 80,
        min_gpu_offset: 84,
        max_gpu_offset: 88,
    },
];

impl PcfPowerController {
    pub fn open() -> Result<Self, NvApiError> {
        let init_ptr = resolve_raw(fn_id::PCF_MODE1_INITIALIZE)?;
        // SAFETY: Signature matches `NvAPI_PCF_Mode1Initialize`.
        let init_fn: unsafe extern "system" fn(i32) -> i32 = unsafe { transmute(init_ptr) };
        // SAFETY: Initialize Mode 1 PCF.
        check_status(unsafe { init_fn(1) })?;

        let master_ptr = resolve_raw(fn_id::PCF_GET_MASTER_INFO)?;
        // SAFETY: Signature matches `NvAPI_PCF_GetMasterInfo`.
        let master_fn: unsafe extern "system" fn(*mut u8) -> i32 = unsafe { transmute(master_ptr) };

        let mut buf = vec![0u8; 12808 + 256];
        let ver = make_nvapi_version(12808, 3); // 0x00033208
        buf[4..8].copy_from_slice(&ver.to_le_bytes());
        // SAFETY: Buffer is 12808+256 bytes with version word at +0x04.
        check_status(unsafe { master_fn(buf.as_mut_ptr()) })?;

        let mut chosen = None;
        let mut sbios_fallback = None;
        for i in 0..32usize {
            let kind = buf[8 + i * 400];
            if kind == 5 {
                chosen = Some(i);
                break;
            }
            if kind == 1 && sbios_fallback.is_none() {
                sbios_fallback = Some(i);
            }
        }
        let controller_index = chosen.or(sbios_fallback).unwrap_or(0);
        Ok(Self {
            controller_index,
            controller_mask: 1u32 << (controller_index as u32),
        })
    }

    pub fn get_control(&self) -> Result<PcfPowerLimitsMw, NvApiError> {
        let ptr = resolve_raw(fn_id::PCF_CONTROLLER_GET_CONTROL)?;
        // SAFETY: Signature matches `NvAPI_PCF_ControllerGetControl`.
        let func: unsafe extern "system" fn(*mut u8) -> i32 = unsafe { transmute(ptr) };

        let mut last = status::INCOMPATIBLE_STRUCTURE_VERSION;
        for layout in PCF_LAYOUTS {
            let mut buf = vec![0u8; layout.size + 256];
            buf[0..4].copy_from_slice(&self.controller_mask.to_le_bytes());
            buf[4..8].copy_from_slice(&layout.version.to_le_bytes());
            // SAFETY: Buffer sized per layout + 256 byte headroom.
            let st = unsafe { func(buf.as_mut_ptr()) };
            if st == status::OK {
                let base = self.controller_index * layout.stride;
                let read = |off: usize| -> u32 {
                    buf.get(base + off..base + off + 4)
                        .and_then(|s| s.try_into().ok())
                        .map(u32::from_le_bytes)
                        .unwrap_or(0)
                };
                return Ok(PcfPowerLimitsMw {
                    ac_target_tpp_mw: read(layout.tpp_offset),
                    ac_default_gpu_mw: read(layout.default_gpu_offset),
                    ac_min_gpu_mw: read(layout.min_gpu_offset),
                    ac_max_gpu_mw: read(layout.max_gpu_offset),
                    layout_version: layout.version,
                });
            }
            last = st;
        }
        Err(NvApiError::Status(last))
    }

    /// Sets AC target TPP limit in milliwatts (`None` resets to `0xFFFF_FFFF`).
    pub fn set_ac_target_tpp(&self, target_mw: Option<u32>) -> Result<(), NvApiError> {
        let get_ptr = resolve_raw(fn_id::PCF_CONTROLLER_GET_CONTROL)?;
        let set_ptr = resolve_raw(fn_id::PCF_CONTROLLER_SET_CONTROL)?;
        // SAFETY: Signatures match PCF get/set control.
        let get_fn: unsafe extern "system" fn(*mut u8) -> i32 = unsafe { transmute(get_ptr) };
        let set_fn: unsafe extern "system" fn(*mut u8) -> i32 = unsafe { transmute(set_ptr) };

        let value = target_mw.unwrap_or(u32::MAX);
        let mut last = status::INCOMPATIBLE_STRUCTURE_VERSION;
        for layout in PCF_LAYOUTS {
            let mut buf = vec![0u8; layout.size + 256];
            buf[0..4].copy_from_slice(&self.controller_mask.to_le_bytes());
            buf[4..8].copy_from_slice(&layout.version.to_le_bytes());
            // SAFETY: Valid layout buffer.
            let st = unsafe { get_fn(buf.as_mut_ptr()) };
            if st != status::OK {
                last = st;
                continue;
            }
            let base = self.controller_index * layout.stride;
            buf[base + layout.flag_offset] = 1;
            buf[base + layout.tpp_offset..base + layout.tpp_offset + 4]
                .copy_from_slice(&value.to_le_bytes());
            // SAFETY: Valid layout buffer populated by `get_fn`.
            return check_status(unsafe { set_fn(buf.as_mut_ptr()) });
        }
        Err(NvApiError::Status(last))
    }
}

impl Drop for PcfPowerController {
    fn drop(&mut self) {
        if let Ok(ptr) = resolve_raw(fn_id::PCF_MODE1_UNLOAD) {
            // SAFETY: Signature matches `NvAPI_PCF_Mode1Unload`.
            let func: unsafe extern "system" fn(i32) -> i32 = unsafe { transmute(ptr) };
            // SAFETY: Clean up Mode 1 PCF handle.
            let _ = unsafe { func(1) };
        }
    }
}

fn probe_wmi_nvidia_controller() -> Option<bool> {
    let rows = match llt_hw::wmi::query(
        llt_hw::wmi::NS_CIMV2,
        "SELECT PNPDeviceID, ConfigManagerErrorCode, Status FROM Win32_VideoController",
    ) {
        Ok(r) => r,
        Err(err) => {
            warn!("WMI Win32_VideoController query failed: {}", err);
            return None;
        }
    };
    let mut found_nvidia = false;
    for row in rows {
        let pnp = row
            .get("PNPDeviceID")
            .and_then(llt_hw::wmi::WmiValue::as_str)
            .unwrap_or_default()
            .to_ascii_uppercase();
        if !pnp.contains("VEN_10DE") {
            continue;
        }
        found_nvidia = true;
        let err_code = row
            .get("ConfigManagerErrorCode")
            .and_then(llt_hw::wmi::WmiValue::as_u32)
            .unwrap_or(u32::MAX);
        let status_str = row
            .get("Status")
            .and_then(llt_hw::wmi::WmiValue::as_str)
            .unwrap_or_default();
        if err_code == 0 && status_str.eq_ignore_ascii_case("OK") {
            return Some(true);
        }
    }
    if found_nvidia {
        // NVIDIA device exists but is currently disabled/waking — do not cache `false`.
        None
    } else {
        Some(false)
    }
}

#[cfg(test)]
#[allow(clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn nvapi_struct_sizes_and_version_words_match_native_abi() {
        assert_eq!(size_of::<PrivateActiveApplicationV2>(), 264);
        assert_eq!(PrivateActiveApplicationV2::default().version, 0x0002_0108);

        assert_eq!(size_of::<CoprocInfoV7>(), 96);
        assert_eq!(CoprocInfoV7::default().version, 0x0007_0060);
        assert_eq!(size_of::<CoprocInfoV8>(), 108);
        assert_eq!(CoprocInfoV8::default().version, 0x0008_006C);

        assert_eq!(size_of::<Gc6DebugInfoV2>(), 12);
        assert_eq!(Gc6DebugInfoV2::default().version, 0x0002_000C);

        assert_eq!(size_of::<PrivateRatedTdpControlV1>(), 12);
        assert_eq!(
            PrivateRatedTdpControlV1::enable_rated_tdp().version,
            0x0001_000C
        );

        assert_eq!(size_of::<ClockBoostLockEntry>(), 24);
        assert_eq!(size_of::<PrivateClockBoostLockV2>(), 780);
        assert_eq!(PrivateClockBoostLockV2::default().version, 0x0002_030C);

        assert_eq!(size_of::<ClockBoostMaskEntry>(), 24);
        assert_eq!(size_of::<PrivateClockBoostMasksV1>(), 6188);
        assert_eq!(PrivateClockBoostMasksV1::default().version, 0x0001_182C);

        assert_eq!(size_of::<ClockBoostRange>(), 72);
        assert_eq!(size_of::<PrivateClockBoostRangesV1>(), 2344);
        assert_eq!(PrivateClockBoostRangesV1::default().version, 0x0001_0928);

        assert_eq!(size_of::<VfPoint>(), 28);
        assert_eq!(size_of::<PrivateClientClkVfPointsStatusV1>(), 7208);
        let mask = PrivateClockBoostMasksV1::default();
        assert_eq!(
            PrivateClientClkVfPointsStatusV1::with_version_and_mask(2, &mask).version,
            0x0002_1C28
        );
        assert_eq!(
            PrivateClientClkVfPointsStatusV1::with_version_and_mask(1, &mask).version,
            0x0001_1C28
        );

        assert_eq!(size_of::<GpuDeltaEntry>(), 36);
        assert_eq!(size_of::<PrivateClockBoostTableV1>(), 9248);
        assert_eq!(
            PrivateClockBoostTableV1::with_version_and_mask(2, &mask).version,
            0x0002_2420
        );

        assert_eq!(size_of::<PerformanceStates20ParameterDelta>(), 12);
        assert_eq!(size_of::<PerformanceStates20ClockEntryV1>(), 44);
        assert_eq!(size_of::<PerformanceStates20BaseVoltageEntryV1>(), 24);
        assert_eq!(size_of::<PerformanceState20>(), 456);
        assert_eq!(size_of::<PerformanceStates20InfoV1>(), 7316);
        assert_eq!(PerformanceStates20InfoV1::default().version, 0x0001_1C94);
        assert_eq!(size_of::<PerformanceStates20InfoV2>(), 7416);
        assert_eq!(
            PerformanceStates20InfoV2::with_version(2).base.version,
            0x0002_1CF8
        );
        assert_eq!(
            PerformanceStates20InfoV2::with_version(3).base.version,
            0x0003_1CF8
        );

        assert_eq!(size_of::<DynamicPerformanceStatesInfoV1>(), 72);
        assert_eq!(
            DynamicPerformanceStatesInfoV1::default().version,
            0x0001_0048
        );
        assert_eq!(size_of::<ClockFrequencies>(), 264);
        assert_eq!(
            ClockFrequencies::with_version_and_type(3, ClockType::Current).version,
            0x0003_0108
        );
        assert_eq!(size_of::<ThermalSettings>(), 68);
        assert_eq!(ThermalSettings::with_version(2).version, 0x0002_0044);
        assert_eq!(size_of::<DisplayDriverMemoryInfoV1>(), 20);
        assert_eq!(size_of::<DisplayDriverMemoryInfoV2>(), 24);
        assert_eq!(size_of::<DisplayDriverMemoryInfoV3>(), 32);
        assert_eq!(size_of::<DisplayIdsV2>(), 16);
        assert_eq!(DisplayIdsV2::default().version, 0x0003_0010);

        assert_eq!(PCF_LAYOUTS[0].version, 0x0001_0C88);
        assert_eq!(PCF_LAYOUTS[1].version, 0x0002_1640);
        assert_eq!(make_nvapi_version(12808, 3), 0x0003_3208);
        assert_eq!(fn_id::UNLOAD, 0xD22B_DD7E);
    }

    #[test]
    fn coproc_body_reads_exact_byte_offsets() {
        let mut v8 = CoprocInfoV8::default();
        v8.body[0x20] = 2; // abs offset +0x24 -> Gc6
        v8.body[0x24..0x28].copy_from_slice(&0x1234_5678u32.to_le_bytes()); // abs +0x28
        let parsed = parse_coproc_body(&v8.body);
        assert_eq!(parsed.power_state, CoprocPowerState::Gc6);
        assert_eq!(parsed.not_enter_gc6_reason, 0x1234_5678);
    }
}
