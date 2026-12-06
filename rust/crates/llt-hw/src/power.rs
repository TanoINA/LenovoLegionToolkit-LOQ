use std::ffi::c_void;
use std::mem::size_of;

use llt_core::settings::types::WindowsPowerMode;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use windows::Win32::Foundation::{FreeLibrary, HLOCAL, LocalFree};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Power::{
    ACCESS_SCHEME, GetSystemPowerStatus, PowerEnumerate, PowerGetActiveScheme,
    PowerReadACValueIndex, PowerReadFriendlyName, PowerSetActiveScheme, SYSTEM_POWER_STATUS,
};
use windows::core::{GUID, PCWSTR, s};

use crate::HwError;
use crate::compatibility::{LegionSeries, MachineInformation};
use crate::lenovo_wmi;

pub const BALANCED_POWER_PLAN_GUID: Uuid = Uuid::from_bytes([
    0x38, 0x1b, 0x42, 0x22, 0xf6, 0x94, 0x41, 0xf0, 0x96, 0x85, 0xff, 0x5b, 0xb2, 0x60, 0xdf, 0x2e,
]);

pub const OVERLAY_BEST_POWER_EFFICIENCY: Uuid = Uuid::from_bytes([
    0x96, 0x1c, 0xc7, 0x77, 0x25, 0x47, 0x4f, 0x9d, 0x81, 0x74, 0x7d, 0x86, 0x18, 0x1b, 0x8a, 0x7a,
]);

pub const OVERLAY_BALANCED: Uuid = Uuid::nil();

pub const OVERLAY_BEST_PERFORMANCE: Uuid = Uuid::from_bytes([
    0xde, 0xd5, 0x74, 0xb5, 0x45, 0xa0, 0x4f, 0x42, 0x87, 0x37, 0x46, 0x34, 0x5c, 0x09, 0xc2, 0x38,
]);

const NO_SUBGROUP_GUID: Uuid = Uuid::from_bytes([
    0xfe, 0xa3, 0x41, 0x3e, 0x7e, 0x05, 0x49, 0x11, 0x9a, 0x71, 0x70, 0x03, 0x31, 0xf1, 0xc2, 0x94,
]);

const PERSONALITY_GUID: Uuid = Uuid::from_bytes([
    0x24, 0x5d, 0x85, 0x41, 0x39, 0x43, 0x44, 0x22, 0xb0, 0x25, 0x13, 0xa7, 0x84, 0xf6, 0x79, 0xb7,
]);

const PERSONALITY_BALANCED: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PowerAdapterStatus {
    Connected,
    ConnectedLowWattage,
    Disconnected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowsPowerPlan {
    pub guid: Uuid,
    pub name: String,
    pub is_active: bool,
}

pub fn uuid_to_win_guid(u: Uuid) -> GUID {
    let (d1, d2, d3, d4) = u.as_fields();
    GUID::from_values(d1, d2, d3, *d4)
}

pub fn win_guid_to_uuid(g: GUID) -> Uuid {
    Uuid::from_fields(g.data1, g.data2, g.data3, &g.data4)
}

pub fn is_battery_saver_enabled() -> bool {
    let mut sps = SYSTEM_POWER_STATUS::default();
    // SAFETY: Queries Windows system power status.
    if unsafe { GetSystemPowerStatus(&mut sps) }.is_ok() {
        sps.SystemStatusFlag == 1
    } else {
        false
    }
}

pub fn get_power_adapter_status(mi: Option<&MachineInformation>) -> PowerAdapterStatus {
    let mut sps = SYSTEM_POWER_STATUS::default();
    // SAFETY: Queries AC line status from Windows kernel.
    if unsafe { GetSystemPowerStatus(&mut sps) }.is_err() {
        return PowerAdapterStatus::Disconnected;
    }
    if sps.ACLineStatus != 1 {
        return PowerAdapterStatus::Disconnected;
    }

    let check_low_wattage = mi.is_some_and(|m| {
        matches!(
            m.series,
            LegionSeries::Legion5
                | LegionSeries::LegionSlim5
                | LegionSeries::LegionPro5
                | LegionSeries::Legion7
                | LegionSeries::LegionPro7
                | LegionSeries::Legion9
                | LegionSeries::LegionGo
                | LegionSeries::LegionLegacy
        )
    });

    if check_low_wattage {
        let fit_for_oc = lenovo_wmi::gamezone::is_ac_fit_for_oc().unwrap_or(1) == 1;
        let charge_ok = lenovo_wmi::gamezone::get_power_charge_mode().unwrap_or(1) == 1;
        if !fit_for_oc || !charge_ok {
            return PowerAdapterStatus::ConnectedLowWattage;
        }
    }

    PowerAdapterStatus::Connected
}

pub fn get_active_power_plan() -> Result<Uuid, HwError> {
    let mut active_ptr: *mut GUID = std::ptr::null_mut();
    // SAFETY: `PowerGetActiveScheme` allocates a `GUID` that must be freed with `LocalFree`.
    let rc = unsafe { PowerGetActiveScheme(None, &mut active_ptr) };
    if rc.0 != 0 || active_ptr.is_null() {
        return Err(HwError::Win32 {
            op: "PowerGetActiveScheme",
            message: format!("Win32 error {}", rc.0),
        });
    }
    // SAFETY: `active_ptr` is non-null and valid until `LocalFree`.
    let guid = unsafe { *active_ptr };
    unsafe {
        let _ = LocalFree(Some(HLOCAL(active_ptr.cast::<c_void>())));
    }
    Ok(win_guid_to_uuid(guid))
}

pub fn set_active_power_plan(guid: Uuid) -> Result<(), HwError> {
    let win_guid = uuid_to_win_guid(guid);
    // SAFETY: Switches Windows active power scheme.
    let rc = unsafe { PowerSetActiveScheme(None, Some(&win_guid)) };
    if rc.0 == 0 {
        Ok(())
    } else {
        Err(HwError::Win32 {
            op: "PowerSetActiveScheme",
            message: format!("Win32 error {}", rc.0),
        })
    }
}

pub fn is_plan_based_on_balanced(plan_guid: Uuid) -> bool {
    if plan_guid == BALANCED_POWER_PLAN_GUID {
        return true;
    }
    let scheme = uuid_to_win_guid(plan_guid);
    let subgroup = uuid_to_win_guid(NO_SUBGROUP_GUID);
    let setting = uuid_to_win_guid(PERSONALITY_GUID);
    let mut val = 0u32;
    // SAFETY: Queries `GUID_POWERSCHEME_PERSONALITY` AC index for `plan_guid`.
    let rc = unsafe {
        PowerReadACValueIndex(
            None,
            Some(&scheme),
            Some(&subgroup),
            Some(&setting),
            &mut val,
        )
    };
    rc.0 == 0 && val == PERSONALITY_BALANCED
}

pub fn enumerate_power_plans() -> Result<Vec<WindowsPowerPlan>, HwError> {
    let active = get_active_power_plan().ok();
    let mut plans = Vec::new();

    for index in 0u32..64 {
        let mut guid = GUID::default();
        let mut size = size_of::<GUID>() as u32;
        // SAFETY: Enumerates power scheme GUIDs by index until non-zero return.
        let rc = unsafe {
            PowerEnumerate(
                None,
                None,
                None,
                ACCESS_SCHEME,
                index,
                Some((&mut guid as *mut GUID).cast::<u8>()),
                &mut size,
            )
        };
        if rc.0 != 0 {
            break;
        }
        let uuid = win_guid_to_uuid(guid);
        let name = read_power_plan_name(guid).unwrap_or_else(|| uuid.to_string());
        plans.push(WindowsPowerPlan {
            guid: uuid,
            name,
            is_active: active == Some(uuid),
        });
    }

    Ok(plans)
}

fn read_power_plan_name(guid: GUID) -> Option<String> {
    let mut buf = vec![0u8; 2048];
    let mut size = buf.len() as u32;
    // SAFETY: Reads UTF-16 friendly name for power scheme `guid` into `buf`.
    let rc = unsafe {
        PowerReadFriendlyName(
            None,
            Some(&guid),
            None,
            None,
            Some(buf.as_mut_ptr()),
            &mut size,
        )
    };
    if rc.0 != 0 || size < 2 {
        return None;
    }
    let u16_len = (size as usize / 2).min(buf.len() / 2);
    let units: Vec<u16> = buf[..u16_len * 2]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
        .take_while(|&ch| ch != 0)
        .collect();
    Some(String::from_utf16_lossy(&units))
}

pub fn overlay_guid_for_mode(mode: WindowsPowerMode) -> Uuid {
    match mode {
        WindowsPowerMode::BestPowerEfficiency => OVERLAY_BEST_POWER_EFFICIENCY,
        WindowsPowerMode::Balanced => OVERLAY_BALANCED,
        WindowsPowerMode::BestPerformance => OVERLAY_BEST_PERFORMANCE,
    }
}

/// Applies LOQ AC Power Guard (`WindowsPowerPlanController.cs:160-164`):
/// On LOQ laptops when AC is connected, `BestPowerEfficiency` overlay is coerced to `Balanced`
/// because EC firmware rejects the efficiency overlay on AC.
pub fn coerce_loq_overlay_mode(
    series: LegionSeries,
    is_ac_connected: bool,
    requested: WindowsPowerMode,
) -> WindowsPowerMode {
    if series == LegionSeries::Loq
        && is_ac_connected
        && requested == WindowsPowerMode::BestPowerEfficiency
    {
        WindowsPowerMode::Balanced
    } else {
        requested
    }
}

pub fn set_windows_power_mode_overlay(
    mode: WindowsPowerMode,
    series: LegionSeries,
    is_ac_connected: bool,
) -> Result<(), HwError> {
    if is_battery_saver_enabled() {
        return Ok(());
    }

    let effective = coerce_loq_overlay_mode(series, is_ac_connected, mode);

    // Ensure active power plan is Balanced-based before applying overlay scheme.
    if let Ok(active) = get_active_power_plan()
        && !is_plan_based_on_balanced(active)
    {
        let _ = set_active_power_plan(BALANCED_POWER_PLAN_GUID);
    }

    let dll_name: Vec<u16> = "powrprof.dll"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: Loads system `powrprof.dll` to probe undocumented `PowerSetActiveOverlayScheme`.
    let module =
        unsafe { LoadLibraryW(PCWSTR(dll_name.as_ptr())) }.map_err(|e| HwError::Win32 {
            op: "LoadLibraryW(powrprof.dll)",
            message: e.to_string(),
        })?;

    let proc = unsafe { GetProcAddress(module, s!("PowerSetActiveOverlayScheme")) };
    let result = if let Some(raw_fn) = proc {
        type PowerSetActiveOverlaySchemeFn = unsafe extern "system" fn(GUID) -> u32;
        // SAFETY: `PowerSetActiveOverlayScheme` signature is `DWORD WINAPI (GUID)` verified from C#.
        let func: PowerSetActiveOverlaySchemeFn = unsafe { std::mem::transmute(raw_fn) };
        let guid = uuid_to_win_guid(overlay_guid_for_mode(effective));
        let rc = unsafe { func(guid) };
        if rc == 0 {
            Ok(())
        } else {
            Err(HwError::Win32 {
                op: "PowerSetActiveOverlayScheme",
                message: format!("Win32 error {rc}"),
            })
        }
    } else {
        Err(HwError::Unsupported(
            "PowerSetActiveOverlayScheme export unavailable".to_string(),
        ))
    };

    // SAFETY: Balances `LoadLibraryW`.
    unsafe {
        let _ = FreeLibrary(module);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loq_ac_power_guard_coerces_efficiency_to_balanced() {
        assert_eq!(
            coerce_loq_overlay_mode(
                LegionSeries::Loq,
                true,
                WindowsPowerMode::BestPowerEfficiency
            ),
            WindowsPowerMode::Balanced
        );
        assert_eq!(
            coerce_loq_overlay_mode(
                LegionSeries::Loq,
                false,
                WindowsPowerMode::BestPowerEfficiency
            ),
            WindowsPowerMode::BestPowerEfficiency
        );
        assert_eq!(
            coerce_loq_overlay_mode(
                LegionSeries::Legion5,
                true,
                WindowsPowerMode::BestPowerEfficiency
            ),
            WindowsPowerMode::BestPowerEfficiency
        );
    }

    #[test]
    fn live_power_plans_enumeration_works() {
        let plans = enumerate_power_plans();
        assert!(plans.is_ok(), "enumerate_power_plans failed: {plans:?}");
        if let Ok(list) = plans {
            assert!(!list.is_empty(), "expected at least one Windows power plan");
        }
    }
}
