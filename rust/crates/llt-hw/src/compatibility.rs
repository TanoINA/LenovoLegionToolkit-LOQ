use std::collections::BTreeSet;
use std::ffi::c_void;
use std::mem::size_of;

use llt_core::settings::types::PowerModeState;
use serde::{Deserialize, Serialize};
use windows::Win32::System::Power::{
    CallNtPowerInformation, SYSTEM_POWER_CAPABILITIES, SystemPowerCapabilities,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ, RegCloseKey, RegGetValueW, RegOpenKeyExW,
};
use windows::core::PCWSTR;

use crate::HwError;
use crate::drivers::DriverHub;
use crate::lenovo_wmi::{self, CapabilityId};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LegionSeries {
    Legion5,
    LegionSlim5,
    LegionPro5,
    Legion7,
    LegionPro7,
    Legion9,
    LegionGo,
    Loq,
    LegionLegacy,
    IdeaPadGaming,
    IdeaPad,
    Yoga,
    LenovoSlim,
    ThinkBook,
    Motorola,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GodModePlatform {
    LegacyLegion,
    Legion,
    NonGaming,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BiosVersion {
    pub prefix: String,
    pub version: Option<i32>,
}

impl BiosVersion {
    pub fn parse(raw: &str) -> Option<Self> {
        let upper = raw.trim().to_ascii_uppercase();
        if upper.len() < 4 {
            return None;
        }
        let prefix: String = upper.chars().take(4).collect();
        if !prefix.chars().all(|c| c.is_ascii_alphanumeric()) {
            return None;
        }
        let rest = &upper[4..];
        let mut digits = String::new();
        for ch in rest.chars() {
            if ch.is_ascii_digit() {
                digits.push(ch);
            } else if digits.len() >= 2 {
                break;
            } else {
                digits.clear();
            }
        }
        let version = if digits.len() >= 2 {
            digits.parse::<i32>().ok()
        } else {
            None
        };
        Some(Self { prefix, version })
    }

    pub fn is_lower_than(&self, prefix: &str, version: i32) -> bool {
        self.prefix.eq_ignore_ascii_case(prefix) && self.version.is_some_and(|v| v < version)
    }

    pub fn is_at_least(&self, prefix: &str, version: i32) -> bool {
        self.prefix.eq_ignore_ascii_case(prefix) && self.version.is_some_and(|v| v >= version)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineInformation {
    pub generation: i32,
    pub series: LegionSeries,
    pub vendor: String,
    pub machine_type: String,
    pub model: String,
    pub serial_number: String,
    pub bios_version_raw: Option<String>,
    pub bios_version: Option<BiosVersion>,
    pub supported_power_modes: Vec<PowerModeState>,
    pub smart_fan_version: i32,
    pub legion_zone_version: i32,
    pub capabilities: BTreeSet<u64>,
    pub god_mode_platform: Option<GodModePlatform>,
    pub supports_extreme_mode: bool,
    pub supports_gsync: bool,
    pub supports_igpu_mode: bool,
    pub supports_ai_mode: bool,
    pub supports_its_mode: bool,
    pub supports_always_on_ac: bool,
    pub is_amd_device: bool,
    pub is_chinese_model: bool,
    pub is_compatible: bool,
}

impl MachineInformation {
    pub fn has_capability(&self, id: CapabilityId) -> bool {
        self.capabilities.contains(&(id as u64))
    }

    pub fn is_legion_family(&self) -> bool {
        matches!(
            self.series,
            LegionSeries::Legion5
                | LegionSeries::LegionPro5
                | LegionSeries::LenovoSlim
                | LegionSeries::LegionSlim5
                | LegionSeries::Legion7
                | LegionSeries::LegionPro7
                | LegionSeries::Legion9
                | LegionSeries::LegionGo
                | LegionSeries::Loq
                | LegionSeries::LegionLegacy
                | LegionSeries::IdeaPadGaming
        )
    }

    pub fn has_fn_lock_inverted_bit(&self) -> bool {
        !matches!(
            self.series,
            LegionSeries::Legion5
                | LegionSeries::LegionSlim5
                | LegionSeries::LegionPro5
                | LegionSeries::Legion7
                | LegionSeries::LegionPro7
                | LegionSeries::Legion9
                | LegionSeries::LegionGo
                | LegionSeries::LegionLegacy
                | LegionSeries::Loq
        )
    }
}

pub fn probe_machine_information(drivers: &DriverHub) -> Result<MachineInformation, HwError> {
    let product = lenovo_wmi::win32::read_computer_system_product()?;
    let bios_raw = read_bios_version_from_registry();
    let bios_version = bios_raw.as_deref().and_then(BiosVersion::parse);

    let series = detect_legion_series(&product.model, &product.machine_type);
    let generation = detect_generation(&product.model);
    let is_amd_device = detect_is_amd(&product.model);
    let is_chinese_model = detect_is_chinese_model(&product.model);
    let supports_its_mode = detect_supports_its_mode(&product.model);

    let has_gamezone = lenovo_wmi::gamezone::exists();
    let has_ibm_pm = drivers.with_ibm_pm(|_| Ok(())).is_ok();
    let is_compatible = has_gamezone
        || (is_allowed_vendor(&product.vendor) && is_allowed_model(&product.model))
        || has_ibm_pm;

    let capabilities = read_capabilities_set();
    let supported_power_modes = read_supported_power_modes();
    let smart_fan_version = lenovo_wmi::gamezone::is_support_smart_fan().unwrap_or(-1);
    let legion_zone_version =
        lenovo_wmi::other_method::get_feature_value(CapabilityId::LegionZoneSupportVersion)
            .or_else(|_| lenovo_wmi::other_method::get_support_legion_zone_version())
            .unwrap_or(-1);

    let supports_gsync = lenovo_wmi::gamezone::is_support_gsync().unwrap_or(0) > 0;
    let supports_igpu_mode = lenovo_wmi::gamezone::is_support_igpu_mode().unwrap_or(0) > 0;
    let supports_ai_mode = lenovo_wmi::gamezone::get_intelligent_sub_mode().is_ok();
    let supports_always_on_ac = query_modern_standby().0;

    let supports_extreme_mode = supported_power_modes.contains(&PowerModeState::Extreme)
        && (matches!(smart_fan_version, 6..=8) || matches!(legion_zone_version, 3..=5));

    let god_mode_platform = resolve_god_mode_platform(
        supports_its_mode,
        &supported_power_modes,
        smart_fan_version,
        legion_zone_version,
        bios_version.as_ref(),
    );

    Ok(MachineInformation {
        generation,
        series,
        vendor: product.vendor,
        machine_type: product.machine_type,
        model: product.model,
        serial_number: product.serial_number,
        bios_version_raw: bios_raw,
        bios_version,
        supported_power_modes,
        smart_fan_version,
        legion_zone_version,
        capabilities,
        god_mode_platform,
        supports_extreme_mode,
        supports_gsync,
        supports_igpu_mode,
        supports_ai_mode,
        supports_its_mode,
        supports_always_on_ac,
        is_amd_device,
        is_chinese_model,
        is_compatible,
    })
}

fn read_capabilities_set() -> BTreeSet<u64> {
    if let Ok(ids) = lenovo_wmi::capability::read_capability_00()
        && !ids.is_empty()
    {
        return ids.into_iter().collect();
    }

    let mut set = BTreeSet::new();
    if let Ok(flags) = lenovo_wmi::other_method::get_legion_device_support_feature() {
        if (flags & (1 << 0)) != 0 {
            set.insert(CapabilityId::IgpuMode as u64);
        }
        if (flags & (1 << 4)) != 0 {
            set.insert(CapabilityId::NvidiaGpuDynamicDisplaySwitching as u64);
        }
        if (flags & (1 << 5)) != 0 {
            set.insert(CapabilityId::InstantBootAc as u64);
        }
        if (flags & (1 << 6)) != 0 {
            set.insert(CapabilityId::InstantBootUsbPowerDelivery as u64);
        }
        if (flags & (1 << 7)) != 0 {
            set.insert(CapabilityId::AmdSmartShiftMode as u64);
        }
        if (flags & (1 << 8)) != 0 {
            set.insert(CapabilityId::AmdSkinTemperatureTracking as u64);
        }
        set.insert(CapabilityId::FlipToStart as u64);
        set.insert(CapabilityId::OverDrive as u64);
    }
    set
}

fn read_supported_power_modes() -> Vec<PowerModeState> {
    if let Ok(mask) = lenovo_wmi::other_method::get_feature_value(CapabilityId::SupportedPowerModes)
    {
        return decode_power_mode_mask(mask, true);
    }
    if let Ok(mask) = lenovo_wmi::other_method::get_support_thermal_mode() {
        return decode_power_mode_mask(mask, false);
    }
    Vec::new()
}

pub fn decode_power_mode_mask(mask: i32, include_extreme: bool) -> Vec<PowerModeState> {
    let mut modes = Vec::new();
    if (mask & (1 << 0)) != 0 {
        modes.push(PowerModeState::Quiet);
    }
    if (mask & (1 << 1)) != 0 {
        modes.push(PowerModeState::Balance);
    }
    if (mask & (1 << 2)) != 0 {
        modes.push(PowerModeState::Performance);
    }
    if include_extreme && (mask & (1 << 4)) != 0 {
        modes.push(PowerModeState::Extreme);
    }
    if (mask & (1 << 16)) != 0 {
        modes.push(PowerModeState::GodMode);
    }
    modes
}

fn resolve_god_mode_platform(
    supports_its: bool,
    supported_modes: &[PowerModeState],
    smart_fan_version: i32,
    legion_zone_version: i32,
    bios: Option<&BiosVersion>,
) -> Option<GodModePlatform> {
    if supports_its {
        return Some(GodModePlatform::NonGaming);
    }
    if !supported_modes.contains(&PowerModeState::GodMode) {
        return None;
    }
    if matches!(smart_fan_version, 4 | 5) || matches!(legion_zone_version, 1 | 2) {
        if let Some(b) = bios {
            let blocked = b.is_lower_than("G9CN", 24)
                || b.is_lower_than("GKCN", 46)
                || b.is_lower_than("H1CN", 39)
                || b.is_lower_than("HACN", 31)
                || b.is_lower_than("HHCN", 20);
            if blocked {
                return None;
            }
        }
        return Some(GodModePlatform::LegacyLegion);
    }
    if matches!(smart_fan_version, 6..=9) || matches!(legion_zone_version, 3..=6) {
        return Some(GodModePlatform::Legion);
    }
    None
}

fn query_modern_standby() -> (bool, bool) {
    let mut caps = SYSTEM_POWER_CAPABILITIES::default();
    // SAFETY: `CallNtPowerInformation` populates caller-owned `SYSTEM_POWER_CAPABILITIES`.
    let status = unsafe {
        CallNtPowerInformation(
            SystemPowerCapabilities,
            None,
            0,
            Some((&mut caps as *mut SYSTEM_POWER_CAPABILITIES).cast::<c_void>()),
            size_of::<SYSTEM_POWER_CAPABILITIES>() as u32,
        )
    };
    if status.0 == 0 {
        (caps.AoAc != 0, caps.AoAcConnectivitySupported != 0)
    } else {
        (false, false)
    }
}

fn read_bios_version_from_registry() -> Option<String> {
    let subkey: Vec<u16> = r"HARDWARE\DESCRIPTION\System\BIOS"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let value_name: Vec<u16> = "BIOSVersion"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    let mut hkey = HKEY::default();
    // SAFETY: Opens read-only HKLM hardware BIOS key.
    if unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
    }
    .is_err()
    {
        return None;
    }

    let mut byte_len: u32 = 0;
    // SAFETY: Queries required buffer size for REG_SZ value.
    let size_res = unsafe {
        RegGetValueW(
            hkey,
            None,
            PCWSTR(value_name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut byte_len),
        )
    };
    let result = if size_res.is_ok() && byte_len >= 2 {
        let mut buf = vec![0u16; (byte_len as usize).div_ceil(2)];
        // SAFETY: Reads UTF-16 string value into `buf`.
        if unsafe {
            RegGetValueW(
                hkey,
                None,
                PCWSTR(value_name.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast::<c_void>()),
                Some(&mut byte_len),
            )
        }
        .is_ok()
        {
            let trimmed: Vec<u16> = buf.into_iter().take_while(|&c| c != 0).collect();
            Some(String::from_utf16_lossy(&trimmed))
        } else {
            None
        }
    } else {
        None
    };

    // SAFETY: Closes opened registry key handle.
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    result
}

pub fn detect_legion_series(model: &str, machine_type: &str) -> LegionSeries {
    let mtm = machine_type.trim().to_ascii_uppercase();
    let prefix = if mtm.len() >= 4 { &mtm[..4] } else { &mtm };
    match prefix {
        "83F0" | "83F1" | "83M0" | "83NX" | "83N2" | "83LY" | "83DG" | "83EW" | "83EG" | "83JJ"
        | "82RC" | "82RB" | "82TB" | "83EF" | "82RE" | "82RD" | "83Q7" | "83Q6" | "83RW"
        | "83VK" => {
            return LegionSeries::Legion5;
        }
        "83DH" | "83EX" | "82Y5" | "82Y9" | "82YA" | "83D6" => return LegionSeries::LegionSlim5,
        "83LT" | "83F3" | "83DF" | "83F2" | "83LU" | "82WM" | "83NN" | "82WK" | "82JQ" => {
            return LegionSeries::LegionPro5;
        }
        "83KY" | "83FD" | "82UH" | "82TD" | "82N6" | "83V9" => return LegionSeries::Legion7,
        "83RU" | "83F5" | "83DE" | "82WR" | "82WQ" | "82WS" => return LegionSeries::LegionPro7,
        "83G0" | "83EY" => return LegionSeries::Legion9,
        "83E1" => return LegionSeries::LegionGo,
        _ => {}
    }

    let upper = model.to_ascii_uppercase();
    if upper.contains("LOQ") {
        LegionSeries::Loq
    } else if upper.contains("IDEAPAD GAMING") {
        LegionSeries::IdeaPadGaming
    } else if upper.contains("IDEAPAD") || upper.contains("XIAOXIN") {
        LegionSeries::IdeaPad
    } else if upper.contains("YOGA") {
        LegionSeries::Yoga
    } else if upper.contains("LENOVO SLIM") {
        LegionSeries::LenovoSlim
    } else if upper.contains("THINKBOOK") {
        LegionSeries::ThinkBook
    } else if upper.contains("LEGION") {
        LegionSeries::LegionLegacy
    } else if upper.contains("MOTOROLA") || upper.contains("MOTOBOOK") {
        LegionSeries::Motorola
    } else {
        LegionSeries::Unknown
    }
}

pub fn detect_generation(model: &str) -> i32 {
    let bytes = model.as_bytes();
    // Pattern 1: 3 ASCII letters immediately followed by 1-2 digits (e.g. "15IRX9" -> 9, "16IAX10" -> 10)
    for i in 0..bytes.len().saturating_sub(3) {
        if bytes[i].is_ascii_alphabetic()
            && bytes[i + 1].is_ascii_alphabetic()
            && bytes[i + 2].is_ascii_alphabetic()
            && bytes[i + 3].is_ascii_digit()
        {
            let start = i + 3;
            let end = if start + 1 < bytes.len() && bytes[start + 1].is_ascii_digit() {
                start + 2
            } else {
                start + 1
            };
            if let Ok(g) = model[start..end].parse::<i32>() {
                return g;
            }
        }
    }
    0
}

fn detect_is_amd(model: &str) -> bool {
    let upper = model.to_ascii_uppercase();
    // Match Lenovo CPU code tokens like "15APH8", "15ARP8", "16ARX8", "R7000"
    for token in upper.split(|c: char| !c.is_ascii_alphanumeric()) {
        if token.starts_with('R')
            && token.len() == 5
            && token[1..].chars().all(|c| c.is_ascii_digit())
        {
            return true;
        }
        let b = token.as_bytes();
        for i in 0..b.len().saturating_sub(2) {
            if (b[i] == b'A' || b[i] == b'I')
                && b[i + 1].is_ascii_alphabetic()
                && b[i + 2].is_ascii_alphabetic()
                && (i == 0 || b[i - 1].is_ascii_digit())
            {
                return b[i] == b'A';
            }
        }
    }
    false
}

fn detect_is_chinese_model(model: &str) -> bool {
    let upper = model.to_ascii_uppercase();
    ["R7000", "R9000", "Y7000", "Y9000"]
        .iter()
        .any(|tag| upper.contains(tag))
}

fn detect_supports_its_mode(model: &str) -> bool {
    let upper = model.to_ascii_uppercase();
    if upper.contains("IDEAPAD GAMING") {
        return false;
    }
    [
        "IDEAPAD",
        "THINKBOOK",
        "LENOVO SLIM",
        "MOTOBOOK",
        "XIAOXIN",
        "YOGA",
    ]
    .iter()
    .any(|tag| upper.contains(tag))
}

fn is_allowed_vendor(vendor: &str) -> bool {
    vendor.eq_ignore_ascii_case("LENOVO") || vendor.eq_ignore_ascii_case("MOTOROLA")
}

fn is_allowed_model(model: &str) -> bool {
    let upper = model.to_ascii_uppercase();
    const PREFIXES: &[&str] = &[
        "8APU1",
        "17ACH",
        "17ARH",
        "17ITH",
        "17IMH",
        "17ITL",
        "16ACH",
        "16ADR",
        "16AFR",
        "16AHP",
        "16APH",
        "16ARH",
        "16ARP",
        "16ARX",
        "16IAH",
        "16IAX",
        "16IMH",
        "16IRH",
        "16IRX",
        "16ITH",
        "18IAX",
        "NX",
        "15ACH",
        "15AHP",
        "15ALC",
        "15IPH",
        "15AKP",
        "15APH",
        "15ARH",
        "15ARP",
        "15ASH",
        "15IAH",
        "15IAX",
        "15IHU",
        "15IMH",
        "15IRH",
        "15IRX",
        "15ITH",
        "14AHP",
        "14APH",
        "14IRP",
        "14AKP",
        "14IRH",
        "14IAP",
        "G5000",
        "R9000",
        "R7000",
        "Y9000",
        "Y7000",
        "17IR",
        "15IR",
        "15IC",
        "15IK",
        "THINKBOOK",
    ];
    PREFIXES.iter().any(|p| upper.contains(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loq_and_legion_detection_matches_csharp() {
        assert_eq!(
            detect_legion_series("LOQ 15IRX9", "83DV"),
            LegionSeries::Loq
        );
        assert_eq!(detect_generation("LOQ 15IRX9"), 9);
        assert!(!detect_is_amd("LOQ 15IRX9"));
        assert!(detect_is_amd("LOQ 15APH8"));
        assert_eq!(detect_generation("LOQ 15APH8"), 8);
        assert_eq!(
            detect_legion_series("Legion Pro 5 16IAX10H", "83F3"),
            LegionSeries::LegionPro5
        );
        assert_eq!(detect_generation("Legion Pro 5 16IAX10H"), 10);

        let bios = BiosVersion::parse("NECN38WW");
        assert_eq!(
            bios,
            Some(BiosVersion {
                prefix: "NECN".to_string(),
                version: Some(38)
            })
        );
    }

    #[test]
    fn power_mode_mask_decodes_all_5_modes() {
        let mask = (1 << 0) | (1 << 1) | (1 << 2) | (1 << 4) | (1 << 16);
        assert_eq!(
            decode_power_mode_mask(mask, true),
            vec![
                PowerModeState::Quiet,
                PowerModeState::Balance,
                PowerModeState::Performance,
                PowerModeState::Extreme,
                PowerModeState::GodMode,
            ]
        );
    }

    #[test]
    fn fn_lock_inverted_bit_matches_csharp_polarity() {
        let mut info = MachineInformation {
            series: LegionSeries::Loq,
            ..Default::default()
        };
        assert!(!info.has_fn_lock_inverted_bit());
        info.series = LegionSeries::Legion5;
        assert!(!info.has_fn_lock_inverted_bit());
        info.series = LegionSeries::LegionPro7;
        assert!(!info.has_fn_lock_inverted_bit());
        info.series = LegionSeries::IdeaPad;
        assert!(info.has_fn_lock_inverted_bit());
        info.series = LegionSeries::ThinkBook;
        assert!(info.has_fn_lock_inverted_bit());
    }
}
