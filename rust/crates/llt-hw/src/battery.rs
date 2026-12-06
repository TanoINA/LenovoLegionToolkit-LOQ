use std::mem::{offset_of, size_of};
use std::sync::Mutex;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, GUID_DEVCLASS_BATTERY, HDEVINFO,
    SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList,
    SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
};
use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, GetLastError, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_READ_DATA, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FILE_WRITE_DATA, OPEN_EXISTING,
};
use windows::Win32::System::Power::{
    BATTERY_INFORMATION, BATTERY_QUERY_INFORMATION, BATTERY_STATUS, BATTERY_WAIT_STATUS,
    BatteryInformation as BATTERY_INFO_LEVEL, GetSystemPowerStatus,
    IOCTL_BATTERY_QUERY_INFORMATION, IOCTL_BATTERY_QUERY_STATUS, IOCTL_BATTERY_QUERY_TAG,
    SYSTEM_POWER_STATUS,
};
use windows::core::PCWSTR;

use crate::HwError;
use crate::drivers::{DeviceHandle, DriverHub, IOCTL_ENERGY_BATTERY_INFORMATION};

/// Exact ABI mirror of C# `[StructLayout(LayoutKind.Sequential)] LENOVO_BATTERY_INFORMATION`
/// (`LenovoLegionToolkit.Lib/Native.cs:16-26`): 13 bytes + 1 padding byte + 3x u16 + 64 bytes = 84 bytes.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct LenovoBatteryInformation {
    pub bytes1: [u8; 13],
    pub temperature: u16,
    pub manufacture_date: u16,
    pub first_use_date: u16,
    pub bytes2: [u8; 64],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatterySnapshot {
    pub is_charging: bool,
    pub battery_percentage: u8,
    pub battery_life_remaining_secs: i32,
    pub full_battery_life_remaining_secs: i32,
    pub discharge_rate_mw: i32,
    pub min_discharge_rate_mw: i32,
    pub max_discharge_rate_mw: i32,
    pub estimate_charge_remaining_mwh: i32,
    pub design_capacity_mwh: i32,
    pub full_charge_capacity_mwh: i32,
    pub cycle_count: i32,
    pub is_low_battery: bool,
    pub temperature_c: Option<f64>,
    pub manufacture_date: Option<NaiveDate>,
    pub first_use_date: Option<NaiveDate>,
}

struct DischargeTracker {
    min_rate: i32,
    max_rate: i32,
}

impl Default for DischargeTracker {
    fn default() -> Self {
        Self {
            min_rate: i32::MAX,
            max_rate: 0,
        }
    }
}

impl DischargeTracker {
    fn update(&mut self, rate: i32) -> (i32, i32) {
        if rate == i32::MIN {
            return (
                if self.min_rate == i32::MAX {
                    0
                } else {
                    self.min_rate
                },
                self.max_rate,
            );
        }

        if rate == 0
            || (rate > 0 && (self.min_rate < 0 || self.max_rate < 0))
            || (rate < 0 && (self.min_rate > 0 || self.max_rate > 0))
        {
            self.min_rate = i32::MAX;
            self.max_rate = 0;
        }

        if rate != 0 {
            if self.max_rate == 0 || rate.saturating_abs() < self.min_rate.saturating_abs() {
                self.min_rate = rate;
            }
            if rate.saturating_abs() > self.max_rate.saturating_abs() {
                self.max_rate = rate;
            }
        }

        (
            if self.min_rate == i32::MAX {
                0
            } else {
                self.min_rate
            },
            self.max_rate,
        )
    }
}

pub struct BatteryReader {
    tracker: Mutex<DischargeTracker>,
}

impl Default for BatteryReader {
    fn default() -> Self {
        Self {
            tracker: Mutex::new(DischargeTracker::default()),
        }
    }
}

impl BatteryReader {
    pub fn read(&self, drivers: &DriverHub) -> Result<BatterySnapshot, HwError> {
        let (handle, tag) = open_active_battery()?;
        let info = query_battery_info(&handle, tag)?;
        let status = query_battery_status(&handle, tag)?;

        let (min_rate, max_rate) = {
            let mut guard = match self.tracker.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            guard.update(status.Rate)
        };

        let mut sps = SYSTEM_POWER_STATUS::default();
        // SAFETY: Populates caller-owned `SYSTEM_POWER_STATUS`.
        unsafe { GetSystemPowerStatus(&mut sps) }.map_err(|e| HwError::Win32 {
            op: "GetSystemPowerStatus",
            message: e.to_string(),
        })?;

        let (temperature_c, manufacture_date, first_use_date) =
            match find_lenovo_battery_info(drivers) {
                Some(lbi) => (
                    decode_temperature_c(lbi.temperature),
                    decode_lenovo_date(lbi.manufacture_date),
                    decode_lenovo_date(lbi.first_use_date),
                ),
                None => (None, None, None),
            };

        let rate = status.Rate;
        let reported_min = if rate == 0 || rate == i32::MIN {
            0
        } else {
            min_rate
        };

        Ok(BatterySnapshot {
            is_charging: sps.ACLineStatus == 1,
            battery_percentage: sps.BatteryLifePercent,
            battery_life_remaining_secs: sps.BatteryLifeTime as i32,
            full_battery_life_remaining_secs: sps.BatteryFullLifeTime as i32,
            discharge_rate_mw: rate,
            min_discharge_rate_mw: reported_min,
            max_discharge_rate_mw: max_rate,
            estimate_charge_remaining_mwh: status.Capacity as i32,
            design_capacity_mwh: info.DesignedCapacity as i32,
            full_charge_capacity_mwh: info.FullChargedCapacity as i32,
            cycle_count: info.CycleCount as i32,
            is_low_battery: sps.ACLineStatus == 0 && info.DefaultAlert2 >= status.Capacity,
            temperature_c,
            manufacture_date,
            first_use_date,
        })
    }
}

struct OwnedDevInfo(HDEVINFO);

impl Drop for OwnedDevInfo {
    fn drop(&mut self) {
        if !self.0.is_invalid() && self.0 != HDEVINFO(INVALID_HANDLE_VALUE.0 as isize) {
            // SAFETY: `self.0` was returned by `SetupDiGetClassDevsW` and is destroyed once.
            unsafe {
                let _ = SetupDiDestroyDeviceInfoList(self.0);
            }
        }
    }
}

fn open_active_battery() -> Result<(DeviceHandle, u32), HwError> {
    let guid = GUID_DEVCLASS_BATTERY;
    // SAFETY: Enumerates present battery device interfaces.
    let dev_info_raw = unsafe {
        SetupDiGetClassDevsW(
            Some(&guid),
            None,
            None,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    }
    .map_err(|e| HwError::Win32 {
        op: "SetupDiGetClassDevsW(BATTERY)",
        message: e.to_string(),
    })?;
    let dev_info = OwnedDevInfo(dev_info_raw);

    for index in 0u32..32 {
        let mut iface_data = SP_DEVICE_INTERFACE_DATA {
            cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            ..Default::default()
        };

        // SAFETY: `iface_data.cbSize` is exact native `size_of::<SP_DEVICE_INTERFACE_DATA>()`.
        let ok =
            unsafe { SetupDiEnumDeviceInterfaces(dev_info.0, None, &guid, index, &mut iface_data) };
        if ok.is_err() {
            let err = unsafe { GetLastError() };
            if err == ERROR_NO_MORE_ITEMS {
                break;
            }
            continue;
        }

        if let Some(handle) = open_interface_device(dev_info.0, &iface_data)
            && let Ok(tag) = handle.ioctl::<u32, u32>("battery", IOCTL_BATTERY_QUERY_TAG, &0u32)
            && tag != 0
        {
            return Ok((handle, tag));
        }
    }

    Err(HwError::Unsupported(
        "no active battery device found".to_string(),
    ))
}

fn open_interface_device(
    dev_info: HDEVINFO,
    iface_data: &SP_DEVICE_INTERFACE_DATA,
) -> Option<DeviceHandle> {
    let mut required_size: u32 = 0;
    // SAFETY: First call queries required byte size for variable-length `SP_DEVICE_INTERFACE_DETAIL_DATA_W`.
    let _ = unsafe {
        SetupDiGetDeviceInterfaceDetailW(
            dev_info,
            iface_data,
            None,
            0,
            Some(&mut required_size),
            None,
        )
    };

    let min_size = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
    if required_size < min_size {
        return None;
    }

    // Allocate u32-aligned buffer large enough for `required_size` bytes.
    let word_count = (required_size as usize).div_ceil(size_of::<u32>());
    let mut aligned_buf = vec![0u32; word_count];
    let detail_ptr = aligned_buf
        .as_mut_ptr()
        .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();

    // SAFETY: CRITICAL ABI INVARIANT (AGENTS.md): `cbSize` MUST be `size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>()`
    // (8 bytes on x64 Windows), NEVER a manual offset formula.
    unsafe {
        (*detail_ptr).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        SetupDiGetDeviceInterfaceDetailW(
            dev_info,
            iface_data,
            Some(detail_ptr),
            required_size,
            None,
            None,
        )
        .ok()?;
    }

    let path_ptr = unsafe { std::ptr::addr_of!((*detail_ptr).DevicePath) }.cast::<u16>();
    // SAFETY: `path_ptr` points to a NUL-terminated UTF-16 path inside `aligned_buf`.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(path_ptr),
            FILE_READ_DATA.0 | FILE_WRITE_DATA.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    }
    .ok()?;

    DeviceHandle::from_raw_handle(handle)
}

fn query_battery_info(handle: &DeviceHandle, tag: u32) -> Result<BATTERY_INFORMATION, HwError> {
    let query = BATTERY_QUERY_INFORMATION {
        BatteryTag: tag,
        InformationLevel: BATTERY_INFO_LEVEL,
        AtRate: 0,
    };
    handle.ioctl("battery", IOCTL_BATTERY_QUERY_INFORMATION, &query)
}

fn query_battery_status(handle: &DeviceHandle, tag: u32) -> Result<BATTERY_STATUS, HwError> {
    let wait = BATTERY_WAIT_STATUS {
        BatteryTag: tag,
        Timeout: 0,
        PowerState: 0,
        LowCapacity: 0,
        HighCapacity: 0,
    };
    handle.ioctl("battery", IOCTL_BATTERY_QUERY_STATUS, &wait)
}

fn find_lenovo_battery_info(drivers: &DriverHub) -> Option<LenovoBatteryInformation> {
    for index in 0u32..3 {
        if let Ok(info) = drivers
            .energy_ioctl::<u32, LenovoBatteryInformation>(IOCTL_ENERGY_BATTERY_INFORMATION, &index)
            && info.temperature != u16::MIN
            && info.temperature != u16::MAX
        {
            return Some(info);
        }
    }
    None
}

pub fn decode_temperature_c(raw: u16) -> Option<f64> {
    let value = (f64::from(raw) - 2731.6) / 10.0;
    if value < 0.0 { None } else { Some(value) }
}

pub fn decode_lenovo_date(raw: u16) -> Option<NaiveDate> {
    if raw < 1 {
        return None;
    }
    let year = i32::from(raw >> 9) + 1980;
    let month = u32::from((raw >> 5) & 0x0F);
    let day = u32::from(raw & 0x1F);
    if !(2018..=2030).contains(&year) {
        return None;
    }
    NaiveDate::from_ymd_opt(year, month, day)
}

pub fn abi_offset_check() -> (usize, usize, usize) {
    (
        size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>(),
        size_of::<LenovoBatteryInformation>(),
        offset_of!(LenovoBatteryInformation, temperature),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win32_battery_and_setupapi_abi_sizes_match_x64() {
        let (detail_size, lenovo_size, temp_offset) = abi_offset_check();
        #[cfg(target_pointer_width = "64")]
        assert_eq!(
            detail_size, 8,
            "SP_DEVICE_INTERFACE_DETAIL_DATA_W must be 8 bytes on x64"
        );
        assert_eq!(
            lenovo_size, 84,
            "LENOVO_BATTERY_INFORMATION must be 84 bytes"
        );
        assert_eq!(
            temp_offset, 14,
            "LENOVO_BATTERY_INFORMATION.Temperature must be at offset 14"
        );
    }

    #[test]
    fn decode_temperature_and_date_match_csharp() {
        // 3032 tenths of Kelvin => (3032 - 2731.6) / 10 = 30.04 C
        let temp = decode_temperature_c(3032).unwrap_or(-1.0);
        assert!((temp - 30.04).abs() < 0.01);
        assert_eq!(decode_temperature_c(0), None);

        // 2024-06-15 => ((2024-1980) << 9) | (6 << 5) | 15
        let packed: u16 = ((2024 - 1980) << 9) | (6 << 5) | 15;
        assert_eq!(
            decode_lenovo_date(packed),
            NaiveDate::from_ymd_opt(2024, 6, 15)
        );
        assert_eq!(decode_lenovo_date(0), None);
    }
}
