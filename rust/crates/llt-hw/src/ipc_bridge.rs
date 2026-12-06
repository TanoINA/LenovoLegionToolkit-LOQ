use std::sync::Arc;

use llt_core::settings::types::PowerModeState;
use llt_ipc::{IpcHandler, IpcOperation, IpcRequest, REGISTERED_FEATURES};

use crate::compatibility::{MachineInformation, probe_machine_information};
use crate::display::{self, DisplayResolution};
use crate::drivers::DriverHub;
use crate::features::{
    self, AlwaysOnUsbState, BatteryChargeMode, BinaryState, HybridModeState, InstantBootState,
    WhiteKeyboardBacklightState,
};

/// Wires all 20 CLI features from `FeatureRegistry.cs` to the Windows Named Pipe `IpcServer`.
pub struct HardwareIpcHandler {
    drivers: Arc<DriverHub>,
    machine: Option<MachineInformation>,
}

impl HardwareIpcHandler {
    pub fn new(drivers: Arc<DriverHub>) -> Self {
        let machine = probe_machine_information(&drivers).ok();
        Self { drivers, machine }
    }

    pub fn with_machine(drivers: Arc<DriverHub>, machine: Option<MachineInformation>) -> Self {
        Self { drivers, machine }
    }

    fn fn_lock_inverted(&self) -> bool {
        self.machine
            .as_ref()
            .is_some_and(MachineInformation::has_fn_lock_inverted_bit)
    }

    fn list_supported_features(&self) -> Vec<&'static str> {
        REGISTERED_FEATURES
            .iter()
            .copied()
            .filter(|name| self.get_feature_value(name).is_ok())
            .collect()
    }

    fn list_feature_values(&self, name: &str) -> Result<Vec<String>, String> {
        let vals: Vec<String> = match name {
            "always-on-usb" => vec!["off", "onwhensleeping", "onalways"]
                .into_iter()
                .map(str::to_string)
                .collect(),
            "battery" => vec!["conservation", "normal", "rapidcharge"]
                .into_iter()
                .map(str::to_string)
                .collect(),
            "battery-night-charge"
            | "flip-to-start"
            | "fn-lock"
            | "hdr"
            | "one-level-white-keyboard-backlight"
            | "over-drive"
            | "panel-logo-backlight"
            | "ports-backlight"
            | "touchpad-lock"
            | "win-key"
            | "microphone" => vec!["off".to_string(), "on".to_string()],
            "speaker" => vec!["mute".to_string(), "unmute".to_string()],
            "hybrid-mode" => vec!["on", "onigpuonly", "onauto", "off"]
                .into_iter()
                .map(str::to_string)
                .collect(),
            "instant-boot" => vec![
                "off",
                "acadapter",
                "usbpowerdelivery",
                "acadapterandusbpowerdelivery",
            ]
            .into_iter()
            .map(str::to_string)
            .collect(),
            "power-mode" => match self.machine.as_ref() {
                Some(mi) if !mi.supported_power_modes.is_empty() => mi
                    .supported_power_modes
                    .iter()
                    .map(|m| power_mode_to_cli(*m).to_string())
                    .collect(),
                _ => vec!["quiet", "balance", "performance", "godmode"]
                    .into_iter()
                    .map(str::to_string)
                    .collect(),
            },
            "white-keyboard-backlight" => vec!["off", "low", "high", "auto"]
                .into_iter()
                .map(str::to_string)
                .collect(),
            "refresh-rate" => {
                let disp = display::get_internal_display().map_err(|e| e.to_string())?;
                display::get_supported_refresh_rates(&disp)
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .map(|hz| hz.to_string())
                    .collect()
            }
            "resolution" => {
                let disp = display::get_internal_display().map_err(|e| e.to_string())?;
                display::get_supported_resolutions(&disp)
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .map(DisplayResolution::format_cli)
                    .collect()
            }
            _ => return Err("Invalid feature".to_string()),
        };
        Ok(vals)
    }

    pub fn get_feature_value(&self, name: &str) -> Result<String, String> {
        let s = match name {
            "always-on-usb" => {
                match features::get_always_on_usb(&self.drivers).map_err(|e| e.to_string())? {
                    AlwaysOnUsbState::Off => "off",
                    AlwaysOnUsbState::OnWhenSleeping => "onwhensleeping",
                    AlwaysOnUsbState::OnAlways => "onalways",
                }
                .to_string()
            }
            "battery" => {
                match features::get_battery_charge_mode(&self.drivers).map_err(|e| e.to_string())? {
                    BatteryChargeMode::Conservation => "conservation",
                    BatteryChargeMode::Normal => "normal",
                    BatteryChargeMode::RapidCharge => "rapidcharge",
                }
                .to_string()
            }
            "battery-night-charge" => binary_to_cli(
                features::get_battery_night_charge(&self.drivers).map_err(|e| e.to_string())?,
            ),
            "flip-to-start" => {
                let mi = self
                    .machine
                    .as_ref()
                    .ok_or_else(|| "Feature is not supported".to_string())?;
                binary_to_cli(features::get_flip_to_start(mi).map_err(|e| e.to_string())?)
            }
            "fn-lock" => binary_to_cli(
                features::get_fn_lock(&self.drivers, self.fn_lock_inverted())
                    .map_err(|e| e.to_string())?,
            ),
            "hdr" => binary_to_cli(features::get_hdr().map_err(|e| e.to_string())?),
            "hybrid-mode" => {
                let mi = self
                    .machine
                    .as_ref()
                    .ok_or_else(|| "Feature is not supported".to_string())?;
                match features::get_hybrid_mode(mi).map_err(|e| e.to_string())? {
                    HybridModeState::On => "on",
                    HybridModeState::OnIGPUOnly => "onigpuonly",
                    HybridModeState::OnAuto => "onauto",
                    HybridModeState::Uma => "uma",
                    HybridModeState::Off => "off",
                }
                .to_string()
            }
            "instant-boot" => {
                let mi = self
                    .machine
                    .as_ref()
                    .ok_or_else(|| "Feature is not supported".to_string())?;
                match features::get_instant_boot(mi).map_err(|e| e.to_string())? {
                    InstantBootState::Off => "off",
                    InstantBootState::AcAdapter => "acadapter",
                    InstantBootState::UsbPowerDelivery => "usbpowerdelivery",
                    InstantBootState::AcAdapterAndUsbPowerDelivery => {
                        "acadapterandusbpowerdelivery"
                    }
                }
                .to_string()
            }
            "microphone" => binary_to_cli(features::get_microphone().map_err(|e| e.to_string())?),
            "one-level-white-keyboard-backlight" => binary_to_cli(
                features::get_one_level_white_kb(&self.drivers).map_err(|e| e.to_string())?,
            ),
            "over-drive" => {
                let mi = self
                    .machine
                    .as_ref()
                    .ok_or_else(|| "Feature is not supported".to_string())?;
                binary_to_cli(features::get_overdrive(mi).map_err(|e| e.to_string())?)
            }
            "panel-logo-backlight" => {
                binary_to_cli(features::get_panel_logo_backlight().map_err(|e| e.to_string())?)
            }
            "ports-backlight" => {
                binary_to_cli(features::get_ports_backlight().map_err(|e| e.to_string())?)
            }
            "power-mode" => {
                power_mode_to_cli(features::get_power_mode().map_err(|e| e.to_string())?)
                    .to_string()
            }
            "refresh-rate" => features::get_refresh_rate()
                .map_err(|e| e.to_string())?
                .to_string(),
            "resolution" => features::get_resolution()
                .map_err(|e| e.to_string())?
                .format_cli(),
            "speaker" => {
                if features::get_speaker_unmuted().map_err(|e| e.to_string())? {
                    "unmute".to_string()
                } else {
                    "mute".to_string()
                }
            }
            "touchpad-lock" => {
                binary_to_cli(features::get_touchpad_lock().map_err(|e| e.to_string())?)
            }
            "win-key" => binary_to_cli(features::get_win_key().map_err(|e| e.to_string())?),
            "white-keyboard-backlight" => {
                match features::get_white_kb_backlight(&self.drivers).map_err(|e| e.to_string())? {
                    WhiteKeyboardBacklightState::Off => "off",
                    WhiteKeyboardBacklightState::Low => "low",
                    WhiteKeyboardBacklightState::High => "high",
                    WhiteKeyboardBacklightState::Auto => "auto",
                }
                .to_string()
            }
            _ => return Err("Invalid feature".to_string()),
        };
        Ok(s)
    }

    pub fn set_feature_value(&self, name: &str, value: &str) -> Result<(), String> {
        let lower = value.trim().to_ascii_lowercase();
        match name {
            "always-on-usb" => {
                let st = match lower.as_str() {
                    "off" => AlwaysOnUsbState::Off,
                    "onwhensleeping" => AlwaysOnUsbState::OnWhenSleeping,
                    "onalways" => AlwaysOnUsbState::OnAlways,
                    _ => return Err("State is not supported".to_string()),
                };
                features::set_always_on_usb(&self.drivers, st).map_err(|e| e.to_string())
            }
            "battery" => {
                let st = match lower.as_str() {
                    "conservation" => BatteryChargeMode::Conservation,
                    "normal" => BatteryChargeMode::Normal,
                    "rapidcharge" => BatteryChargeMode::RapidCharge,
                    _ => return Err("State is not supported".to_string()),
                };
                features::set_battery_charge_mode(&self.drivers, st).map_err(|e| e.to_string())
            }
            "battery-night-charge" => {
                features::set_battery_night_charge(&self.drivers, parse_binary(&lower)?)
                    .map_err(|e| e.to_string())
            }
            "flip-to-start" => {
                let mi = self
                    .machine
                    .as_ref()
                    .ok_or_else(|| "Feature is not supported".to_string())?;
                features::set_flip_to_start(mi, parse_binary(&lower)?).map_err(|e| e.to_string())
            }
            "fn-lock" => features::set_fn_lock(
                &self.drivers,
                parse_binary(&lower)?,
                self.fn_lock_inverted(),
            )
            .map_err(|e| e.to_string()),
            "hdr" => features::set_hdr(parse_binary(&lower)?).map_err(|e| e.to_string()),
            "hybrid-mode" => {
                let mi = self
                    .machine
                    .as_ref()
                    .ok_or_else(|| "Feature is not supported".to_string())?;
                let st = match lower.as_str() {
                    "on" => HybridModeState::On,
                    "onigpuonly" => HybridModeState::OnIGPUOnly,
                    "onauto" => HybridModeState::OnAuto,
                    "off" => HybridModeState::Off,
                    _ => return Err("State is not supported".to_string()),
                };
                features::set_hybrid_mode(mi, st).map_err(|e| e.to_string())
            }
            "instant-boot" => {
                let mi = self
                    .machine
                    .as_ref()
                    .ok_or_else(|| "Feature is not supported".to_string())?;
                let st = match lower.as_str() {
                    "off" => InstantBootState::Off,
                    "acadapter" => InstantBootState::AcAdapter,
                    "usbpowerdelivery" => InstantBootState::UsbPowerDelivery,
                    "acadapterandusbpowerdelivery" => {
                        InstantBootState::AcAdapterAndUsbPowerDelivery
                    }
                    _ => return Err("State is not supported".to_string()),
                };
                features::set_instant_boot(mi, st).map_err(|e| e.to_string())
            }
            "microphone" => {
                features::set_microphone(parse_binary(&lower)?).map_err(|e| e.to_string())
            }
            "one-level-white-keyboard-backlight" => {
                features::set_one_level_white_kb(&self.drivers, parse_binary(&lower)?)
                    .map_err(|e| e.to_string())
            }
            "over-drive" => {
                let mi = self
                    .machine
                    .as_ref()
                    .ok_or_else(|| "Feature is not supported".to_string())?;
                features::set_overdrive(mi, parse_binary(&lower)?).map_err(|e| e.to_string())
            }
            "panel-logo-backlight" => {
                features::set_panel_logo_backlight(parse_binary(&lower)?).map_err(|e| e.to_string())
            }
            "ports-backlight" => {
                features::set_ports_backlight(parse_binary(&lower)?).map_err(|e| e.to_string())
            }
            "power-mode" => {
                let mode = match lower.as_str() {
                    "quiet" => PowerModeState::Quiet,
                    "balance" => PowerModeState::Balance,
                    "performance" => PowerModeState::Performance,
                    "extreme" => PowerModeState::Extreme,
                    "godmode" => PowerModeState::GodMode,
                    _ => return Err("State is not supported".to_string()),
                };
                let bios = self.machine.as_ref().and_then(|m| m.bios_version.as_ref());
                features::set_power_mode(mode, bios).map_err(|e| e.to_string())
            }
            "refresh-rate" => {
                let hz = lower
                    .strip_suffix("hz")
                    .unwrap_or(&lower)
                    .trim()
                    .parse::<u32>()
                    .map_err(|_| "State is not supported".to_string())?;
                features::set_refresh_rate(hz).map_err(|e| e.to_string())
            }
            "resolution" => {
                let res = DisplayResolution::parse_cli(&lower).map_err(|e| e.to_string())?;
                features::set_resolution(res).map_err(|e| e.to_string())
            }
            "speaker" => {
                let unmuted = match lower.as_str() {
                    "mute" => false,
                    "unmute" => true,
                    _ => return Err("State is not supported".to_string()),
                };
                features::set_speaker_unmuted(unmuted).map_err(|e| e.to_string())
            }
            "touchpad-lock" => {
                features::set_touchpad_lock(parse_binary(&lower)?).map_err(|e| e.to_string())
            }
            "win-key" => features::set_win_key(parse_binary(&lower)?).map_err(|e| e.to_string()),
            "white-keyboard-backlight" => {
                let st = match lower.as_str() {
                    "off" => WhiteKeyboardBacklightState::Off,
                    "low" => WhiteKeyboardBacklightState::Low,
                    "high" => WhiteKeyboardBacklightState::High,
                    "auto" => WhiteKeyboardBacklightState::Auto,
                    _ => return Err("State is not supported".to_string()),
                };
                features::set_white_kb_backlight(&self.drivers, st).map_err(|e| e.to_string())
            }
            _ => Err("Invalid feature".to_string()),
        }
    }
}

impl IpcHandler for HardwareIpcHandler {
    fn handle(&self, req: &IpcRequest) -> Result<Option<String>, String> {
        match req.operation {
            Some(IpcOperation::ListFeatures) => Ok(Some(self.list_supported_features().join("\n"))),
            Some(IpcOperation::ListFeatureValues) => {
                let name = req
                    .name
                    .as_deref()
                    .ok_or_else(|| "Invalid request".to_string())?;
                Ok(Some(self.list_feature_values(name)?.join("\n")))
            }
            Some(IpcOperation::GetFeatureValue) => {
                let name = req
                    .name
                    .as_deref()
                    .ok_or_else(|| "Invalid request".to_string())?;
                Ok(Some(self.get_feature_value(name)?))
            }
            Some(IpcOperation::SetFeatureValue) => {
                let name = req
                    .name
                    .as_deref()
                    .ok_or_else(|| "Invalid request".to_string())?;
                let val = req
                    .value
                    .as_deref()
                    .ok_or_else(|| "Invalid request".to_string())?;
                self.set_feature_value(name, val)?;
                Ok(None)
            }
            Some(IpcOperation::ListQuickActions) => Ok(Some(String::new())),
            Some(IpcOperation::QuickAction) => {
                Err("Quick Actions require Automation engine (Wave 2)".to_string())
            }
            Some(IpcOperation::GetSpectrumProfile)
            | Some(IpcOperation::SetSpectrumProfile)
            | Some(IpcOperation::GetSpectrumBrightness)
            | Some(IpcOperation::SetSpectrumBrightness) => {
                Err("Spectrum is not supported".to_string())
            }
            Some(IpcOperation::GetRGBPreset) | Some(IpcOperation::SetRGBPreset) => {
                Err("RGB is not supported".to_string())
            }
            _ => Err("Invalid request".to_string()),
        }
    }
}

fn binary_to_cli(state: BinaryState) -> String {
    match state {
        BinaryState::Off => "off".to_string(),
        BinaryState::On => "on".to_string(),
    }
}

fn parse_binary(lower: &str) -> Result<BinaryState, String> {
    match lower {
        "off" => Ok(BinaryState::Off),
        "on" => Ok(BinaryState::On),
        _ => Err("State is not supported".to_string()),
    }
}

fn power_mode_to_cli(mode: PowerModeState) -> &'static str {
    match mode {
        PowerModeState::Quiet => "quiet",
        PowerModeState::Balance => "balance",
        PowerModeState::Performance => "performance",
        PowerModeState::Extreme => "extreme",
        PowerModeState::GodMode => "godmode",
    }
}
