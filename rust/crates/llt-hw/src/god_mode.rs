use llt_core::settings::schemas::GodModePreset;
use llt_core::settings::types::{FanTable, PowerModeState};

use crate::HwError;
use crate::compatibility::{GodModePlatform, MachineInformation};
use crate::lenovo_wmi::{self, CapabilityId};

/// Mask clearing byte 1 (mode nibble) before `LENOVO_OTHER_METHOD.Get/SetFeatureValue`.
pub const CAPABILITY_ID_MASK: u32 = 0xFFFF_00FF;

pub const DEFAULT_FAN_SPEEDS: [u16; 10] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
pub const MIN_FAN_SPEEDS_LEGION: [u16; 10] = [1, 1, 1, 1, 1, 1, 1, 1, 3, 5];
pub const MIN_FAN_SPEEDS_LEGACY: [u16; 10] = [0, 0, 0, 0, 0, 0, 0, 1, 3, 5];

pub fn adjust_capability_id_for_mode(cap_id: u32, mode: PowerModeState) -> u32 {
    let wire_mode = power_mode_wire_value(mode) as u32;
    (cap_id & CAPABILITY_ID_MASK) + (wire_mode << 8)
}

pub fn mask_capability_id(cap_id: u32) -> u32 {
    cap_id & CAPABILITY_ID_MASK
}

pub fn power_mode_wire_value(mode: PowerModeState) -> i32 {
    match mode {
        PowerModeState::Quiet => 1,
        PowerModeState::Balance => 2,
        PowerModeState::Performance => 3,
        PowerModeState::Extreme => 224,
        PowerModeState::GodMode => 255,
    }
}

pub fn power_mode_from_wire(wire: i32) -> Option<PowerModeState> {
    match wire {
        1 => Some(PowerModeState::Quiet),
        2 => Some(PowerModeState::Balance),
        3 => Some(PowerModeState::Performance),
        224 => Some(PowerModeState::Extreme),
        255 => Some(PowerModeState::GodMode),
        _ => None,
    }
}

pub fn fan_table_from_speeds(speeds: [u16; 10]) -> FanTable {
    FanTable {
        fstm: 1,
        fsid: 0,
        fstl: 10,
        fss0: speeds[0],
        fss1: speeds[1],
        fss2: speeds[2],
        fss3: speeds[3],
        fss4: speeds[4],
        fss5: speeds[5],
        fss6: speeds[6],
        fss7: speeds[7],
        fss8: speeds[8],
        fss9: speeds[9],
    }
}

pub fn fan_table_speeds(table: &FanTable) -> [u16; 10] {
    [
        table.fss0, table.fss1, table.fss2, table.fss3, table.fss4, table.fss5, table.fss6,
        table.fss7, table.fss8, table.fss9,
    ]
}

/// Exact 64-byte little-endian binary wire layout of `FanTable.GetBytes()` (`Structs.cs:234-321`).
pub fn fan_table_to_bytes(table: &FanTable) -> [u8; 64] {
    let mut buf = [0u8; 64];
    buf[0] = table.fstm;
    buf[1] = table.fsid;
    buf[2..6].copy_from_slice(&table.fstl.to_le_bytes());
    let speeds = fan_table_speeds(table);
    for (i, spd) in speeds.iter().enumerate() {
        let off = 6 + i * 2;
        buf[off..off + 2].copy_from_slice(&spd.to_le_bytes());
    }
    buf
}

pub fn is_valid_fan_table(table: &FanTable, platform: GodModePlatform) -> bool {
    let min = match platform {
        GodModePlatform::LegacyLegion => MIN_FAN_SPEEDS_LEGACY,
        GodModePlatform::Legion | GodModePlatform::NonGaming => MIN_FAN_SPEEDS_LEGION,
    };
    let speeds = fan_table_speeds(table);
    speeds
        .iter()
        .zip(min.iter())
        .all(|(&val, &lo)| val >= lo && val <= 10)
}

pub fn sanitized_fan_table(table: &FanTable, platform: GodModePlatform) -> FanTable {
    if is_valid_fan_table(table, platform) {
        table.clone()
    } else {
        fan_table_from_speeds(DEFAULT_FAN_SPEEDS)
    }
}

/// Applies a GodMode preset on `GodModePlatform::Legion` (LOQ / Legion Gen 7..10)
/// following the exact capability application order verified in `GodModeController.cs`.
pub fn apply_legion_preset(mi: &MachineInformation, preset: &GodModePreset) -> Result<(), HwError> {
    let platform = mi.god_mode_platform.ok_or_else(|| {
        HwError::Unsupported("GodMode is not supported on this machine".to_string())
    })?;

    let is_non_gaming = platform == GodModePlatform::NonGaming;

    // 1. CPU power & thermal limits (strict)
    let cpu_caps: &[(CapabilityId, Option<i32>)] = &[
        (
            CapabilityId::CpuLongTermPowerLimit,
            preset.cpu_long_term_power_limit.as_ref().map(|s| s.value),
        ),
        (
            CapabilityId::CpuShortTermPowerLimit,
            preset.cpu_short_term_power_limit.as_ref().map(|s| s.value),
        ),
        (
            CapabilityId::CpuPeakPowerLimit,
            preset.cpu_peak_power_limit.as_ref().map(|s| s.value),
        ),
        (
            CapabilityId::CpuCrossLoadingPowerLimit,
            preset
                .cpu_cross_loading_power_limit
                .as_ref()
                .map(|s| s.value),
        ),
        (
            CapabilityId::CpuPl2Tau,
            preset.cpu_pl2_tau.as_ref().map(|s| s.value),
        ),
        (
            CapabilityId::ApuSpptPowerLimit,
            preset.apu_sppt_power_limit.as_ref().map(|s| s.value),
        ),
        (
            CapabilityId::CpuTemperatureLimit,
            preset.cpu_temperature_limit.as_ref().map(|s| s.value),
        ),
    ];

    for &(cap, maybe_val) in cpu_caps {
        if let Some(val) = maybe_val {
            let masked = mask_capability_id(cap as u32) as i32;
            lenovo_wmi::other_method::set_feature_value_raw(masked, val)?;
        }
    }

    // 2. GPU limits (fail-allowed when dGPU is asleep/unavailable)
    let gpu_caps: &[(CapabilityId, Option<i32>, bool)] = &[
        (
            CapabilityId::GpuPowerBoost,
            preset.gpu_power_boost.as_ref().map(|s| s.value),
            false,
        ),
        (
            CapabilityId::GpuConfigurableTgp,
            preset.gpu_configurable_tgp.as_ref().map(|s| s.value),
            is_non_gaming,
        ),
        (
            CapabilityId::GpuTemperatureLimit,
            preset.gpu_temperature_limit.as_ref().map(|s| s.value),
            false,
        ),
        (
            CapabilityId::GpuTotalProcessingPowerTargetOnAcOffsetFromBaseline,
            preset
                .gpu_total_processing_power_target_on_ac_offset_from_baseline
                .as_ref()
                .map(|s| s.value)
                .filter(|&v| v <= 255),
            false,
        ),
        (
            CapabilityId::GpuToCpuDynamicBoost,
            preset.gpu_to_cpu_dynamic_boost.as_ref().map(|s| s.value),
            false,
        ),
    ];

    for &(cap, maybe_val, sub_55) in gpu_caps {
        if let Some(val) = maybe_val {
            let wire_val = if sub_55 { val.saturating_sub(55) } else { val };
            let masked = mask_capability_id(cap as u32) as i32;
            if let Err(e) = lenovo_wmi::other_method::set_feature_value_raw(masked, wire_val) {
                tracing::debug!("GPU GodMode cap {:?} skipped (fail-allowed): {e}", cap);
            }
        }
    }

    // 3. Fan table / Full Speed (skipped for NonGaming)
    if !is_non_gaming && let Some(ref raw_table) = preset.fan_table {
        if preset.fan_full_speed == Some(true) {
            let _ = lenovo_wmi::other_method::set_feature_value(CapabilityId::FanFullSpeed, 1);
        } else {
            let _ = lenovo_wmi::other_method::set_feature_value(CapabilityId::FanFullSpeed, 0);
            std::thread::sleep(std::time::Duration::from_millis(10));
            let valid = sanitized_fan_table(raw_table, platform);
            let bytes = fan_table_to_bytes(&valid);
            lenovo_wmi::fan::set_table(&bytes)?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fan_table_binary_layout_matches_64_byte_csharp_spec() {
        let table = fan_table_from_speeds([1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
        let bytes = fan_table_to_bytes(&table);
        assert_eq!(bytes.len(), 64);
        assert_eq!(bytes[0], 1); // FSTM
        assert_eq!(bytes[1], 0); // FSID
        assert_eq!(&bytes[2..6], &[10, 0, 0, 0]); // FSTL = 10 LE
        assert_eq!(&bytes[6..8], &[1, 0]); // FSS0 = 1 LE
        assert_eq!(&bytes[24..26], &[10, 0]); // FSS9 = 10 LE
        assert!(bytes[26..64].iter().all(|&b| b == 0));
    }

    #[test]
    fn fan_table_validation_and_capability_mask_match_csharp() {
        let valid = fan_table_from_speeds(DEFAULT_FAN_SPEEDS);
        assert!(is_valid_fan_table(&valid, GodModePlatform::Legion));

        let invalid_low = fan_table_from_speeds([0, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
        assert!(!is_valid_fan_table(&invalid_low, GodModePlatform::Legion));
        assert!(is_valid_fan_table(
            &invalid_low,
            GodModePlatform::LegacyLegion
        ));

        assert_eq!(
            mask_capability_id(CapabilityId::CpuLongTermPowerLimit as u32),
            0x0102_0000
        );
        assert_eq!(
            adjust_capability_id_for_mode(
                CapabilityId::CpuLongTermPowerLimit as u32,
                PowerModeState::Performance
            ),
            0x0102_0300
        );
        assert_eq!(
            adjust_capability_id_for_mode(
                CapabilityId::CpuLongTermPowerLimit as u32,
                PowerModeState::GodMode
            ),
            0x0102_FF00
        );
    }
}
