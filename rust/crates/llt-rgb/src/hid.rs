use std::ffi::c_void;
use std::mem::size_of;

use llt_hw::drivers::DeviceHandle;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, HDEVINFO, SP_DEVICE_INTERFACE_DATA,
    SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces,
    SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
};
use windows::Win32::Devices::HumanInterfaceDevice::{
    HIDD_ATTRIBUTES, HIDP_CAPS, HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetFeature,
    HidD_GetHidGuid, HidD_GetPreparsedData, HidD_SetFeature, HidP_GetCaps, PHIDP_PREPARSED_DATA,
};
use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, GetLastError, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_READ_DATA, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FILE_WRITE_DATA, OPEN_EXISTING,
};
use windows::core::PCWSTR;

use crate::RgbError;

pub const ITE_VENDOR_ID: u16 = 0x048D;
pub const RGB_4ZONE_PID_MASK: u16 = 0xFF00;
pub const RGB_4ZONE_PID_MASKED: u16 = 0xC900;
pub const RGB_4ZONE_REPORT_LEN: u16 = 0x21; // 33 bytes
pub const SPECTRUM_REPORT_LEN: u16 = 0x03C0; // 960 bytes

struct OwnedDevInfo(HDEVINFO);

impl Drop for OwnedDevInfo {
    fn drop(&mut self) {
        if !self.0.is_invalid() && self.0 != HDEVINFO(INVALID_HANDLE_VALUE.0 as isize) {
            // SAFETY: Destroys owned `HDEVINFO` list once on drop.
            unsafe {
                let _ = SetupDiDestroyDeviceInfoList(self.0);
            }
        }
    }
}

pub struct HidDeviceInfo {
    pub handle: DeviceHandle,
    pub vendor_id: u16,
    pub product_id: u16,
    pub feature_report_len: u16,
}

pub fn find_hid_devices(
    vendor_id: u16,
    product_mask: Option<(u16, u16)>,
    feature_report_len: u16,
) -> Result<Vec<HidDeviceInfo>, RgbError> {
    // SAFETY: Queries Windows HID device interface class GUID.
    let hid_guid = unsafe { HidD_GetHidGuid() };

    // SAFETY: Enumerates present HID device interfaces.
    let dev_info_raw = unsafe {
        SetupDiGetClassDevsW(
            Some(&hid_guid),
            None,
            None,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    }
    .map_err(|e| RgbError::Hid {
        op: "SetupDiGetClassDevsW(HID)",
        message: e.to_string(),
    })?;
    let dev_info = OwnedDevInfo(dev_info_raw);

    let mut found = Vec::new();
    for index in 0u32..512 {
        let mut iface_data = SP_DEVICE_INTERFACE_DATA {
            cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            ..Default::default()
        };

        // SAFETY: Enumerates HID interfaces using exact native `size_of::<SP_DEVICE_INTERFACE_DATA>()`.
        let ok = unsafe {
            SetupDiEnumDeviceInterfaces(dev_info.0, None, &hid_guid, index, &mut iface_data)
        };
        if ok.is_err() {
            let err = unsafe { GetLastError() };
            if err == ERROR_NO_MORE_ITEMS {
                break;
            }
            continue;
        }

        let Some(handle) = open_hid_interface(dev_info.0, &iface_data) else {
            continue;
        };

        let mut attrs = HIDD_ATTRIBUTES {
            Size: size_of::<HIDD_ATTRIBUTES>() as u32,
            ..Default::default()
        };
        // SAFETY: Queries USB VID/PID attributes from open HID handle.
        if unsafe { HidD_GetAttributes(handle.raw(), &mut attrs) } == 0 {
            continue;
        }
        if attrs.VendorID != vendor_id {
            continue;
        }
        if let Some((mask, masked)) = product_mask
            && (attrs.ProductID & mask) != masked
        {
            continue;
        }

        let mut preparsed = PHIDP_PREPARSED_DATA::default();
        // SAFETY: Obtains HID preparsed report descriptor and always frees it via `HidD_FreePreparsedData`.
        if unsafe { HidD_GetPreparsedData(handle.raw(), &mut preparsed) } == 0 {
            continue;
        }

        let mut caps = HIDP_CAPS::default();
        let caps_ok = unsafe { HidP_GetCaps(preparsed, &mut caps) }.is_ok();
        // SAFETY: Frees preparsed data allocated by `HidD_GetPreparsedData`.
        unsafe {
            let _ = HidD_FreePreparsedData(preparsed);
        }

        if caps_ok && caps.FeatureReportByteLength == feature_report_len {
            found.push(HidDeviceInfo {
                handle,
                vendor_id: attrs.VendorID,
                product_id: attrs.ProductID,
                feature_report_len: caps.FeatureReportByteLength,
            });
        }
    }

    Ok(found)
}

fn open_hid_interface(
    dev_info: HDEVINFO,
    iface_data: &SP_DEVICE_INTERFACE_DATA,
) -> Option<DeviceHandle> {
    let mut required_size = 0u32;
    // SAFETY: Queries required byte size for variable-length `SP_DEVICE_INTERFACE_DETAIL_DATA_W`.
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
    // SAFETY: `path_ptr` points to a NUL-terminated UTF-16 device path inside `aligned_buf`.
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

pub fn set_feature_report(handle: &DeviceHandle, report: &[u8]) -> Result<(), RgbError> {
    // SAFETY: Sends HID feature report buffer to open HID device.
    let ok = unsafe {
        HidD_SetFeature(
            handle.raw(),
            report.as_ptr().cast::<c_void>(),
            report.len() as u32,
        )
    };
    if ok != 0 {
        Ok(())
    } else {
        Err(RgbError::Hid {
            op: "HidD_SetFeature",
            message: format!("Win32 error {:?}", unsafe { GetLastError() }),
        })
    }
}

pub fn get_feature_report(handle: &DeviceHandle, report: &mut [u8]) -> Result<(), RgbError> {
    // SAFETY: Reads HID feature report into caller-owned buffer (report[0] holds report ID).
    let ok = unsafe {
        HidD_GetFeature(
            handle.raw(),
            report.as_mut_ptr().cast::<c_void>(),
            report.len() as u32,
        )
    };
    if ok != 0 {
        Ok(())
    } else {
        Err(RgbError::Hid {
            op: "HidD_GetFeature",
            message: format!("Win32 error {:?}", unsafe { GetLastError() }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setupapi_hid_abi_size_matches_x64() {
        #[cfg(target_pointer_width = "64")]
        assert_eq!(size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>(), 8);
    }
}
