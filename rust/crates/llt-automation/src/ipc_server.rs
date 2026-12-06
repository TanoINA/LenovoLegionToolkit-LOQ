use std::sync::Arc;

use llt_core::messaging::{AppMessage, EventBus};
use llt_core::settings::schemas::RGBKeyboardSettingsStore;
use llt_core::settings::store::SettingsStore;
use llt_hw::ipc_bridge::HardwareIpcHandler;
use llt_ipc::{IpcHandler, IpcOperation, IpcRequest};
use llt_rgb::four_zone::{FourZoneRgbController, preset_from_cli_number, preset_to_cli_number};
use llt_rgb::spectrum::SpectrumController;

use crate::processor::AutomationProcessor;

/// Full Named Pipe IPC server dispatcher wiring ALL 12 `IpcOperation` variants:
/// - All 20 CLI features (`HardwareIpcHandler`)
/// - Quick Actions (`ListQuickActions`, `QuickAction`) via `AutomationProcessor`
/// - Spectrum Keyboard (`Get/SetSpectrumProfile`, `Get/SetSpectrumBrightness`) via `llt-rgb`
/// - 4-Zone RGB Keyboard (`Get/SetRGBPreset`) via `llt-rgb` + `RGBKeyboardSettingsStore`
pub struct FullIpcHandler {
    hw: Arc<HardwareIpcHandler>,
    automation: Arc<AutomationProcessor>,
    rgb_settings: Arc<SettingsStore<RGBKeyboardSettingsStore>>,
    bus: EventBus,
}

impl FullIpcHandler {
    pub fn new(
        hw: Arc<HardwareIpcHandler>,
        automation: Arc<AutomationProcessor>,
        rgb_settings: Arc<SettingsStore<RGBKeyboardSettingsStore>>,
        bus: EventBus,
    ) -> Self {
        Self {
            hw,
            automation,
            rgb_settings,
            bus,
        }
    }
}

impl IpcHandler for FullIpcHandler {
    fn handle(&self, req: &IpcRequest) -> Result<Option<String>, String> {
        match req.operation {
            Some(IpcOperation::ListQuickActions) => {
                Ok(Some(self.automation.quick_action_names().join("\n")))
            }
            Some(IpcOperation::QuickAction) => {
                let name = req
                    .name
                    .as_deref()
                    .ok_or_else(|| "Invalid request".to_string())?;
                self.automation
                    .run_quick_action_by_name(name)
                    .map_err(|e| e.to_string())?;
                Ok(None)
            }
            Some(IpcOperation::GetSpectrumProfile) => {
                let p = SpectrumController::get_profile().map_err(|e| e.to_string())?;
                Ok(Some(p.to_string()))
            }
            Some(IpcOperation::SetSpectrumProfile) => {
                let val = req
                    .value
                    .as_deref()
                    .ok_or_else(|| "Invalid request".to_string())?;
                let p = val
                    .parse::<i32>()
                    .map_err(|_| "Invalid profile".to_string())?;
                SpectrumController::set_profile(p).map_err(|e| e.to_string())?;
                self.bus.publish(AppMessage::SpectrumBacklightChanged);
                Ok(None)
            }
            Some(IpcOperation::GetSpectrumBrightness) => {
                let b = SpectrumController::get_brightness().map_err(|e| e.to_string())?;
                Ok(Some(b.to_string()))
            }
            Some(IpcOperation::SetSpectrumBrightness) => {
                let val = req
                    .value
                    .as_deref()
                    .ok_or_else(|| "Invalid request".to_string())?;
                let b = val
                    .parse::<i32>()
                    .map_err(|_| "Invalid brightness".to_string())?;
                SpectrumController::set_brightness(b).map_err(|e| e.to_string())?;
                self.bus.publish(AppMessage::SpectrumBacklightChanged);
                Ok(None)
            }
            Some(IpcOperation::GetRGBPreset) => {
                if !FourZoneRgbController::is_supported() {
                    return Err("RGB is not supported".to_string());
                }
                let preset = self.rgb_settings.get().state.selected_preset;
                Ok(Some(preset_to_cli_number(preset).to_string()))
            }
            Some(IpcOperation::SetRGBPreset) => {
                if !FourZoneRgbController::is_supported() {
                    return Err("RGB is not supported".to_string());
                }
                let val = req
                    .value
                    .as_deref()
                    .ok_or_else(|| "Invalid request".to_string())?;
                let num = val
                    .parse::<i32>()
                    .map_err(|_| "Invalid preset".to_string())?;
                let preset = preset_from_cli_number(num).map_err(|e| e.to_string())?;

                let updated = self
                    .rgb_settings
                    .update(|s| s.state.selected_preset = preset)
                    .map_err(|e| e.to_string())?;
                FourZoneRgbController::set_light_control_owner(true).map_err(|e| e.to_string())?;
                FourZoneRgbController::apply_state(&updated.state).map_err(|e| e.to_string())?;
                self.bus.publish(AppMessage::RgbKeyboardBacklightChanged);
                Ok(None)
            }
            _ => self.hw.handle(req),
        }
    }
}
