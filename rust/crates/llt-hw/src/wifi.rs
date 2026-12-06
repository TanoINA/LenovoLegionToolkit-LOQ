use std::ffi::c_void;
use std::mem::size_of;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::WiFi::{
    DOT11_RADIO_STATE, WLAN_CONNECTION_ATTRIBUTES, WLAN_INTERFACE_INFO_LIST, WLAN_PHY_RADIO_STATE,
    WlanCloseHandle, WlanEnumInterfaces, WlanFreeMemory, WlanOpenHandle, WlanQueryInterface,
    WlanSetInterface, dot11_radio_state_off, dot11_radio_state_on,
    wlan_intf_opcode_current_connection, wlan_intf_opcode_radio_state,
};

use crate::HwError;

struct WlanHandle(HANDLE);

impl WlanHandle {
    fn open() -> Result<Self, HwError> {
        let mut negotiated = 0u32;
        let mut handle = HANDLE::default();
        // SAFETY: Opens Native Wi-Fi client handle (client version 2).
        let rc = unsafe { WlanOpenHandle(2, None, &mut negotiated, &mut handle) };
        if rc != 0 {
            return Err(HwError::Win32 {
                op: "WlanOpenHandle",
                message: format!("Win32 error {rc}"),
            });
        }
        Ok(Self(handle))
    }
}

impl Drop for WlanHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            // SAFETY: Closes owned WLAN client handle.
            unsafe {
                let _ = WlanCloseHandle(self.0, None);
            }
        }
    }
}

fn set_all_radios(state: DOT11_RADIO_STATE) -> Result<(), HwError> {
    let wlan = WlanHandle::open()?;
    let mut list_ptr: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
    // SAFETY: Enumerates wireless LAN interfaces; freed via `WlanFreeMemory`.
    let rc = unsafe { WlanEnumInterfaces(wlan.0, None, &mut list_ptr) };
    if rc != 0 || list_ptr.is_null() {
        return Err(HwError::Win32 {
            op: "WlanEnumInterfaces",
            message: format!("Win32 error {rc}"),
        });
    }

    // SAFETY: `list_ptr` is non-null and holds `dwNumberOfItems` contiguous `WLAN_INTERFACE_INFO`.
    let count = unsafe { (*list_ptr).dwNumberOfItems as usize };
    let items = unsafe { std::slice::from_raw_parts((*list_ptr).InterfaceInfo.as_ptr(), count) };
    for iface in items {
        let radio = WLAN_PHY_RADIO_STATE {
            dwPhyIndex: 0,
            dot11SoftwareRadioState: state,
            dot11HardwareRadioState: state,
        };
        // SAFETY: Sets software radio state for PHY index 0 on `iface.InterfaceGuid`.
        let set_rc = unsafe {
            WlanSetInterface(
                wlan.0,
                &iface.InterfaceGuid,
                wlan_intf_opcode_radio_state,
                size_of::<WLAN_PHY_RADIO_STATE>() as u32,
                (&radio as *const WLAN_PHY_RADIO_STATE).cast::<c_void>(),
                None,
            )
        };
        if set_rc != 0 {
            tracing::debug!("WlanSetInterface returned {set_rc}");
        }
    }

    // SAFETY: Frees memory allocated by `WlanEnumInterfaces`.
    unsafe {
        WlanFreeMemory(list_ptr.cast::<c_void>());
    }
    Ok(())
}

pub fn turn_on() -> Result<(), HwError> {
    set_all_radios(dot11_radio_state_on)
}

pub fn turn_off() -> Result<(), HwError> {
    set_all_radios(dot11_radio_state_off)
}

pub fn get_connected_ssid() -> Result<Option<String>, HwError> {
    let wlan = WlanHandle::open()?;
    let mut list_ptr: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
    // SAFETY: Enumerates WLAN interfaces.
    let rc = unsafe { WlanEnumInterfaces(wlan.0, None, &mut list_ptr) };
    if rc != 0 || list_ptr.is_null() {
        return Ok(None);
    }

    let mut found = None;
    // SAFETY: Iterates valid interface entries inside `list_ptr`.
    let count = unsafe { (*list_ptr).dwNumberOfItems as usize };
    let items = unsafe { std::slice::from_raw_parts((*list_ptr).InterfaceInfo.as_ptr(), count) };

    for iface in items {
        let mut data_size = 0u32;
        let mut data_ptr: *mut c_void = std::ptr::null_mut();
        // SAFETY: Queries current connection attributes on `iface.InterfaceGuid`.
        let q_rc = unsafe {
            WlanQueryInterface(
                wlan.0,
                &iface.InterfaceGuid,
                wlan_intf_opcode_current_connection,
                None,
                &mut data_size,
                &mut data_ptr,
                None,
            )
        };
        if q_rc == 0
            && !data_ptr.is_null()
            && data_size as usize >= size_of::<WLAN_CONNECTION_ATTRIBUTES>()
        {
            // SAFETY: Buffer is at least `size_of::<WLAN_CONNECTION_ATTRIBUTES>()`.
            let conn = unsafe { &*data_ptr.cast::<WLAN_CONNECTION_ATTRIBUTES>() };
            let ssid = &conn.wlanAssociationAttributes.dot11Ssid;
            let len = (ssid.uSSIDLength as usize).min(ssid.ucSSID.len());
            if len > 0 {
                found = Some(String::from_utf8_lossy(&ssid.ucSSID[..len]).into_owned());
            }
            // SAFETY: Frees memory allocated by `WlanQueryInterface`.
            unsafe {
                WlanFreeMemory(data_ptr);
            }
            if found.is_some() {
                break;
            }
        }
    }

    // SAFETY: Frees interface list memory.
    unsafe {
        WlanFreeMemory(list_ptr.cast::<c_void>());
    }
    Ok(found)
}
