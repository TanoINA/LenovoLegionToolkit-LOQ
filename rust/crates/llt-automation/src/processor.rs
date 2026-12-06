use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use llt_core::messaging::{AppMessage, EventBus, NotificationOverrides};
use llt_core::settings::SettingsStore;
use llt_core::settings::schemas::RGBKeyboardSettingsStore;
use llt_core::settings::types::{
    ITSMode, NotificationType, PowerModeState, RGBKeyboardBacklightPreset, ToggleState,
};
use llt_hw::ipc_bridge::HardwareIpcHandler;
use llt_hw::{audio, display, wifi};
use llt_macro::MacroController;
use llt_pluto::{PlutoVm, SandboxConfig, ScriptHost};
use llt_rgb::four_zone::FourZoneRgbController;
use llt_rgb::spectrum::SpectrumController;
use uuid::Uuid;

use crate::AutomationError;
use crate::schema::{AutomationPipeline, AutomationStep, AutomationTrigger, TypedAutomationStore};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutomationEvent {
    Startup,
    Resume,
    AcAdapterConnected,
    AcAdapterDisconnected,
    LowWattageAcAdapterConnected,
    BatteryPercentage {
        percentage: i32,
    },
    PowerModeChanged {
        mode: PowerModeState,
    },
    ItsModeChanged {
        mode: ITSMode,
    },
    GodModePresetChanged {
        preset_id: Uuid,
    },
    HybridModeChanged {
        state: String,
    },
    HdrChanged {
        enabled: bool,
    },
    DisplayPowerChanged {
        on: bool,
    },
    ExternalDisplayChanged {
        connected: bool,
    },
    LidStateChanged {
        closed: bool,
    },
    SessionLockChanged {
        locked: bool,
    },
    GamesRunningChanged {
        running: bool,
    },
    ProcessChanged {
        name: String,
        running: bool,
    },
    DeviceChanged {
        instance_id: String,
        connected: bool,
    },
    WiFiConnected {
        ssid: String,
    },
    WiFiDisconnected,
    UserInactive,
    PeriodicTick,
    TimeMatched,
}

#[derive(Debug, Clone, Default)]
pub struct AutomationContext {
    pub is_startup: bool,
    pub last_run_output: Option<String>,
}

pub trait AutomationBackend: Send + Sync {
    fn get_feature(&self, name: &str) -> Result<String, String>;
    fn set_feature(&self, name: &str, value: &str) -> Result<(), String>;
    fn set_speaker_volume(&self, volume: i32) -> Result<(), String>;
    fn set_display_brightness(&self, brightness: i32) -> Result<(), String>;
    fn set_dpi_scale(&self, scale: i32) -> Result<(), String>;
    fn set_acm(&self, on: bool) -> Result<(), String>;
    fn set_wifi(&self, state: ToggleState) -> Result<(), String>;
    fn set_macro_enabled(&self, state: ToggleState) -> Result<(), String>;
    fn set_rgb_preset(&self, preset: RGBKeyboardBacklightPreset) -> Result<(), String>;
    fn set_spectrum_profile(&self, profile: i32) -> Result<(), String>;
    fn set_spectrum_brightness(&self, brightness: i32) -> Result<(), String>;
    fn turn_off_monitors(&self);
    fn notify(&self, text: &str, overrides: Option<NotificationOverrides>);
    fn show_app(&self);
    fn toggle_osd(&self, state: ToggleState);
    fn set_fan_max_speed(&self, state: ToggleState) -> Result<(), String>;
}

pub struct LiveAutomationBackend {
    hw_ipc: Arc<HardwareIpcHandler>,
    macros: Arc<MacroController>,
    bus: EventBus,
    rgb_store: Option<Arc<SettingsStore<RGBKeyboardSettingsStore>>>,
}

impl LiveAutomationBackend {
    pub fn new(
        hw_ipc: Arc<HardwareIpcHandler>,
        macros: Arc<MacroController>,
        bus: EventBus,
    ) -> Self {
        Self {
            hw_ipc,
            macros,
            bus,
            rgb_store: None,
        }
    }

    pub fn with_rgb_store(
        mut self,
        rgb_store: Arc<SettingsStore<RGBKeyboardSettingsStore>>,
    ) -> Self {
        self.rgb_store = Some(rgb_store);
        self
    }
}

impl AutomationBackend for LiveAutomationBackend {
    fn get_feature(&self, name: &str) -> Result<String, String> {
        self.hw_ipc.get_feature_value(name)
    }

    fn set_feature(&self, name: &str, value: &str) -> Result<(), String> {
        self.hw_ipc.set_feature_value(name, value)
    }

    fn set_speaker_volume(&self, volume: i32) -> Result<(), String> {
        let pct = volume.clamp(0, 100) as u8;
        audio::set_speaker_volume_percent(pct).map_err(|e| e.to_string())
    }

    fn set_display_brightness(&self, brightness: i32) -> Result<(), String> {
        let clamped = brightness.clamp(0, 100) as u8;
        let _ = llt_hw::wmi::call_method(
            llt_hw::wmi::NS_WMI,
            "SELECT * FROM WmiMonitorBrightnessMethods",
            "WmiSetBrightness",
            &[
                ("Timeout", llt_hw::wmi::WmiValue::I32(1)),
                ("Brightness", llt_hw::wmi::WmiValue::U8(clamped)),
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    fn set_dpi_scale(&self, scale: i32) -> Result<(), String> {
        let disp = display::get_internal_display().map_err(|e| e.to_string())?;
        display::set_dpi_scale(&disp, scale.max(100) as u32).map_err(|e| e.to_string())
    }

    fn set_acm(&self, on: bool) -> Result<(), String> {
        let disp = display::get_internal_display().map_err(|e| e.to_string())?;
        display::set_acm_enabled(&disp, on).map_err(|e| e.to_string())
    }

    fn set_wifi(&self, state: ToggleState) -> Result<(), String> {
        match state {
            ToggleState::On => wifi::turn_on().map_err(|e| e.to_string()),
            ToggleState::Off => wifi::turn_off().map_err(|e| e.to_string()),
            ToggleState::Toggle => {
                if wifi::get_connected_ssid().ok().flatten().is_some() {
                    wifi::turn_off().map_err(|e| e.to_string())
                } else {
                    wifi::turn_on().map_err(|e| e.to_string())
                }
            }
        }
    }

    fn set_macro_enabled(&self, state: ToggleState) -> Result<(), String> {
        let next = match state {
            ToggleState::On => true,
            ToggleState::Off => false,
            ToggleState::Toggle => !self.macros.is_enabled(),
        };
        self.macros.set_enabled(next);
        Ok(())
    }

    fn set_rgb_preset(&self, preset: RGBKeyboardBacklightPreset) -> Result<(), String> {
        let mut st = self
            .rgb_store
            .as_ref()
            .map(|store| store.get().state)
            .unwrap_or_default();
        st.selected_preset = preset;
        FourZoneRgbController::set_light_control_owner(true).map_err(|e| e.to_string())?;
        FourZoneRgbController::apply_state(&st).map_err(|e| e.to_string())?;
        if let Some(ref store) = self.rgb_store {
            let _ = store.update(|s| s.state.selected_preset = preset);
        }
        self.bus.publish(AppMessage::RgbKeyboardBacklightChanged);
        Ok(())
    }

    fn set_spectrum_profile(&self, profile: i32) -> Result<(), String> {
        SpectrumController::set_profile(profile).map_err(|e| e.to_string())?;
        self.bus.publish(AppMessage::SpectrumBacklightChanged);
        Ok(())
    }

    fn set_spectrum_brightness(&self, brightness: i32) -> Result<(), String> {
        SpectrumController::set_brightness(brightness).map_err(|e| e.to_string())?;
        self.bus.publish(AppMessage::SpectrumBacklightChanged);
        Ok(())
    }

    fn turn_off_monitors(&self) {
        display::turn_off_monitors();
    }

    fn notify(&self, text: &str, overrides: Option<NotificationOverrides>) {
        self.bus.publish(AppMessage::Notification {
            kind: NotificationType::AutomationNotification,
            overrides,
            args: vec![text.to_string()],
        });
    }

    fn show_app(&self) {
        self.bus.publish(AppMessage::ShowApp);
    }

    fn toggle_osd(&self, state: ToggleState) {
        self.bus.publish(AppMessage::OsdChanged {
            state,
            set_preference: true,
        });
    }

    fn set_fan_max_speed(&self, state: ToggleState) -> Result<(), String> {
        let next = match state {
            ToggleState::On => true,
            ToggleState::Off => false,
            ToggleState::Toggle => !llt_hw::lenovo_wmi::fan::get_full_speed().unwrap_or(false),
        };
        llt_hw::lenovo_wmi::fan::set_full_speed(next).map_err(|e| e.to_string())
    }
}

struct PlutoBackendHost<'a> {
    backend: &'a dyn AutomationBackend,
}

impl ScriptHost for PlutoBackendHost<'_> {
    fn get_feature(&mut self, name: &str) -> Result<String, String> {
        self.backend.get_feature(name)
    }

    fn set_feature(&mut self, name: &str, value: &str) -> Result<(), String> {
        self.backend.set_feature(name, value)
    }

    fn notify(&mut self, title: &str, body: &str) -> Result<(), String> {
        let msg = if body.is_empty() {
            title.to_string()
        } else {
            format!("{title}: {body}")
        };
        self.backend.notify(&msg, None);
        Ok(())
    }
}

pub fn trigger_matches(trigger: &AutomationTrigger, event: &AutomationEvent) -> bool {
    match (trigger, event) {
        (AutomationTrigger::And { triggers }, ev) => {
            !triggers.is_empty() && triggers.iter().all(|t| trigger_matches(t, ev))
        }
        (AutomationTrigger::Or { triggers }, ev) => triggers.iter().any(|t| trigger_matches(t, ev)),
        (AutomationTrigger::AcAdapterConnected, AutomationEvent::AcAdapterConnected)
        | (AutomationTrigger::AcAdapterDisconnected, AutomationEvent::AcAdapterDisconnected)
        | (
            AutomationTrigger::LowWattageAcAdapterConnected,
            AutomationEvent::LowWattageAcAdapterConnected,
        )
        | (AutomationTrigger::DisplayOff, AutomationEvent::DisplayPowerChanged { on: false })
        | (AutomationTrigger::DisplayOn, AutomationEvent::DisplayPowerChanged { on: true })
        | (
            AutomationTrigger::ExternalDisplayConnected,
            AutomationEvent::ExternalDisplayChanged { connected: true },
        )
        | (
            AutomationTrigger::ExternalDisplayDisconnected,
            AutomationEvent::ExternalDisplayChanged { connected: false },
        )
        | (
            AutomationTrigger::GamesAreRunning,
            AutomationEvent::GamesRunningChanged { running: true },
        )
        | (AutomationTrigger::GamesStop, AutomationEvent::GamesRunningChanged { running: false })
        | (AutomationTrigger::HdrOff, AutomationEvent::HdrChanged { enabled: false })
        | (AutomationTrigger::HdrOn, AutomationEvent::HdrChanged { enabled: true })
        | (AutomationTrigger::LidClosed, AutomationEvent::LidStateChanged { closed: true })
        | (AutomationTrigger::LidOpened, AutomationEvent::LidStateChanged { closed: false })
        | (AutomationTrigger::OnResume, AutomationEvent::Resume)
        | (AutomationTrigger::OnStartup, AutomationEvent::Startup)
        | (AutomationTrigger::SessionLock, AutomationEvent::SessionLockChanged { locked: true })
        | (
            AutomationTrigger::SessionUnlock,
            AutomationEvent::SessionLockChanged { locked: false },
        )
        | (AutomationTrigger::UserInactivity { .. }, AutomationEvent::UserInactive)
        | (AutomationTrigger::Periodic { .. }, AutomationEvent::PeriodicTick)
        | (AutomationTrigger::Time { .. }, AutomationEvent::TimeMatched)
        | (AutomationTrigger::TimeRange { .. }, AutomationEvent::TimeMatched)
        | (AutomationTrigger::WiFiDisconnected, AutomationEvent::WiFiDisconnected) => true,

        (
            AutomationTrigger::BatteryPercentage {
                percentage,
                is_below,
            },
            AutomationEvent::BatteryPercentage { percentage: cur },
        ) => {
            if *is_below {
                cur <= percentage
            } else {
                cur >= percentage
            }
        }
        (
            AutomationTrigger::PowerMode { power_mode_state },
            AutomationEvent::PowerModeChanged { mode },
        ) => power_mode_state == mode,
        (
            AutomationTrigger::ItsMode { its_mode_state },
            AutomationEvent::ItsModeChanged { mode },
        ) => its_mode_state == mode,
        (
            AutomationTrigger::GodModePresetChanged { preset_id },
            AutomationEvent::GodModePresetChanged { preset_id: cur },
        ) => preset_id == cur,
        (
            AutomationTrigger::HybridMode { hybrid_mode_state },
            AutomationEvent::HybridModeChanged { state },
        ) => hybrid_mode_state.eq_ignore_ascii_case(state),
        (AutomationTrigger::WiFiConnected { ssids }, AutomationEvent::WiFiConnected { ssid }) => {
            ssids.is_empty() || ssids.iter().any(|s| s == ssid)
        }
        (
            AutomationTrigger::DeviceConnected { instance_ids },
            AutomationEvent::DeviceChanged {
                instance_id,
                connected: true,
            },
        )
        | (
            AutomationTrigger::DeviceDisconnected { instance_ids },
            AutomationEvent::DeviceChanged {
                instance_id,
                connected: false,
            },
        ) => instance_ids
            .iter()
            .any(|id| id.eq_ignore_ascii_case(instance_id)),
        (
            AutomationTrigger::ProcessesAreRunning { processes },
            AutomationEvent::ProcessChanged {
                name,
                running: true,
            },
        )
        | (
            AutomationTrigger::ProcessesStopRunning { processes },
            AutomationEvent::ProcessChanged {
                name,
                running: false,
            },
        ) => processes.iter().any(|p| p.name.eq_ignore_ascii_case(name)),
        _ => false,
    }
}

pub struct AutomationProcessor {
    store: Mutex<TypedAutomationStore>,
    run_lock: Mutex<()>,
    backend: Arc<dyn AutomationBackend>,
}

impl AutomationProcessor {
    pub fn new(store: TypedAutomationStore, backend: Arc<dyn AutomationBackend>) -> Self {
        Self {
            store: Mutex::new(store),
            run_lock: Mutex::new(()),
            backend,
        }
    }

    pub fn is_enabled(&self) -> bool {
        let guard = match self.store.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        guard.is_enabled
    }

    pub fn set_enabled(&self, enabled: bool) {
        let mut guard = match self.store.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        guard.is_enabled = enabled;
    }

    pub fn pipelines(&self) -> Vec<AutomationPipeline> {
        let guard = match self.store.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        guard.pipelines.clone()
    }

    pub fn reload_pipelines(&self, pipelines: Vec<AutomationPipeline>) {
        let mut guard = match self.store.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        guard.pipelines = pipelines;
    }

    pub fn quick_action_names(&self) -> Vec<String> {
        self.pipelines()
            .into_iter()
            .filter(AutomationPipeline::is_quick_action)
            .filter_map(|p| p.name)
            .collect()
    }

    /// Processes an incoming event respecting exact C# `RunCoreAsync` semantics:
    /// - Skips all pipelines when `!is_enabled`
    /// - Skips Quick Actions (`trigger == None`)
    /// - On `AutomationEvent::Startup`, enforces `run_on_startup || OnStartup` and skips `is_dangerous_on_startup` steps
    /// - Enforces `is_exclusive` (stops evaluating remaining pipelines once a matching pipeline finishes)
    pub fn process_event(&self, event: &AutomationEvent) -> Vec<Uuid> {
        let _run_guard = match self.run_lock.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        let (enabled, pipelines) = {
            let guard = match self.store.lock() {
                Ok(g) => g,
                Err(p) => p.into_inner(),
            };
            (guard.is_enabled, guard.pipelines.clone())
        };
        if !enabled {
            return Vec::new();
        }

        let is_startup = matches!(event, AutomationEvent::Startup);
        let mut executed = Vec::new();

        for pipeline in &pipelines {
            let Some(ref trigger) = pipeline.trigger else {
                continue;
            };
            if is_startup {
                if !pipeline.run_on_startup && !matches!(trigger, AutomationTrigger::OnStartup) {
                    continue;
                }
            } else if !trigger_matches(trigger, event) {
                continue;
            }

            let mut ctx = AutomationContext {
                is_startup,
                last_run_output: None,
            };
            if let Err(err) = self.execute_pipeline(pipeline, &pipelines, &mut ctx) {
                tracing::warn!("Pipeline {} failed: {err}", pipeline.id);
            }
            executed.push(pipeline.id);

            if pipeline.is_exclusive {
                break;
            }
        }

        executed
    }

    /// Manually runs a Quick Action by exact name (bypassing `is_enabled`, matching `IpcServer.cs`).
    pub fn run_quick_action_by_name(
        &self,
        name: &str,
    ) -> Result<AutomationContext, AutomationError> {
        let _run_guard = match self.run_lock.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        let pipelines = self.pipelines();
        let target = pipelines
            .iter()
            .find(|p| p.is_quick_action() && p.name.as_deref() == Some(name))
            .cloned()
            .ok_or_else(|| {
                AutomationError::PipelineNotFound(format!("Quick Action \"{name}\" not found"))
            })?;

        let mut ctx = AutomationContext::default();
        self.execute_pipeline(&target, &pipelines, &mut ctx)?;
        Ok(ctx)
    }

    pub fn run_quick_action_by_id(&self, id: Uuid) -> Result<AutomationContext, AutomationError> {
        let _run_guard = match self.run_lock.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        let pipelines = self.pipelines();
        let target = pipelines
            .iter()
            .find(|p| p.is_quick_action() && p.id == id)
            .cloned()
            .ok_or_else(|| AutomationError::PipelineNotFound(id.to_string()))?;

        let mut ctx = AutomationContext::default();
        self.execute_pipeline(&target, &pipelines, &mut ctx)?;
        Ok(ctx)
    }

    fn execute_pipeline(
        &self,
        pipeline: &AutomationPipeline,
        all_pipelines: &[AutomationPipeline],
        ctx: &mut AutomationContext,
    ) -> Result<(), AutomationError> {
        let mut visited = HashSet::new();
        visited.insert(pipeline.id);
        let expanded = expand_steps(&pipeline.steps, all_pipelines, &mut visited);

        let mut first_err: Option<AutomationError> = None;
        for step in &expanded {
            if ctx.is_startup && step.is_dangerous_on_startup() {
                tracing::debug!("Skipping dangerous startup step: {step:?}");
                continue;
            }
            if let Err(err) = self.execute_step(step, ctx) {
                tracing::warn!("Step failed: {err}");
                if first_err.is_none() {
                    first_err = Some(err);
                }
            }
        }

        if let Some(err) = first_err {
            Err(err)
        } else {
            Ok(())
        }
    }

    fn execute_step(
        &self,
        step: &AutomationStep,
        ctx: &mut AutomationContext,
    ) -> Result<(), AutomationError> {
        let b = self.backend.as_ref();
        match step {
            AutomationStep::PowerMode { state } => b
                .set_feature("power-mode", power_mode_cli(*state))
                .map_err(|m| step_err("PowerMode", m)),
            AutomationStep::AlwaysOnUsb { state } => b
                .set_feature("always-on-usb", state)
                .map_err(|m| step_err("AlwaysOnUsb", m)),
            AutomationStep::Battery { state } => b
                .set_feature("battery", state)
                .map_err(|m| step_err("Battery", m)),
            AutomationStep::BatteryNightCharge { state } => b
                .set_feature("battery-night-charge", state)
                .map_err(|m| step_err("BatteryNightCharge", m)),
            AutomationStep::FlipToStart { state } => b
                .set_feature("flip-to-start", state)
                .map_err(|m| step_err("FlipToStart", m)),
            AutomationStep::FnLock { state } => b
                .set_feature("fn-lock", state)
                .map_err(|m| step_err("FnLock", m)),
            AutomationStep::Hdr { state } => {
                b.set_feature("hdr", state).map_err(|m| step_err("HDR", m))
            }
            AutomationStep::HybridMode { state } => b
                .set_feature("hybrid-mode", state)
                .map_err(|m| step_err("HybridMode", m)),
            AutomationStep::InstantBoot { state } => b
                .set_feature("instant-boot", state)
                .map_err(|m| step_err("InstantBoot", m)),
            AutomationStep::Microphone { state } => b
                .set_feature("microphone", state)
                .map_err(|m| step_err("Microphone", m)),
            AutomationStep::OneLevelWhiteKeyboardBacklight { state } => b
                .set_feature("one-level-white-keyboard-backlight", state)
                .map_err(|m| step_err("OneLevelWhiteKB", m)),
            AutomationStep::OverDrive { state } => b
                .set_feature("over-drive", state)
                .map_err(|m| step_err("OverDrive", m)),
            AutomationStep::PanelLogoBacklight { state } => b
                .set_feature("panel-logo-backlight", state)
                .map_err(|m| step_err("PanelLogoBacklight", m)),
            AutomationStep::PortsBacklight { state } => b
                .set_feature("ports-backlight", state)
                .map_err(|m| step_err("PortsBacklight", m)),
            AutomationStep::RefreshRate { state } => b
                .set_feature("refresh-rate", &state.frequency.to_string())
                .map_err(|m| step_err("RefreshRate", m)),
            AutomationStep::Resolution { state } => b
                .set_feature("resolution", &format!("{}x{}", state.width, state.height))
                .map_err(|m| step_err("Resolution", m)),
            AutomationStep::Speaker { state } => b
                .set_feature("speaker", state)
                .map_err(|m| step_err("Speaker", m)),
            AutomationStep::SpeakerVolume { volume } => b
                .set_speaker_volume(*volume)
                .map_err(|m| step_err("SpeakerVolume", m)),
            AutomationStep::TouchpadLock { state } => b
                .set_feature("touchpad-lock", state)
                .map_err(|m| step_err("TouchpadLock", m)),
            AutomationStep::WhiteKeyboardBacklight { state } => b
                .set_feature("white-keyboard-backlight", state)
                .map_err(|m| step_err("WhiteKeyboardBacklight", m)),
            AutomationStep::WinKey { state } => b
                .set_feature("win-key", state)
                .map_err(|m| step_err("WinKey", m)),
            AutomationStep::DisplayBrightness { brightness } => b
                .set_display_brightness(*brightness)
                .map_err(|m| step_err("DisplayBrightness", m)),
            AutomationStep::DpiScale { state } => b
                .set_dpi_scale(state.scale)
                .map_err(|m| step_err("DpiScale", m)),
            AutomationStep::AutoColorManagement { state } => b
                .set_acm(state.eq_ignore_ascii_case("on"))
                .map_err(|m| step_err("AutoColorManagement", m)),
            AutomationStep::WiFi { state } => b.set_wifi(*state).map_err(|m| step_err("WiFi", m)),
            AutomationStep::Macro { state } => b
                .set_macro_enabled(*state)
                .map_err(|m| step_err("Macro", m)),
            AutomationStep::RgbKeyboardBacklight { state } => b
                .set_rgb_preset(*state)
                .map_err(|m| step_err("RGBKeyboardBacklight", m)),
            AutomationStep::SpectrumProfile { state } => b
                .set_spectrum_profile(*state)
                .map_err(|m| step_err("SpectrumProfile", m)),
            AutomationStep::SpectrumBrightness { state } => b
                .set_spectrum_brightness(*state)
                .map_err(|m| step_err("SpectrumBrightness", m)),
            AutomationStep::FanMaxSpeed { state } => b
                .set_fan_max_speed(*state)
                .map_err(|m| step_err("FanMaxSpeed", m)),
            AutomationStep::TurnOffMonitors => {
                b.turn_off_monitors();
                Ok(())
            }
            AutomationStep::ShowApp => {
                b.show_app();
                Ok(())
            }
            AutomationStep::Osd { state } => {
                b.toggle_osd(*state);
                Ok(())
            }
            AutomationStep::Delay { state } => {
                if state.delay_seconds > 0 {
                    std::thread::sleep(Duration::from_secs(state.delay_seconds as u64));
                }
                Ok(())
            }
            AutomationStep::Notification {
                text,
                icon_override,
                color_override,
                text_color_override,
                position_override,
                duration_override,
            } => {
                let raw = text.as_deref().unwrap_or_default();
                let rendered = if let Some(ref run_out) = ctx.last_run_output {
                    raw.replace("$RUN_OUTPUT$", run_out)
                } else {
                    raw.to_string()
                };
                let overrides = Some(NotificationOverrides {
                    icon_override: *icon_override,
                    color_override: *color_override,
                    text_color_override: *text_color_override,
                    position_override: *position_override,
                    duration_override: *duration_override,
                });
                b.notify(&rendered, overrides);
                Ok(())
            }
            AutomationStep::PlutoScript {
                name,
                source,
                timeout_ms,
            } => {
                let cfg = SandboxConfig {
                    timeout_ms: (*timeout_ms).clamp(100, 30_000),
                    ..SandboxConfig::default()
                };
                let host = PlutoBackendHost { backend: b };
                let mut vm = PlutoVm::new(host, cfg)?;
                let chunk = name.as_deref().unwrap_or("=automation_step");
                let out = vm.eval(chunk, source)?;
                let combined = match (out.return_value, out.stdout.is_empty()) {
                    (Some(ret), _) => Some(ret),
                    (None, false) => Some(out.stdout.join("\n")),
                    (None, true) => None,
                };
                if combined.is_some() {
                    ctx.last_run_output = combined;
                }
                Ok(())
            }
            AutomationStep::Run {
                script_path,
                script_arguments,
                run_silently,
                wait_until_finished,
                ..
            } => {
                let Some(exe) = script_path.as_deref().filter(|s| !s.trim().is_empty()) else {
                    return Err(step_err("Run", "script path is empty".to_string()));
                };
                let mut cmd = std::process::Command::new(exe);
                #[cfg(windows)]
                if *run_silently {
                    use std::os::windows::process::CommandExt;
                    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                    cmd.creation_flags(CREATE_NO_WINDOW);
                }
                if let Some(args) = script_arguments.as_deref().filter(|s| !s.trim().is_empty()) {
                    let rendered = if let Some(ref last) = ctx.last_run_output {
                        args.replace("$RUN_OUTPUT$", last)
                    } else {
                        args.to_string()
                    };
                    for part in rendered.split_whitespace() {
                        cmd.arg(part);
                    }
                }
                if *wait_until_finished {
                    let out = cmd.output().map_err(|e| step_err("Run", e.to_string()))?;
                    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    if !stdout.is_empty() {
                        ctx.last_run_output = Some(stdout);
                    }
                } else {
                    cmd.spawn().map_err(|e| step_err("Run", e.to_string()))?;
                }
                Ok(())
            }
            AutomationStep::QuickAction { .. } => Ok(()),
            AutomationStep::AiEngine { .. }
            | AutomationStep::AirplaneMode { .. }
            | AutomationStep::CloseApp
            | AutomationStep::CycleGodModePreset
            | AutomationStep::DeactivateGpu { .. }
            | AutomationStep::GodModePreset { .. }
            | AutomationStep::HardwareSensors { .. }
            | AutomationStep::ItsMode { .. }
            | AutomationStep::OsdLockPosition { .. }
            | AutomationStep::OverclockDiscreteGpu { .. }
            | AutomationStep::PlaySound { .. }
            | AutomationStep::SpectrumImportProfile { .. } => Err(step_err(
                "AutomationStep",
                format!("step not yet implemented in pure-Rust backend: {step:?}"),
            )),
        }
    }
}

fn expand_steps(
    steps: &[AutomationStep],
    all_pipelines: &[AutomationPipeline],
    visited: &mut HashSet<Uuid>,
) -> Vec<AutomationStep> {
    let mut out = Vec::with_capacity(steps.len());
    for step in steps {
        if let AutomationStep::QuickAction {
            pipeline_id: Some(ref_id),
        } = step
        {
            if visited.insert(*ref_id)
                && let Some(qa) = all_pipelines
                    .iter()
                    .find(|p| p.id == *ref_id && p.is_quick_action())
            {
                out.extend(expand_steps(&qa.steps, all_pipelines, visited));
            }
            continue;
        }
        out.push(step.clone());
    }
    out
}

fn step_err(step: &str, message: String) -> AutomationError {
    AutomationError::StepFailed {
        step: step.to_string(),
        message,
    }
}

fn power_mode_cli(mode: PowerModeState) -> &'static str {
    match mode {
        PowerModeState::Quiet => "quiet",
        PowerModeState::Balance => "balance",
        PowerModeState::Performance => "performance",
        PowerModeState::Extreme => "extreme",
        PowerModeState::GodMode => "godmode",
    }
}
