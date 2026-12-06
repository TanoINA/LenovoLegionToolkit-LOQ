//! Pure-Rust port of `LenovoLegionToolkit.Probe` (`Probe.exe`).
//! Scans all 15 Lenovo gaming hardware diagnostic sections (System, GameZone, Capabilities 00/01/Discrete,
//! Power Modes, GPU/Display, Power Limits, Default Power Limits, Fan Table, Sensors, Battery, Lighting,
//! Lenovo/ITE HID Devices, Additional Features, Intelligent Apps, and Spectrum Keyboard).

use std::collections::{BTreeMap, HashSet};
use std::io::{self, IsTerminal, Read};

use clap::Parser;
use llt_hw::drivers::DriverHub;
use llt_hw::lenovo_wmi::{CapabilityId, capability, gamezone, other_method};
use llt_hw::wmi::{self, NS_CIMV2, NS_WMI, WmiValue};
use llt_rgb::hid::{ITE_VENDOR_ID, RGB_4ZONE_REPORT_LEN, SPECTRUM_REPORT_LEN, find_hid_devices};
use llt_sensors::NvApi;

#[derive(Parser, Debug)]
#[command(
    name = "llt-probe",
    version,
    about = "Probe - Lenovo Gaming Hardware Information Gatherer (Pure Rust)"
)]
struct Cli {
    /// Run immediately without waiting for keypress before/after scanning.
    #[arg(long)]
    non_interactive: bool,
}

fn try_print_capability(id: CapabilityId, label: &str, registered: &HashSet<u64>) {
    let raw_id = id as u64;
    let is_reg = registered.contains(&raw_id);
    match other_method::get_feature_value(id) {
        Ok(val) => {
            if is_reg {
                println!("  [OK]   [{id:?}] {label}: {val}");
            } else {
                println!("  [INFO] [{id:?}] {label}: {val} (not registered)");
            }
        }
        Err(_) => {
            println!("  [WARN] [{id:?}] {label}: Not Supported");
        }
    }
}

fn format_mode_name(mode: i32) -> &'static str {
    match mode {
        0 => "Quiet",
        1 => "Balance",
        2 => "Performance",
        3 => "Extreme",
        _ => "Other",
    }
}

fn wait_keypress_if_interactive(non_interactive: bool, prompt: &str) {
    if non_interactive || !io::stdin().is_terminal() {
        return;
    }
    println!("{prompt}");
    let mut buf = [0u8; 1];
    let _ = io::stdin().read(&mut buf);
}

fn main() {
    let cli = Cli::parse();

    println!("============================================================================");
    println!("Probe - Lenovo Gaming Hardware Information Gatherer (Pure Rust)");
    println!("============================================================================");
    println!(
        "This tool scans your system for known Lenovo gaming features (Legion, LOQ, IdeaPad)."
    );
    wait_keypress_if_interactive(cli.non_interactive, "Press Enter to start scanning...");
    println!();

    // Section 1: System Information
    println!(">>> Section 1: System Information");
    println!("----------------------------------------------------------------------------");
    if let Ok(rows) = wmi::query(
        NS_CIMV2,
        "SELECT Manufacturer, Model, SystemType FROM Win32_ComputerSystem",
    ) {
        for r in rows {
            println!(
                "  Manufacturer: {}",
                r.get("Manufacturer")
                    .and_then(WmiValue::as_str)
                    .unwrap_or("-")
            );
            println!(
                "  Model:        {}",
                r.get("Model").and_then(WmiValue::as_str).unwrap_or("-")
            );
            println!(
                "  System Type:  {}",
                r.get("SystemType")
                    .and_then(WmiValue::as_str)
                    .unwrap_or("-")
            );
        }
    }
    if let Ok(rows) = wmi::query(
        NS_CIMV2,
        "SELECT SMBIOSBIOSVersion, ReleaseDate FROM Win32_BIOS",
    ) {
        for r in rows {
            println!(
                "  BIOS Version: {}",
                r.get("SMBIOSBIOSVersion")
                    .and_then(WmiValue::as_str)
                    .unwrap_or("-")
            );
            println!(
                "  BIOS Release: {}",
                r.get("ReleaseDate")
                    .and_then(WmiValue::as_str)
                    .unwrap_or("-")
            );
        }
    }
    let drivers = DriverHub::default();
    if let Ok(mi) = llt_hw::compatibility::probe_machine_information(&drivers) {
        println!(
            "  Detected Series: {:?} (Gen {}, Compatible: {})",
            mi.series, mi.generation, mi.is_compatible
        );
        println!("  SKU / Model:     {} / {}", mi.machine_type, mi.model);
    }
    if let Ok(rows) = wmi::query(
        NS_CIMV2,
        "SELECT Caption, BuildNumber FROM Win32_OperatingSystem",
    ) {
        for r in rows {
            println!(
                "  OS:    {}",
                r.get("Caption").and_then(WmiValue::as_str).unwrap_or("-")
            );
            println!(
                "  Build: {}",
                r.get("BuildNumber")
                    .and_then(WmiValue::as_str)
                    .unwrap_or("-")
            );
        }
    }

    // Section 2: GameZone WMI
    println!();
    println!(">>> Section 2: GameZone WMI");
    println!("----------------------------------------------------------------------------");
    if gamezone::exists() {
        println!("  [OK]   LENOVO_GAMEZONE_DATA: Available");
        println!(
            "  Smart Fan Supported:   {:?}",
            gamezone::is_support_smart_fan().ok()
        );
        println!(
            "  G-Sync Support Value:  {:?}",
            gamezone::is_support_gsync().ok()
        );
        println!(
            "  iGPU Mode Support Val: {:?}",
            gamezone::is_support_igpu_mode().ok()
        );
    } else {
        println!("  [WARN] LENOVO_GAMEZONE_DATA: Not Available");
    }

    // Section 3: Supported Capabilities (00 / 01 / Discrete)
    println!();
    println!(">>> Section 3: Supported Capabilities");
    println!("----------------------------------------------------------------------------");
    let mut supported: HashSet<u64> = HashSet::new();
    match capability::read_capability_00() {
        Ok(ids) if !ids.is_empty() => {
            println!(
                "  [OK]   LENOVO_CAPABILITY_DATA_00: {} capabilities registered",
                ids.len()
            );
            for id in ids {
                supported.insert(id);
                if let Some(known) = CapabilityId::from_u64(id) {
                    println!("    - {known:?}");
                } else {
                    println!("    - 0x{id:08X}");
                }
            }
        }
        _ => println!("  [WARN] LENOVO_CAPABILITY_DATA_00: Not available"),
    }

    match capability::read_capability_01() {
        Ok(ranges) if !ranges.is_empty() => {
            println!();
            println!(
                "  [OK]   LENOVO_CAPABILITY_DATA_01: {} God Mode settings",
                ranges.len()
            );
            for cap in ranges {
                supported.insert(cap.id);
                let name = CapabilityId::from_u64(cap.id)
                    .map(|k| format!("{k:?}"))
                    .unwrap_or_else(|| format!("0x{:08X}", cap.id));
                println!(
                    "    - {name}: [{}-{}] step={} default={}",
                    cap.min_value, cap.max_value, cap.step, cap.default_value
                );
            }
        }
        _ => println!("  [WARN] LENOVO_CAPABILITY_DATA_01: Not available"),
    }

    match capability::read_discrete_data() {
        Ok(discretes) if !discretes.is_empty() => {
            println!();
            println!(
                "  [OK]   LENOVO_DISCRETE_DATA: {} entries (grouped)",
                discretes.len()
            );
            let mut grouped: BTreeMap<u64, Vec<i32>> = BTreeMap::new();
            for d in discretes {
                supported.insert(d.id);
                grouped.entry(d.id).or_default().push(d.value);
            }
            for (id, mut vals) in grouped {
                vals.sort();
                let name = CapabilityId::from_u64(id)
                    .map(|k| format!("{k:?}"))
                    .unwrap_or_else(|| format!("0x{id:08X}"));
                let joined = vals
                    .iter()
                    .map(i32::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                println!("    - {name}: [{joined}]");
            }
        }
        _ => println!("  [WARN] LENOVO_DISCRETE_DATA: Not available"),
    }

    // Section 4: Power Modes
    println!();
    println!(">>> Section 4: Power Modes");
    println!("----------------------------------------------------------------------------");
    try_print_capability(
        CapabilityId::SupportedPowerModes,
        "Supported Power Modes",
        &supported,
    );
    match other_method::get_support_thermal_mode() {
        Ok(v) => println!("  [OK]   Supported Thermal Modes: {v}"),
        Err(_) => println!("  [WARN] Supported Thermal Modes: Not Available"),
    }

    // Section 5: GPU & Display
    println!();
    println!(">>> Section 5: GPU & Display");
    println!("----------------------------------------------------------------------------");
    for (id, label) in [
        (CapabilityId::IgpuMode, "iGPU Mode"),
        (
            CapabilityId::IgpuModeChangeStatus,
            "iGPU Mode Change Status",
        ),
        (CapabilityId::GpuStatus, "GPU Status"),
        (CapabilityId::GpuDidVid, "GPU DID/VID"),
        (
            CapabilityId::NvidiaGpuDynamicDisplaySwitching,
            "Nvidia Dynamic Display Switching",
        ),
        (CapabilityId::OverDrive, "OverDrive"),
        (
            CapabilityId::AutoSwitchRefreshRate,
            "Auto Switch Refresh Rate",
        ),
    ] {
        try_print_capability(id, label, &supported);
    }
    println!("  NVAPI Available: {}", NvApi::is_available());

    // Section 6: CPU & GPU Power Limits
    println!();
    println!(">>> Section 6: CPU & GPU Power Limits");
    println!("----------------------------------------------------------------------------");
    for (id, label) in [
        (CapabilityId::CpuShortTermPowerLimit, "CPU PL1 / Short Term"),
        (CapabilityId::CpuLongTermPowerLimit, "CPU PL2 / Long Term"),
        (CapabilityId::CpuPeakPowerLimit, "CPU Peak Power Limit"),
        (CapabilityId::CpuTemperatureLimit, "CPU Temperature Limit"),
        (CapabilityId::ApuSpptPowerLimit, "APU sPPT Power Limit"),
        (
            CapabilityId::CpuCrossLoadingPowerLimit,
            "CPU Cross Loading Power Limit",
        ),
        (CapabilityId::CpuPl2Tau, "CPU PL2 Tau"),
        (
            CapabilityId::CpuOverclockingEnable,
            "CPU Overclocking Enable",
        ),
        (CapabilityId::GpuPowerBoost, "GPU Power Boost"),
        (CapabilityId::GpuConfigurableTgp, "GPU Configurable TGP"),
        (CapabilityId::GpuTemperatureLimit, "GPU Temperature Limit"),
        (
            CapabilityId::GpuTotalProcessingPowerTargetOnAcOffsetFromBaseline,
            "GPU TPP Target AC Offset",
        ),
        (
            CapabilityId::GpuToCpuDynamicBoost,
            "GPU to CPU Dynamic Boost",
        ),
    ] {
        try_print_capability(id, label, &supported);
    }

    // Section 7: Default Power Limits
    println!();
    println!(">>> Section 7: Default Power Limits");
    println!("----------------------------------------------------------------------------");
    match wmi::query(
        NS_WMI,
        "SELECT * FROM LENOVO_DEFAULT_VALUE_IN_DIFFERENT_MODE_DATA",
    ) {
        Ok(rows) if !rows.is_empty() => {
            println!(
                "  [OK]   LENOVO_DEFAULT_VALUE_IN_DIFFERENT_MODE_DATA: {} mode(s)",
                rows.len()
            );
            for r in rows {
                let mode = r.get("Mode").and_then(WmiValue::as_i32).unwrap_or(-1);
                println!("  [{} ({})]", format_mode_name(mode), mode);
                println!(
                    "    PL1={:?}, PL2={:?}, GPU TGP={:?}, Boost={:?}",
                    r.get("CPUShortTermPowerLimit").and_then(WmiValue::as_i32),
                    r.get("CPULongTermPowerLimit").and_then(WmiValue::as_i32),
                    r.get("GPUConfigurableTGP").and_then(WmiValue::as_i32),
                    r.get("GPUPowerBoost").and_then(WmiValue::as_i32),
                );
            }
        }
        _ => println!("  [WARN] LENOVO_DEFAULT_VALUE_IN_DIFFERENT_MODE_DATA: Not Available"),
    }

    // Section 8: Fan Table
    println!();
    println!(">>> Section 8: Fan Table");
    println!("----------------------------------------------------------------------------");
    match wmi::query(NS_WMI, "SELECT * FROM LENOVO_FAN_TABLE_DATA") {
        Ok(rows) if !rows.is_empty() => {
            for r in rows {
                let mode = r.get("Mode").and_then(WmiValue::as_i32).unwrap_or(-1);
                let fan_id = r.get("Fan_Id").and_then(WmiValue::as_u32).unwrap_or(0);
                let sensor_id = r.get("Sensor_ID").and_then(WmiValue::as_u32).unwrap_or(0);
                println!("  Mode={mode} | FanId={fan_id} | SensorId={sensor_id}");
            }
        }
        _ => println!("  [WARN] No Fan Table data found."),
    }

    // Section 9: Fan Control & Sensors
    println!();
    println!(">>> Section 9: Fan Control & Sensors");
    println!("----------------------------------------------------------------------------");
    for (id, label) in [
        (CapabilityId::FanFullSpeed, "Fan Full Speed"),
        (CapabilityId::CpuCurrentFanSpeed, "CPU Current Fan Speed"),
        (CapabilityId::GpuCurrentFanSpeed, "GPU Current Fan Speed"),
        (
            CapabilityId::SystemCurrentFanSpeed,
            "System Current Fan Speed",
        ),
        (
            CapabilityId::ExtraSystemCurrentFanSpeed,
            "Extra System Current Fan Speed",
        ),
        (
            CapabilityId::CpuCurrentTemperature,
            "CPU Current Temperature",
        ),
        (
            CapabilityId::GpuCurrentTemperature,
            "GPU Current Temperature",
        ),
        (
            CapabilityId::MotherboardCurrentTemperature,
            "Motherboard Current Temperature",
        ),
    ] {
        try_print_capability(id, label, &supported);
    }

    // Section 10: Battery
    println!();
    println!(">>> Section 10: Battery");
    println!("----------------------------------------------------------------------------");
    let bat_reader = llt_hw::battery::BatteryReader::default();
    match bat_reader.read(&drivers) {
        Ok(bat) => {
            println!(
                "  Charge: {}% (Charging: {})",
                bat.battery_percentage, bat.is_charging
            );
            println!(
                "  Capacity: {} / {} / {} mWh (Cycles: {})",
                bat.estimate_charge_remaining_mwh,
                bat.full_charge_capacity_mwh,
                bat.design_capacity_mwh,
                bat.cycle_count
            );
            println!("  Temperature: {:?} C", bat.temperature_c);
        }
        Err(_) => println!("  [WARN] No battery detected"),
    }

    // Section 11: Lighting
    println!();
    println!(">>> Section 11: Lighting");
    println!("----------------------------------------------------------------------------");
    match wmi::query(NS_WMI, "SELECT * FROM LENOVO_LIGHTING_DATA") {
        Ok(rows) if !rows.is_empty() => {
            for r in rows {
                println!(
                    "  [OK]   Zone: ID={:?}, Interface={:?}, Type={:?}",
                    r.get("Lighting_ID").and_then(WmiValue::as_i32),
                    r.get("Control_Interface").and_then(WmiValue::as_i32),
                    r.get("Lighting_Type").and_then(WmiValue::as_i32),
                );
            }
        }
        _ => println!("  LENOVO_LIGHTING_DATA: Not available"),
    }

    // Section 12: HID Devices (17EF / 048D)
    println!();
    println!(">>> Section 12: HID Devices");
    println!("----------------------------------------------------------------------------");
    let mut hid_found = false;
    if let Ok(rows) = wmi::query(
        NS_CIMV2,
        "SELECT Name, DeviceID, Status FROM Win32_PnPEntity WHERE DeviceID LIKE 'HID%'",
    ) {
        for r in rows {
            let dev_id = r
                .get("DeviceID")
                .and_then(WmiValue::as_str)
                .unwrap_or_default();
            let upper = dev_id.to_ascii_uppercase();
            if upper.contains("17EF") || upper.contains("048D") {
                hid_found = true;
                println!(
                    "  [Device]: {}",
                    r.get("Name")
                        .and_then(WmiValue::as_str)
                        .unwrap_or("Unknown")
                );
                println!("   [ID]:     {dev_id}");
                println!(
                    "   [Status]: {}",
                    r.get("Status")
                        .and_then(WmiValue::as_str)
                        .unwrap_or("Unknown")
                );
            }
        }
    }
    if !hid_found {
        println!("  [WARN] No Lenovo/ITE HID devices found.");
    }

    // Section 13: Additional Features
    println!();
    println!(">>> Section 13: Additional Features");
    println!("----------------------------------------------------------------------------");
    for (id, label) in [
        (CapabilityId::FlipToStart, "Flip To Start"),
        (CapabilityId::InstantBootAc, "Instant Boot (AC)"),
        (
            CapabilityId::InstantBootUsbPowerDelivery,
            "Instant Boot (USB PD)",
        ),
        (CapabilityId::AiChip, "AI Chip"),
        (
            CapabilityId::GodModeFnQSwitchable,
            "God Mode Fn+Q Switchable",
        ),
        (
            CapabilityId::LegionZoneSupportVersion,
            "Legion Zone Support Version",
        ),
        (CapabilityId::AmdSmartShiftMode, "AMD Smart Shift Mode"),
        (
            CapabilityId::AmdSkinTemperatureTracking,
            "AMD Skin Temperature Tracking",
        ),
    ] {
        try_print_capability(id, label, &supported);
    }

    // Section 14: Intelligent Apps
    println!();
    println!(">>> Section 14: Intelligent Apps");
    println!("----------------------------------------------------------------------------");
    match wmi::query(NS_WMI, "SELECT * FROM LENOVO_INTELLIGENT_OP_LIST") {
        Ok(rows) if !rows.is_empty() => {
            println!(
                "  [OK]   LENOVO_INTELLIGENT_OP_LIST: {} entries",
                rows.len()
            );
        }
        _ => println!("  [WARN] LENOVO_INTELLIGENT_OP_LIST: Not available"),
    }

    // Section 15: Spectrum & 4-Zone Keyboard HID
    println!();
    println!(">>> Section 15: Spectrum Keyboard");
    println!("----------------------------------------------------------------------------");
    let spectrum_devs =
        find_hid_devices(ITE_VENDOR_ID, None, SPECTRUM_REPORT_LEN).unwrap_or_default();
    let four_zone_devs =
        find_hid_devices(ITE_VENDOR_ID, None, RGB_4ZONE_REPORT_LEN).unwrap_or_default();
    if spectrum_devs.is_empty() && four_zone_devs.is_empty() {
        println!("  [WARN] Spectrum / 4-Zone RGB keyboard: not detected");
    } else {
        for d in spectrum_devs {
            println!(
                "  [OK]   Spectrum HID: VID=0x{:04X} PID=0x{:04X} ReportLen={}",
                d.vendor_id, d.product_id, d.feature_report_len
            );
        }
        for d in four_zone_devs {
            println!(
                "  [OK]   4-Zone RGB HID: VID=0x{:04X} PID=0x{:04X} ReportLen={}",
                d.vendor_id, d.product_id, d.feature_report_len
            );
        }
    }

    println!();
    println!("============================================================================");
    println!("Scan Complete!");
    println!("============================================================================");
    wait_keypress_if_interactive(cli.non_interactive, "Press Enter to exit...");
}

#[cfg(test)]
#[allow(clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn mode_name_formatting_matches_csharp_probe() {
        assert_eq!(format_mode_name(0), "Quiet");
        assert_eq!(format_mode_name(1), "Balance");
        assert_eq!(format_mode_name(2), "Performance");
        assert_eq!(format_mode_name(3), "Extreme");
        assert_eq!(format_mode_name(99), "Other");
    }
}
