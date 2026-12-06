use llt_core::settings::types::PowerModeState;
use serde::{Deserialize, Serialize};

use crate::HwError;
use crate::audio;
use crate::compatibility::{BiosVersion, MachineInformation};
use crate::display::{self, DisplayResolution};
use crate::drivers::{
    DriverHub, IOCTL_ENERGY_BATTERY_CHARGE_MODE, IOCTL_ENERGY_BATTERY_NIGHT_CHARGE,
    IOCTL_ENERGY_KEYBOARD, IOCTL_ENERGY_SETTINGS,
};
use crate::god_mode::{power_mode_from_wire, power_mode_wire_value};
use crate::lenovo_wmi::{self, CapabilityId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlwaysOnUsbState {
    Off,
    OnWhenSleeping,
    OnAlways,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BatteryChargeMode {
    Conservation,
    Normal,
    RapidCharge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BinaryState {
    Off,
    On,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HybridModeState {
    On,
    OnIGPUOnly,
    OnAuto,
    Uma,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InstantBootState {
    Off,
    AcAdapter,
    UsbPowerDelivery,
    AcAdapterAndUsbPowerDelivery,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WhiteKeyboardBacklightState {
    Off,
    Low,
    High,
    Auto,
}

// --- Pure codec helpers (unit-testable without hardware) ---

pub fn decode_always_on_usb(raw: u32) -> AlwaysOnUsbState {
    let swapped = raw.swap_bytes();
    let is_on = (swapped & (1 << 31)) != 0;
    let is_always = (swapped & (1 << 23)) != 0;
    if is_on && is_always {
        AlwaysOnUsbState::OnAlways
    } else if is_on {
        AlwaysOnUsbState::OnWhenSleeping
    } else {
        AlwaysOnUsbState::Off
    }
}

pub fn encode_always_on_usb(state: AlwaysOnUsbState) -> [u32; 2] {
    match state {
        AlwaysOnUsbState::Off => [0x0B, 0x12],
        AlwaysOnUsbState::OnWhenSleeping => [0x0A, 0x12],
        AlwaysOnUsbState::OnAlways => [0x0A, 0x13],
    }
}

pub fn decode_battery_charge_mode(raw: u32) -> BatteryChargeMode {
    if (raw & 0x20) != 0 {
        BatteryChargeMode::Conservation
    } else if (raw & 0x04) != 0 {
        BatteryChargeMode::RapidCharge
    } else {
        BatteryChargeMode::Normal
    }
}

pub fn encode_battery_charge_mode(state: BatteryChargeMode) -> [u32; 2] {
    match state {
        BatteryChargeMode::Conservation => [0x08, 0x03],
        BatteryChargeMode::Normal => [0x05, 0x08],
        BatteryChargeMode::RapidCharge => [0x05, 0x07],
    }
}

pub fn decode_fn_lock(raw: u32, inverted: bool) -> BinaryState {
    let bit_on = (raw & (1 << 10)) != 0;
    let effective = if inverted { !bit_on } else { bit_on };
    if effective {
        BinaryState::On
    } else {
        BinaryState::Off
    }
}

pub fn encode_fn_lock(state: BinaryState, inverted: bool) -> u32 {
    let effective_on = (state == BinaryState::On) ^ inverted;
    if effective_on { 0x0E } else { 0x0F }
}

// --- Hardware Feature Operations ---

pub fn get_always_on_usb(drivers: &DriverHub) -> Result<AlwaysOnUsbState, HwError> {
    let raw: u32 = drivers.energy_ioctl(IOCTL_ENERGY_SETTINGS, &0x2u32)?;
    Ok(decode_always_on_usb(raw))
}

pub fn set_always_on_usb(drivers: &DriverHub, state: AlwaysOnUsbState) -> Result<(), HwError> {
    for cmd in encode_always_on_usb(state) {
        let _: u32 = drivers.energy_ioctl(IOCTL_ENERGY_SETTINGS, &cmd)?;
    }
    Ok(())
}

pub fn get_battery_charge_mode(drivers: &DriverHub) -> Result<BatteryChargeMode, HwError> {
    let raw: u32 = drivers.energy_ioctl(IOCTL_ENERGY_BATTERY_CHARGE_MODE, &0xFFu32)?;
    Ok(decode_battery_charge_mode(raw))
}

pub fn set_battery_charge_mode(
    drivers: &DriverHub,
    state: BatteryChargeMode,
) -> Result<(), HwError> {
    for cmd in encode_battery_charge_mode(state) {
        let _: u32 = drivers.energy_ioctl(IOCTL_ENERGY_BATTERY_CHARGE_MODE, &cmd)?;
    }
    Ok(())
}

pub fn get_battery_night_charge(drivers: &DriverHub) -> Result<BinaryState, HwError> {
    let raw: u32 = drivers.energy_ioctl(IOCTL_ENERGY_BATTERY_NIGHT_CHARGE, &0x11u32)?;
    if (raw & 1) == 0 {
        return Err(HwError::Unsupported(
            "battery night charge bit 0 not set".to_string(),
        ));
    }
    Ok(if (raw & (1 << 4)) != 0 {
        BinaryState::On
    } else {
        BinaryState::Off
    })
}

pub fn set_battery_night_charge(drivers: &DriverHub, state: BinaryState) -> Result<(), HwError> {
    let cmd: u32 = match state {
        BinaryState::On => 0x8000_0012,
        BinaryState::Off => 0x0000_0012,
    };
    let _: u32 = drivers.energy_ioctl(IOCTL_ENERGY_BATTERY_NIGHT_CHARGE, &cmd)?;
    Ok(())
}

pub fn get_fn_lock(drivers: &DriverHub, inverted: bool) -> Result<BinaryState, HwError> {
    let raw: u32 = drivers.energy_ioctl(IOCTL_ENERGY_SETTINGS, &0x2u32)?;
    Ok(decode_fn_lock(raw, inverted))
}

pub fn set_fn_lock(drivers: &DriverHub, state: BinaryState, inverted: bool) -> Result<(), HwError> {
    let cmd = encode_fn_lock(state, inverted);
    let _: u32 = drivers.energy_ioctl(IOCTL_ENERGY_SETTINGS, &cmd)?;
    Ok(())
}

pub fn get_one_level_white_kb(drivers: &DriverHub) -> Result<BinaryState, HwError> {
    let raw: u32 = drivers.energy_ioctl(IOCTL_ENERGY_SETTINGS, &0x2u32)?;
    if (raw & 0x10) != 0x10 {
        return Err(HwError::Unsupported(
            "one-level white keyboard backlight not supported".to_string(),
        ));
    }
    Ok(if (raw & 0x20) == 0x20 {
        BinaryState::On
    } else {
        BinaryState::Off
    })
}

pub fn set_one_level_white_kb(drivers: &DriverHub, state: BinaryState) -> Result<(), HwError> {
    let cmd: u32 = match state {
        BinaryState::On => 0x08,
        BinaryState::Off => 0x09,
    };
    let _: u32 = drivers.energy_ioctl(IOCTL_ENERGY_SETTINGS, &cmd)?;
    Ok(())
}

pub fn get_white_kb_backlight(drivers: &DriverHub) -> Result<WhiteKeyboardBacklightState, HwError> {
    if lenovo_wmi::lighting::exists(0, 0, 1) {
        let (_, level) = lenovo_wmi::lighting::get_status(0)?;
        return match level - 1 {
            0 => Ok(WhiteKeyboardBacklightState::Off),
            1 => Ok(WhiteKeyboardBacklightState::Low),
            2 => Ok(WhiteKeyboardBacklightState::High),
            _ => Ok(WhiteKeyboardBacklightState::Off),
        };
    }

    let cap: u32 = drivers.energy_ioctl(IOCTL_ENERGY_KEYBOARD, &0x1u32)?;
    if (cap & 0x1) == 0 {
        return Err(HwError::Unsupported(
            "white keyboard backlight driver capability unavailable".to_string(),
        ));
    }
    let guard = (cap & !0x1) << 3;
    let status: u32 = drivers.energy_ioctl(IOCTL_ENERGY_KEYBOARD, &(guard | 0x2))?;
    if (status & 0x1) == 0 {
        return Err(HwError::Unsupported(
            "white keyboard status invalid".to_string(),
        ));
    }
    let level = (status & 0xF) >> 1;
    match level {
        0 => Ok(WhiteKeyboardBacklightState::Off),
        1 => Ok(WhiteKeyboardBacklightState::Low),
        2 => Ok(WhiteKeyboardBacklightState::High),
        3 => Ok(WhiteKeyboardBacklightState::Auto),
        _ => Ok(WhiteKeyboardBacklightState::Off),
    }
}

pub fn set_white_kb_backlight(
    drivers: &DriverHub,
    state: WhiteKeyboardBacklightState,
) -> Result<(), HwError> {
    if lenovo_wmi::lighting::exists(0, 0, 1) {
        let level = match state {
            WhiteKeyboardBacklightState::Off => 1,
            WhiteKeyboardBacklightState::Low => 2,
            WhiteKeyboardBacklightState::High => 3,
            WhiteKeyboardBacklightState::Auto => {
                return Err(HwError::Unsupported(
                    "Auto state not supported via WMI LenovoLighting".to_string(),
                ));
            }
        };
        return lenovo_wmi::lighting::set_status(0, 0, level);
    }

    let cap: u32 = drivers.energy_ioctl(IOCTL_ENERGY_KEYBOARD, &0x1u32)?;
    if (cap & 0x1) == 0 {
        return Err(HwError::Unsupported(
            "white keyboard backlight driver capability unavailable".to_string(),
        ));
    }
    let guard = (cap & !0x1) << 3;
    let level: u32 = match state {
        WhiteKeyboardBacklightState::Off => 0,
        WhiteKeyboardBacklightState::Low => 1,
        WhiteKeyboardBacklightState::High => 2,
        WhiteKeyboardBacklightState::Auto => 3,
    };
    let cmd = guard | (level << 16) | 0x3;
    let _: u32 = drivers.energy_ioctl(IOCTL_ENERGY_KEYBOARD, &cmd)?;
    Ok(())
}

pub fn get_power_mode() -> Result<PowerModeState, HwError> {
    let wire = lenovo_wmi::gamezone::get_smart_fan_mode()?;
    power_mode_from_wire(wire)
        .ok_or_else(|| HwError::Unsupported(format!("unknown SmartFanMode wire value {wire}")))
}

pub fn set_power_mode(target: PowerModeState, bios: Option<&BiosVersion>) -> Result<(), HwError> {
    let current = get_power_mode().ok();

    // BIOS workarounds matching PowerModeFeature.cs (`J2CN*` Quiet->Perf, `K1CN*` GodMode->Other)
    if let (Some(curr), Some(b)) = (current, bios) {
        if b.is_at_least("J2CN", 0)
            && curr == PowerModeState::Quiet
            && target == PowerModeState::Performance
        {
            lenovo_wmi::gamezone::set_smart_fan_mode(power_mode_wire_value(
                PowerModeState::Balance,
            ))?;
            std::thread::sleep(std::time::Duration::from_millis(500));
        } else if b.is_at_least("K1CN", 0)
            && curr == PowerModeState::GodMode
            && target != PowerModeState::GodMode
        {
            // Match C# PowerModeFeature.cs:91-92: GodMode -> Quiet routes via Performance.
            let mid = if target == PowerModeState::Quiet {
                PowerModeState::Performance
            } else {
                PowerModeState::Quiet
            };
            lenovo_wmi::gamezone::set_smart_fan_mode(power_mode_wire_value(mid))?;
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    }

    lenovo_wmi::gamezone::set_smart_fan_mode(power_mode_wire_value(target))
}

pub fn get_flip_to_start(mi: &MachineInformation) -> Result<BinaryState, HwError> {
    if mi.has_capability(CapabilityId::FlipToStart) {
        let v = lenovo_wmi::other_method::get_feature_value(CapabilityId::FlipToStart)?;
        return Ok(if v != 0 {
            BinaryState::On
        } else {
            BinaryState::Off
        });
    }
    Err(HwError::Unsupported(
        "FlipToStart capability unavailable".to_string(),
    ))
}

pub fn set_flip_to_start(mi: &MachineInformation, state: BinaryState) -> Result<(), HwError> {
    if mi.has_capability(CapabilityId::FlipToStart) {
        return lenovo_wmi::other_method::set_feature_value(
            CapabilityId::FlipToStart,
            i32::from(state == BinaryState::On),
        );
    }
    Err(HwError::Unsupported(
        "FlipToStart capability unavailable".to_string(),
    ))
}

pub fn get_overdrive(mi: &MachineInformation) -> Result<BinaryState, HwError> {
    if mi.has_capability(CapabilityId::OverDrive) {
        let v = lenovo_wmi::other_method::get_feature_value(CapabilityId::OverDrive)?;
        return Ok(if v != 0 {
            BinaryState::On
        } else {
            BinaryState::Off
        });
    }
    if lenovo_wmi::gamezone::is_support_od().unwrap_or(0) > 0 {
        let v = lenovo_wmi::gamezone::get_od_status()?;
        return Ok(if v != 0 {
            BinaryState::On
        } else {
            BinaryState::Off
        });
    }
    Err(HwError::Unsupported(
        "OverDrive is not supported".to_string(),
    ))
}

pub fn set_overdrive(mi: &MachineInformation, state: BinaryState) -> Result<(), HwError> {
    let val = i32::from(state == BinaryState::On);
    if mi.has_capability(CapabilityId::OverDrive) {
        return lenovo_wmi::other_method::set_feature_value(CapabilityId::OverDrive, val);
    }
    if lenovo_wmi::gamezone::is_support_od().unwrap_or(0) > 0 {
        return lenovo_wmi::gamezone::set_od_status(val);
    }
    Err(HwError::Unsupported(
        "OverDrive is not supported".to_string(),
    ))
}

pub fn get_touchpad_lock() -> Result<BinaryState, HwError> {
    if lenovo_wmi::gamezone::is_support_disable_tp().unwrap_or(0) > 0 {
        let v = lenovo_wmi::gamezone::get_tp_status()?;
        return Ok(if v != 0 {
            BinaryState::On
        } else {
            BinaryState::Off
        });
    }
    Err(HwError::Unsupported(
        "TouchpadLock is not supported".to_string(),
    ))
}

pub fn set_touchpad_lock(state: BinaryState) -> Result<(), HwError> {
    if lenovo_wmi::gamezone::is_support_disable_tp().unwrap_or(0) > 0 {
        return lenovo_wmi::gamezone::set_tp_status(i32::from(state == BinaryState::On));
    }
    Err(HwError::Unsupported(
        "TouchpadLock is not supported".to_string(),
    ))
}

pub fn get_win_key() -> Result<BinaryState, HwError> {
    if lenovo_wmi::gamezone::is_support_disable_win_key().unwrap_or(0) > 0 {
        let v = lenovo_wmi::gamezone::get_win_key_status()?;
        return Ok(if v != 0 {
            BinaryState::On
        } else {
            BinaryState::Off
        });
    }
    Err(HwError::Unsupported(
        "WinKey lock is not supported".to_string(),
    ))
}

pub fn set_win_key(state: BinaryState) -> Result<(), HwError> {
    if lenovo_wmi::gamezone::is_support_disable_win_key().unwrap_or(0) > 0 {
        return lenovo_wmi::gamezone::set_win_key_status(i32::from(state == BinaryState::On));
    }
    Err(HwError::Unsupported(
        "WinKey lock is not supported".to_string(),
    ))
}

pub fn get_hybrid_mode(mi: &MachineInformation) -> Result<HybridModeState, HwError> {
    let has_cap_igpu = mi.has_capability(CapabilityId::IgpuMode);
    if !mi.supports_gsync && !mi.supports_igpu_mode && !has_cap_igpu {
        return Err(HwError::Unsupported(
            "HybridMode is not supported".to_string(),
        ));
    }
    let gsync_on = mi.supports_gsync && lenovo_wmi::gamezone::get_gsync_status().unwrap_or(0) != 0;
    if gsync_on {
        return Ok(HybridModeState::Off);
    }
    if mi.supports_igpu_mode {
        let igpu = lenovo_wmi::gamezone::get_igpu_mode_status().unwrap_or(0);
        return Ok(match igpu {
            1 => HybridModeState::OnIGPUOnly,
            2 => HybridModeState::OnAuto,
            _ => HybridModeState::On,
        });
    }
    if has_cap_igpu {
        let igpu = lenovo_wmi::other_method::get_feature_value(CapabilityId::IgpuMode).unwrap_or(0);
        return Ok(match igpu {
            1 => HybridModeState::OnIGPUOnly,
            2 => HybridModeState::OnAuto,
            _ => HybridModeState::On,
        });
    }
    Ok(HybridModeState::On)
}

pub fn set_hybrid_mode(mi: &MachineInformation, state: HybridModeState) -> Result<(), HwError> {
    let has_cap_igpu = mi.has_capability(CapabilityId::IgpuMode);
    if !mi.supports_gsync && !mi.supports_igpu_mode && !has_cap_igpu {
        return Err(HwError::Unsupported(
            "HybridMode is not supported".to_string(),
        ));
    }
    let (gsync, igpu) = match state {
        HybridModeState::On => (0, 0),
        HybridModeState::OnIGPUOnly => (0, 1),
        HybridModeState::OnAuto => (0, 2),
        HybridModeState::Off => (1, 0),
        HybridModeState::Uma => {
            return Err(HwError::Unsupported(
                "UMA BIOS hybrid switching requires Lenovo_SetBiosSetting".to_string(),
            ));
        }
    };
    if mi.supports_gsync {
        let current_gsync = lenovo_wmi::gamezone::get_gsync_status().unwrap_or(-1);
        if current_gsync != gsync {
            lenovo_wmi::gamezone::set_gsync_status(gsync)?;
        }
    }
    if mi.supports_igpu_mode {
        lenovo_wmi::gamezone::set_igpu_mode_status(igpu)?;
    } else if has_cap_igpu {
        lenovo_wmi::other_method::set_feature_value(CapabilityId::IgpuMode, igpu)?;
    }
    // Notify ACPI/firmware of dGPU presence when entering/leaving iGPU-Only mode.
    let dgpu_active = i32::from(state != HybridModeState::OnIGPUOnly);
    let _ = lenovo_wmi::gamezone::notify_dgpu_status(dgpu_active);
    let _ = lenovo_wmi::other_method::set_dgpu_device_status(dgpu_active);
    Ok(())
}

pub fn get_instant_boot(mi: &MachineInformation) -> Result<InstantBootState, HwError> {
    if mi.has_capability(CapabilityId::InstantBootAc)
        || mi.has_capability(CapabilityId::InstantBootUsbPowerDelivery)
    {
        let ac = lenovo_wmi::other_method::get_feature_value(CapabilityId::InstantBootAc)
            .unwrap_or(0)
            != 0;
        let usb =
            lenovo_wmi::other_method::get_feature_value(CapabilityId::InstantBootUsbPowerDelivery)
                .unwrap_or(0)
                != 0;
        return Ok(match (ac, usb) {
            (false, false) => InstantBootState::Off,
            (true, false) => InstantBootState::AcAdapter,
            (false, true) => InstantBootState::UsbPowerDelivery,
            (true, true) => InstantBootState::AcAdapterAndUsbPowerDelivery,
        });
    }
    Err(HwError::Unsupported(
        "InstantBoot is not supported".to_string(),
    ))
}

pub fn set_instant_boot(mi: &MachineInformation, state: InstantBootState) -> Result<(), HwError> {
    let (ac, usb) = match state {
        InstantBootState::Off => (0, 0),
        InstantBootState::AcAdapter => (1, 0),
        InstantBootState::UsbPowerDelivery => (0, 1),
        InstantBootState::AcAdapterAndUsbPowerDelivery => (1, 1),
    };
    if mi.has_capability(CapabilityId::InstantBootAc) {
        lenovo_wmi::other_method::set_feature_value(CapabilityId::InstantBootAc, ac)?;
    }
    if mi.has_capability(CapabilityId::InstantBootUsbPowerDelivery) {
        lenovo_wmi::other_method::set_feature_value(
            CapabilityId::InstantBootUsbPowerDelivery,
            usb,
        )?;
    }
    Ok(())
}

pub fn get_panel_logo_backlight() -> Result<BinaryState, HwError> {
    if !lenovo_wmi::lighting::exists(3, 1, 0) {
        return Err(HwError::Unsupported(
            "PanelLogoBacklight WMI lighting not available".to_string(),
        ));
    }
    let (state, _) = lenovo_wmi::lighting::get_status(3)?;
    Ok(if state != 0 {
        BinaryState::On
    } else {
        BinaryState::Off
    })
}

pub fn set_panel_logo_backlight(state: BinaryState) -> Result<(), HwError> {
    if !lenovo_wmi::lighting::exists(3, 1, 0) {
        return Err(HwError::Unsupported(
            "PanelLogoBacklight WMI lighting not available".to_string(),
        ));
    }
    lenovo_wmi::lighting::set_status(3, i32::from(state == BinaryState::On), 0)
}

pub fn get_ports_backlight() -> Result<BinaryState, HwError> {
    if !lenovo_wmi::lighting::exists(5, 1, 0) {
        return Err(HwError::Unsupported(
            "PortsBacklight WMI lighting not available".to_string(),
        ));
    }
    let (state, _) = lenovo_wmi::lighting::get_status(5)?;
    Ok(if state != 0 {
        BinaryState::On
    } else {
        BinaryState::Off
    })
}

pub fn set_ports_backlight(state: BinaryState) -> Result<(), HwError> {
    if !lenovo_wmi::lighting::exists(5, 1, 0) {
        return Err(HwError::Unsupported(
            "PortsBacklight WMI lighting not available".to_string(),
        ));
    }
    lenovo_wmi::lighting::set_status(5, i32::from(state == BinaryState::On), 0)
}

pub fn get_power_button_led_brightness() -> Result<i32, HwError> {
    if !lenovo_wmi::lighting::exists(4, 1, 1) {
        return Err(HwError::Unsupported(
            "PowerButtonLed brightness not supported".to_string(),
        ));
    }
    let (_, brightness) = lenovo_wmi::lighting::get_status(4)?;
    Ok(brightness)
}

pub fn set_power_button_led_brightness(level: i32) -> Result<(), HwError> {
    if !(1..=4).contains(&level) {
        return Err(HwError::InvalidInput(format!(
            "PowerButtonLed brightness {level} out of range 1..=4"
        )));
    }
    let (state_type, _) = lenovo_wmi::lighting::get_status(4)?;
    lenovo_wmi::lighting::set_status(4, state_type, level)
}

// --- Display & Audio thin wrappers ---

pub fn get_hdr() -> Result<BinaryState, HwError> {
    let disp = display::get_internal_display()?;
    let st = display::get_advanced_color_status(&disp)?;
    if !st.hdr_supported {
        return Err(HwError::Unsupported(
            "HDR not supported on internal display".to_string(),
        ));
    }
    Ok(if st.hdr_enabled {
        BinaryState::On
    } else {
        BinaryState::Off
    })
}

pub fn set_hdr(state: BinaryState) -> Result<(), HwError> {
    let disp = display::get_internal_display()?;
    display::set_hdr_enabled(&disp, state == BinaryState::On)
}

pub fn get_resolution() -> Result<DisplayResolution, HwError> {
    let disp = display::get_internal_display()?;
    Ok(DisplayResolution {
        width: disp.width,
        height: disp.height,
    })
}

pub fn set_resolution(res: DisplayResolution) -> Result<(), HwError> {
    let disp = display::get_internal_display()?;
    display::set_resolution(&disp, res)
}

pub fn get_refresh_rate() -> Result<u32, HwError> {
    let disp = display::get_internal_display()?;
    Ok(disp.refresh_rate_hz)
}

pub fn set_refresh_rate(hz: u32) -> Result<(), HwError> {
    let disp = display::get_internal_display()?;
    display::set_refresh_rate(&disp, hz)
}

pub fn get_microphone() -> Result<BinaryState, HwError> {
    let muted = audio::is_microphone_muted()?;
    Ok(if muted {
        BinaryState::Off
    } else {
        BinaryState::On
    })
}

pub fn set_microphone(state: BinaryState) -> Result<(), HwError> {
    audio::set_microphone_muted(state == BinaryState::Off)
}

pub fn get_speaker_unmuted() -> Result<bool, HwError> {
    Ok(!audio::is_speaker_muted()?)
}

pub fn set_speaker_unmuted(unmuted: bool) -> Result<(), HwError> {
    audio::set_speaker_muted(!unmuted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn energy_drv_bit_codecs_match_csharp_exact_masks() {
        // AlwaysOnUSB: swapped bytes -> bit 31 = on (0x00000080 raw), bit 23 = always (0x00008000 raw)
        assert_eq!(decode_always_on_usb(0x0000_0000), AlwaysOnUsbState::Off);
        assert_eq!(
            decode_always_on_usb(0x0000_0080),
            AlwaysOnUsbState::OnWhenSleeping
        );
        assert_eq!(
            decode_always_on_usb(0x0000_8080),
            AlwaysOnUsbState::OnAlways
        );
        assert_eq!(encode_always_on_usb(AlwaysOnUsbState::Off), [0x0B, 0x12]);
        assert_eq!(
            encode_always_on_usb(AlwaysOnUsbState::OnWhenSleeping),
            [0x0A, 0x12]
        );
        assert_eq!(
            encode_always_on_usb(AlwaysOnUsbState::OnAlways),
            [0x0A, 0x13]
        );

        // Battery charge mode
        assert_eq!(
            decode_battery_charge_mode(0x20),
            BatteryChargeMode::Conservation
        );
        assert_eq!(
            decode_battery_charge_mode(0x04),
            BatteryChargeMode::RapidCharge
        );
        assert_eq!(decode_battery_charge_mode(0x00), BatteryChargeMode::Normal);
        assert_eq!(
            encode_battery_charge_mode(BatteryChargeMode::Conservation),
            [0x08, 0x03]
        );
        assert_eq!(
            encode_battery_charge_mode(BatteryChargeMode::Normal),
            [0x05, 0x08]
        );
        assert_eq!(
            encode_battery_charge_mode(BatteryChargeMode::RapidCharge),
            [0x05, 0x07]
        );

        // FnLock direct (LOQ) vs inverted (IdeaPad/ThinkBook)
        assert_eq!(decode_fn_lock(1 << 10, false), BinaryState::On);
        assert_eq!(decode_fn_lock(1 << 10, true), BinaryState::Off);
        assert_eq!(encode_fn_lock(BinaryState::On, false), 0x0E);
        assert_eq!(encode_fn_lock(BinaryState::On, true), 0x0F);
    }
}
