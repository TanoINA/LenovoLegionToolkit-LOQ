//! Application backend host for `llt-ui`: wires all settings (`FILE_*` parity with C#),
//! file logging, localization (29 locales), hardware controllers, sensors, GPU/OC,
//! dGPU keep-awake, RGB/Spectrum, live Win32 Macro hooks, Automation, Pluto scripting,
//! live `.pluto` plugins (`LoadedPlugin`), and the Named Pipe IPC server (`LenovoLegionToolkit-IPC-0`).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use llt_automation::ipc_server::FullIpcHandler;
use llt_automation::processor::{AutomationEvent, AutomationProcessor, LiveAutomationBackend};
use llt_automation::schema::{AutomationPipeline, AutomationStep, TypedAutomationStore};
use llt_core::flags::AppFlags;
use llt_core::folders::AppFolders;
use llt_core::i18n::LocalizationCatalog;
use llt_core::logging::LltLogger;
use llt_core::messaging::{AppMessage, EventBus};
use llt_core::settings::schemas::{
    AmdOverclockingSettingsStore, ApplicationSettingsStore, FILE_AMD_OC, FILE_APPLICATION,
    FILE_AUTOMATION, FILE_GOD_MODE, FILE_GPU_OC, FILE_HARDWARE_SENSORS, FILE_INTEGRATIONS,
    FILE_LAMP_ARRAY, FILE_MACRO, FILE_OSD, FILE_RGB_KEYBOARD, FILE_SPECTRUM_KEYBOARD,
    GPUOverclockSettingsStore, GodModeSettingsStore, HardwareSensorSettingsStore,
    IntegrationsSettingsStore, LampArraySettingsStore, MacroSettingsStore, OsdSettingsStore,
    RGBKeyboardSettingsStore, SpectrumKeyboardSettingsStore,
};
use llt_core::settings::store::SettingsStore;
use llt_core::settings::types::{
    GPUOverclockInfo, LampEffectType, PStatePinMode, RGBColor, RGBKeyboardBacklightBrightness,
    RGBKeyboardBacklightEffect, RGBKeyboardBacklightPreset, RGBKeyboardBacklightPresetDescription,
    RGBKeyboardBacklightSpeed, StepperValue,
};
use llt_hw::autorun::{self, AutorunState};
use llt_hw::battery::{BatteryReader, BatterySnapshot};
use llt_hw::compatibility::{self, MachineInformation};
use llt_hw::dgpu::DgpuAwakeManager;
use llt_hw::display;
use llt_hw::drivers::DriverHub;
use llt_hw::god_mode;
use llt_hw::ipc_bridge::HardwareIpcHandler;
use llt_ipc::{IpcHandler, IpcOperation, IpcRequest, IpcServer, IpcServerHandle, PIPE_NAME};
use llt_macro::MacroController;
use llt_macro::hook::MacroHookRuntime;
use llt_pluto::plugin::{LoadedPlugin, discover_plugin_dirs};
use llt_pluto::{PlutoVm, SandboxConfig, ScriptHost};
use llt_rgb::four_zone::FourZoneRgbController;
use llt_rgb::spectrum::SpectrumController;
use llt_sensors::{
    FpsData, FpsSensorController, GPUState, GPUStatus, GpuController, GpuOverclockController,
    HardwareSensorSnapshot, HardwareUpdateScope, PawnIOHelper, PawnIOState, SensorsController,
    SensorsData, SensorsGroupController,
};
use tracing::{info, warn};
use uuid::Uuid;

use crate::models::{FanCurveModel, HardwareHydration, UiStrings};

#[derive(Debug, Clone)]
pub struct TelemetryBundle {
    pub sensors: SensorsData,
    pub hw_snapshot: HardwareSensorSnapshot,
    pub gpu_status: GPUStatus,
    pub fps: FpsData,
    pub battery: Option<BatterySnapshot>,
    pub pawnio_state: PawnIOState,
}

#[derive(Debug, Clone)]
pub struct ScriptRunReport {
    pub ok: bool,
    pub output: String,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone)]
pub struct PluginSummary {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub permissions: String,
    pub status: String,
}

#[derive(Debug, Clone, Copy)]
pub struct GodModeSlidersInput {
    pub cpu_long_w: i32,
    pub cpu_short_w: i32,
    pub cpu_temp_c: i32,
    pub gpu_boost_w: i32,
    pub fan_full_speed: bool,
}

/// Live `ScriptHost` bridging interactive Pluto Script Console & `.pluto` plugins to `llt-hw` / `llt-automation`.
pub struct UiPlutoHost {
    hw: Arc<HardwareIpcHandler>,
    automation: Arc<AutomationProcessor>,
    bus: EventBus,
    logs: Vec<String>,
}

impl UiPlutoHost {
    pub fn new(
        hw: Arc<HardwareIpcHandler>,
        automation: Arc<AutomationProcessor>,
        bus: EventBus,
    ) -> Self {
        Self {
            hw,
            automation,
            bus,
            logs: Vec::new(),
        }
    }
}

impl ScriptHost for UiPlutoHost {
    fn version(&self) -> String {
        env!("CARGO_PKG_VERSION").to_string()
    }

    fn log(&mut self, message: &str) {
        self.logs.push(message.to_string());
    }

    fn get_feature(&mut self, name: &str) -> Result<String, String> {
        let req = IpcRequest::with_name(IpcOperation::GetFeatureValue, name);
        self.hw.handle(&req).map(|v| v.unwrap_or_default())
    }

    fn set_feature(&mut self, name: &str, value: &str) -> Result<(), String> {
        let req = IpcRequest::with_name_value(
            IpcOperation::SetFeatureValue,
            name,
            Some(value.to_string()),
        );
        self.hw.handle(&req).map(|_| ())
    }

    fn run_action(&mut self, name: &str) -> Result<(), String> {
        self.automation
            .run_quick_action_by_name(name)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn notify(&mut self, title: &str, body: &str) -> Result<(), String> {
        let text = if body.is_empty() {
            title.to_string()
        } else {
            format!("{title}: {body}")
        };
        self.bus.publish(AppMessage::Notification {
            kind: llt_core::settings::types::NotificationType::AutomationNotification,
            args: vec![text],
            overrides: None,
        });
        Ok(())
    }
}

pub struct AppState {
    pub folders: AppFolders,
    pub flags: AppFlags,
    pub logger: LltLogger,
    pub bus: EventBus,
    pub catalog: Mutex<LocalizationCatalog>,

    // Settings stores (100% compatible with `%LOCALAPPDATA%\LenovoLegionToolkit\*.json`)
    pub app_settings: SettingsStore<ApplicationSettingsStore>,
    pub god_mode_settings: SettingsStore<GodModeSettingsStore>,
    pub amd_oc_settings: SettingsStore<AmdOverclockingSettingsStore>,
    pub hw_sensor_settings: SettingsStore<HardwareSensorSettingsStore>,
    pub osd_settings: SettingsStore<OsdSettingsStore>,
    pub integrations_settings: SettingsStore<IntegrationsSettingsStore>,
    pub macro_settings: SettingsStore<MacroSettingsStore>,
    pub rgb_settings: Arc<SettingsStore<RGBKeyboardSettingsStore>>,
    pub spectrum_settings: SettingsStore<SpectrumKeyboardSettingsStore>,
    pub lamp_array_settings: SettingsStore<LampArraySettingsStore>,
    pub automation_path: PathBuf,

    // Hardware & engine controllers
    pub drivers: Arc<DriverHub>,
    pub battery: BatteryReader,
    pub hw_ipc: Arc<HardwareIpcHandler>,
    pub macros: Arc<MacroController>,
    pub macro_hooks: MacroHookRuntime,
    pub automation: Arc<AutomationProcessor>,
    pub gpu_controller: GpuController,
    pub gpu_oc: GpuOverclockController,
    pub dgpu_awake: DgpuAwakeManager,
    pub sensors: Arc<SensorsController>,
    pub sensors_group: SensorsGroupController,
    pub fps_controller: FpsSensorController,
    pub machine_info: Option<MachineInformation>,

    // Active background services & live state
    ipc_server: Mutex<Option<IpcServerHandle>>,
    fan_curve: Mutex<FanCurveModel>,
    plugins: Mutex<Vec<PluginSummary>>,
    loaded_plugins: Mutex<Vec<LoadedPlugin<UiPlutoHost>>>,
}

impl AppState {
    pub fn bootstrap(args: &[String]) -> Result<Arc<Self>, String> {
        let folders = AppFolders::resolve()
            .or_else(|_| {
                AppFolders::with_app_data(std::env::temp_dir().join("LenovoLegionToolkit"))
            })
            .map_err(|e| format!("Failed to resolve AppData folder: {e}"))?;
        let flags = AppFlags::load(args, &folders);
        let bus = EventBus::new(128);

        // Load all 29 locales from installed Resources/ or repository `.resx` directories.
        let mut catalog = LocalizationCatalog::new();
        let resx_candidates = discover_resx_dirs();
        let refs: Vec<&std::path::Path> = resx_candidates.iter().map(PathBuf::as_path).collect();
        if let Ok(count) = catalog.load_resx_directories(&refs) {
            info!("Loaded {} .resx localization files", count);
        }
        let saved_locale =
            LocalizationCatalog::load_saved_locale(&folders).unwrap_or_else(|| "en".to_string());
        catalog.set_active_locale(&saved_locale);

        let app_settings =
            SettingsStore::<ApplicationSettingsStore>::new(&folders, FILE_APPLICATION);
        let god_mode_settings = SettingsStore::<GodModeSettingsStore>::new(&folders, FILE_GOD_MODE);
        let amd_oc_settings =
            SettingsStore::<AmdOverclockingSettingsStore>::new(&folders, FILE_AMD_OC);
        let gpu_oc_settings =
            SettingsStore::<GPUOverclockSettingsStore>::new(&folders, FILE_GPU_OC);
        let hw_sensor_settings =
            SettingsStore::<HardwareSensorSettingsStore>::new(&folders, FILE_HARDWARE_SENSORS);
        let osd_settings = SettingsStore::<OsdSettingsStore>::new(&folders, FILE_OSD);
        let integrations_settings =
            SettingsStore::<IntegrationsSettingsStore>::new(&folders, FILE_INTEGRATIONS);
        let macro_settings = SettingsStore::<MacroSettingsStore>::new(&folders, FILE_MACRO);
        let rgb_settings = Arc::new(SettingsStore::<RGBKeyboardSettingsStore>::new(
            &folders,
            FILE_RGB_KEYBOARD,
        ));
        let spectrum_settings =
            SettingsStore::<SpectrumKeyboardSettingsStore>::new(&folders, FILE_SPECTRUM_KEYBOARD);
        let lamp_array_settings =
            SettingsStore::<LampArraySettingsStore>::new(&folders, FILE_LAMP_ARRAY);

        let trace_on = flags.is_trace_enabled || app_settings.get().enable_logging;
        let logger = LltLogger::new(&folders, trace_on);
        logger.trace(
            file!(),
            line!(),
            "AppState::bootstrap",
            "Starting Lenovo Legion Toolkit (Rust + Pluto)",
        );

        let automation_path = folders.file_in_app_data(FILE_AUTOMATION);
        let automation_store: TypedAutomationStore = std::fs::read_to_string(&automation_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        let drivers = Arc::new(DriverHub::default());
        let machine_info = compatibility::probe_machine_information(&drivers).ok();
        let hw_ipc = Arc::new(HardwareIpcHandler::with_machine(
            Arc::clone(&drivers),
            machine_info.clone(),
        ));
        let macros = Arc::new(MacroController::new(macro_settings.get()));
        let macro_hooks = MacroHookRuntime::start(Arc::clone(&macros));

        let backend = Arc::new(
            LiveAutomationBackend::new(Arc::clone(&hw_ipc), Arc::clone(&macros), bus.clone())
                .with_rgb_store(Arc::clone(&rgb_settings)),
        );
        let automation = Arc::new(AutomationProcessor::new(automation_store, backend));

        let sensors = Arc::new(SensorsController::new());
        sensors.prepare();
        let sensors_group = SensorsGroupController::new(Arc::clone(&sensors));
        let gpu_oc = GpuOverclockController::new(gpu_oc_settings);
        let dgpu_awake = DgpuAwakeManager::default();
        if app_settings.get().keep_dgpu_awake {
            let _ = dgpu_awake.set_keep_awake(true);
        }

        // Initialize fan curve from active GodMode preset if present.
        let initial_curve = {
            let gm = god_mode_settings.get();
            gm.presets
                .get(&gm.active_preset_id)
                .and_then(|p| p.fan_table.as_ref())
                .map(FanCurveModel::from_fan_table)
                .unwrap_or_default()
        };

        let state = Arc::new(Self {
            folders,
            flags,
            logger,
            bus,
            catalog: Mutex::new(catalog),
            app_settings,
            god_mode_settings,
            amd_oc_settings,
            hw_sensor_settings,
            osd_settings,
            integrations_settings,
            macro_settings,
            rgb_settings,
            spectrum_settings,
            lamp_array_settings,
            automation_path,
            drivers,
            battery: BatteryReader::default(),
            hw_ipc,
            macros,
            macro_hooks,
            automation,
            gpu_controller: GpuController::new(),
            gpu_oc,
            dgpu_awake,
            sensors,
            sensors_group,
            fps_controller: FpsSensorController::new(None),
            machine_info,
            ipc_server: Mutex::new(None),
            fan_curve: Mutex::new(initial_curve),
            plugins: Mutex::new(Vec::new()),
            loaded_plugins: Mutex::new(Vec::new()),
        });

        state.reload_plugins();
        if state.integrations_settings.get().cli {
            state.start_ipc_server();
        }
        let _ = state.automation.process_event(&AutomationEvent::Startup);
        Ok(state)
    }

    pub fn ui_strings(&self, locale_override: Option<&str>) -> UiStrings {
        let mut guard = match self.catalog.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        let target = locale_override
            .map(str::to_string)
            .unwrap_or_else(|| guard.active_locale().to_string());
        UiStrings::from_catalog(&mut guard, &target)
    }

    pub fn set_language(&self, locale: &str) -> UiStrings {
        let _ = LocalizationCatalog::save_locale(&self.folders, locale);
        self.ui_strings(Some(locale))
    }

    pub fn start_ipc_server(&self) {
        let Ok(mut slot) = self.ipc_server.lock() else {
            return;
        };
        if slot.is_some() {
            return;
        }
        let handler = Arc::new(FullIpcHandler::new(
            Arc::clone(&self.hw_ipc),
            Arc::clone(&self.automation),
            Arc::clone(&self.rgb_settings),
            self.bus.clone(),
        ));
        match IpcServer::start(PIPE_NAME, handler) {
            Ok(handle) => {
                info!("Started Named Pipe IPC server on {}", PIPE_NAME);
                *slot = Some(handle);
            }
            Err(err) => {
                warn!("Failed to start IPC server: {}", err);
            }
        }
    }

    pub fn stop_ipc_server(&self) {
        if let Ok(mut slot) = self.ipc_server.lock()
            && let Some(handle) = slot.take()
        {
            handle.stop_and_join();
            info!("Stopped Named Pipe IPC server");
        }
    }

    pub fn is_ipc_running(&self) -> bool {
        self.ipc_server.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    pub fn get_feature(&self, name: &str) -> Result<String, String> {
        let req = IpcRequest::with_name(IpcOperation::GetFeatureValue, name);
        self.hw_ipc.handle(&req).map(|v| v.unwrap_or_default())
    }

    pub fn set_feature(&self, name: &str, value: &str) -> Result<(), String> {
        let req = IpcRequest::with_name_value(
            IpcOperation::SetFeatureValue,
            name,
            Some(value.to_string()),
        );
        self.hw_ipc.handle(&req).map(|_| ())
    }

    /// Reads real hardware values for every Dashboard, Keyboard, and Settings control.
    /// Designed to run on a background worker thread at startup so the GUI opens instantaneously.
    pub fn hydrate_hardware_state(&self) -> HardwareHydration {
        let mut h = HardwareHydration::default();

        if let Ok(pm) = self.get_feature("power-mode") {
            h.power_mode_idx = match pm.trim().to_ascii_lowercase().as_str() {
                "quiet" => 0,
                "balance" => 1,
                "performance" => 2,
                "extreme" => 3,
                "godmode" => 4,
                _ => 1,
            };
        }
        if let Ok(bm) = self.get_feature("battery") {
            h.battery_mode_idx = match bm.trim().to_ascii_lowercase().as_str() {
                "conservation" => 0,
                "normal" => 1,
                "rapidcharge" => 2,
                _ => 1,
            };
        }
        if let Ok(usb) = self.get_feature("always-on-usb") {
            h.always_on_usb_idx = match usb.trim().to_ascii_lowercase().as_str() {
                "off" => 0,
                "onwhensleeping" => 1,
                "onalways" => 2,
                _ => 0,
            };
        }
        if let Ok(hm) = self.get_feature("hybrid-mode") {
            h.hybrid_mode_idx = match hm.trim().to_ascii_lowercase().as_str() {
                "on" => 0,
                "onigpuonly" => 1,
                "onauto" => 2,
                "off" => 3,
                _ => 0,
            };
        }
        if let Ok(v) = self.get_feature("hdr") {
            h.hdr_on = v.eq_ignore_ascii_case("on");
        }
        if let Ok(v) = self.get_feature("over-drive") {
            h.over_drive_on = v.eq_ignore_ascii_case("on");
        }
        if let Ok(v) = self.get_feature("microphone") {
            h.mic_on = v.eq_ignore_ascii_case("on");
        }
        if let Ok(v) = self.get_feature("touchpad-lock") {
            h.touchpad_locked = v.eq_ignore_ascii_case("on");
        }
        if let Ok(v) = self.get_feature("fn-lock") {
            h.fn_locked = v.eq_ignore_ascii_case("on");
        }
        if let Ok(v) = self.get_feature("win-key") {
            h.win_key_locked = v.eq_ignore_ascii_case("on");
        }
        if let Ok(v) = self.get_feature("white-keyboard-backlight") {
            h.white_kb_idx = match v.trim().to_ascii_lowercase().as_str() {
                "low" => 1,
                "high" => 2,
                _ => 0,
            };
        }

        if let Ok(disp) = display::get_internal_display() {
            if let Ok(supported) = display::get_supported_resolutions(&disp)
                && !supported.is_empty()
            {
                h.resolutions = supported
                    .iter()
                    .map(|r| format!("{}x{}", r.width, r.height))
                    .collect();
                if let Some(pos) = supported
                    .iter()
                    .position(|r| r.width == disp.width && r.height == disp.height)
                {
                    h.selected_res_idx = pos as i32;
                }
            }
            if let Ok(rates) = display::get_supported_refresh_rates(&disp)
                && !rates.is_empty()
            {
                h.refresh_rates = rates.iter().map(|r| format!("{r} Hz")).collect();
                if let Some(pos) = rates.iter().position(|&r| r == disp.refresh_rate_hz) {
                    h.selected_rr_idx = pos as i32;
                }
            }
            if let Ok((current_dpi, supported_dpi)) = display::get_dpi_scale(&disp)
                && !supported_dpi.is_empty()
            {
                h.dpi_scales = supported_dpi.iter().map(|s| format!("{s}%")).collect();
                if let Some(pos) = supported_dpi.iter().position(|&s| s == current_dpi) {
                    h.selected_dpi_idx = pos as i32;
                }
            }
            if let Ok(adv) = display::get_advanced_color_status(&disp) {
                h.acm_on = adv.acm_enabled;
            }
        }

        if let Ok(ar) = autorun::get_state() {
            h.autorun_idx = match ar {
                AutorunState::Disabled => 0,
                AutorunState::Enabled => 1,
                AutorunState::EnabledDelayed => 2,
            };
        }

        if let Some(ref mi) = self.machine_info {
            h.machine_type = mi.machine_type.clone();
        }
        h.four_zone_supported = FourZoneRgbController::is_supported();
        h.spectrum_supported = SpectrumController::is_supported();
        h
    }

    pub fn poll_telemetry(&self) -> TelemetryBundle {
        let app = self.app_settings.get();
        let hw_cfg = self.hw_sensor_settings.get();
        let gpu_status =
            self.gpu_controller
                .refresh(false, false, app.locked_pstate_id, app.pstate_pin_mode);
        let should_keep_dgpu_asleep = !app.keep_dgpu_awake
            && matches!(
                gpu_status.state,
                GPUState::Inactive | GPUState::PoweredOff | GPUState::NvidiaGpuNotFound
            );

        let sensors = self
            .sensors
            .get_data(should_keep_dgpu_asleep, gpu_status.state);
        let battery = self.battery.read(&self.drivers).ok();
        let hw_snapshot = self.sensors_group.update_with_precomputed(
            true,
            HardwareUpdateScope::ALL,
            &hw_cfg,
            should_keep_dgpu_asleep,
            gpu_status.state,
            Some(&sensors),
            battery.as_ref(),
        );
        let fps = self.fps_controller.current_data();
        let pawnio_state = PawnIOHelper::get_state();

        TelemetryBundle {
            sensors,
            hw_snapshot,
            gpu_status,
            fps,
            battery,
            pawnio_state,
        }
    }

    pub fn apply_4zone_rgb(
        &self,
        preset_idx: i32,
        effect_idx: i32,
        speed_idx: i32,
        brightness_idx: i32,
        zones: [RGBColor; 4],
    ) -> Result<(), String> {
        let preset = match preset_idx {
            1 => RGBKeyboardBacklightPreset::One,
            2 => RGBKeyboardBacklightPreset::Two,
            3 => RGBKeyboardBacklightPreset::Three,
            4 => RGBKeyboardBacklightPreset::Four,
            _ => RGBKeyboardBacklightPreset::Off,
        };
        let effect = match effect_idx {
            1 => RGBKeyboardBacklightEffect::Breath,
            2 => RGBKeyboardBacklightEffect::Smooth,
            3 => RGBKeyboardBacklightEffect::WaveRTL,
            4 => RGBKeyboardBacklightEffect::WaveLTR,
            _ => RGBKeyboardBacklightEffect::Static,
        };
        let speed = match speed_idx {
            1 => RGBKeyboardBacklightSpeed::Slow,
            2 => RGBKeyboardBacklightSpeed::Fast,
            3 => RGBKeyboardBacklightSpeed::Fastest,
            _ => RGBKeyboardBacklightSpeed::Slowest,
        };
        let brightness = if brightness_idx > 0 {
            RGBKeyboardBacklightBrightness::High
        } else {
            RGBKeyboardBacklightBrightness::Low
        };

        let mut st = self.rgb_settings.get();
        st.state.selected_preset = preset;
        let desc = RGBKeyboardBacklightPresetDescription {
            effect,
            speed,
            brightness,
            zone1: zones[0],
            zone2: zones[1],
            zone3: zones[2],
            zone4: zones[3],
        };
        st.state.presets.insert(preset, desc);
        self.rgb_settings.set(st.clone());
        let _ = self.rgb_settings.synchronize();

        if FourZoneRgbController::is_supported() {
            FourZoneRgbController::set_light_control_owner(true).map_err(|e| e.to_string())?;
            FourZoneRgbController::apply_state(&st.state).map_err(|e| e.to_string())?;
        }
        self.bus.publish(AppMessage::RgbKeyboardBacklightChanged);
        Ok(())
    }

    pub fn set_spectrum_profile_and_brightness(
        &self,
        profile: i32,
        brightness: i32,
    ) -> Result<(), String> {
        SpectrumController::set_profile(profile).map_err(|e| e.to_string())?;
        SpectrumController::set_brightness(brightness).map_err(|e| e.to_string())?;
        self.bus.publish(AppMessage::SpectrumBacklightChanged);
        Ok(())
    }

    pub fn set_spectrum_brightness_only(&self, brightness: i32) -> Result<(), String> {
        SpectrumController::set_brightness(brightness).map_err(|e| e.to_string())?;
        self.bus.publish(AppMessage::SpectrumBacklightChanged);
        Ok(())
    }

    pub fn save_lamp_array_config(
        &self,
        effect_idx: i32,
        brightness_pct: i32,
        speed_pct: i32,
        smooth: bool,
    ) -> Result<(), String> {
        let effect = match effect_idx {
            0 => LampEffectType::Static,
            1 => LampEffectType::Breathe,
            2 => LampEffectType::Rainbow,
            3 => LampEffectType::Wave,
            4 => LampEffectType::Gradient,
            _ => LampEffectType::Static,
        };
        let mut st = self.lamp_array_settings.get();
        st.default_effect.effect_type = effect;
        st.brightness = (brightness_pct.clamp(0, 100) as f64) / 100.0;
        st.speed = (speed_pct.clamp(1, 100) as f64) / 100.0;
        st.smooth_transition = smooth;
        self.lamp_array_settings.set(st);
        self.lamp_array_settings
            .synchronize()
            .map_err(|e| e.to_string())
    }

    pub fn save_amd_oc_config(
        &self,
        enabled: bool,
        allow_on_battery: bool,
        fmax_mhz: i32,
        all_core_co: i32,
    ) -> Result<(), String> {
        let mut st = self.amd_oc_settings.get();
        st.enabled = enabled;
        st.allow_on_battery = allow_on_battery;
        st.fmax = if fmax_mhz > 0 {
            Some(fmax_mhz as u32)
        } else {
            None
        };
        st.core_values = vec![Some(all_core_co as f64)];
        self.amd_oc_settings.set(st);
        self.amd_oc_settings
            .synchronize()
            .map_err(|e| e.to_string())
    }

    pub fn set_autorun(&self, idx: i32) -> Result<(), String> {
        let target = match idx {
            1 => AutorunState::Enabled,
            2 => AutorunState::EnabledDelayed,
            _ => AutorunState::Disabled,
        };
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        autorun::set_state(target, &exe).map_err(|e| e.to_string())
    }

    pub fn set_display_dpi_scale(&self, scale_pct: u32) -> Result<(), String> {
        let disp = display::get_internal_display().map_err(|e| e.to_string())?;
        display::set_dpi_scale(&disp, scale_pct).map_err(|e| e.to_string())
    }

    pub fn set_display_acm(&self, enabled: bool) -> Result<(), String> {
        let disp = display::get_internal_display().map_err(|e| e.to_string())?;
        display::set_acm_enabled(&disp, enabled).map_err(|e| e.to_string())
    }

    pub fn fan_curve(&self) -> FanCurveModel {
        self.fan_curve.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn set_fan_curve_point(&self, idx: usize, val: u16) -> FanCurveModel {
        let mut guard = match self.fan_curve.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        guard.set_point(idx, val);
        guard.clone()
    }

    pub fn reset_fan_curve(&self) -> FanCurveModel {
        let mut guard = match self.fan_curve.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        guard.reset_default();
        guard.clone()
    }

    pub fn save_and_apply_god_mode(&self, sliders: GodModeSlidersInput) -> Result<String, String> {
        let curve = self.fan_curve();
        let table = curve.to_fan_table();
        let mut gm = self.god_mode_settings.get();
        let preset_id = if gm.active_preset_id.is_nil() {
            let id = Uuid::new_v4();
            gm.active_preset_id = id;
            id
        } else {
            gm.active_preset_id
        };
        let entry = gm.presets.entry(preset_id).or_default();
        if entry.name.is_empty() {
            entry.name = "Custom".to_string();
        }
        entry.cpu_long_term_power_limit = Some(StepperValue {
            value: sliders.cpu_long_w,
            min: 15,
            max: 140,
            step: 1,
            steps: Vec::new(),
            default_value: Some(45),
        });
        entry.cpu_short_term_power_limit = Some(StepperValue {
            value: sliders.cpu_short_w,
            min: 20,
            max: 175,
            step: 1,
            steps: Vec::new(),
            default_value: Some(65),
        });
        entry.cpu_temperature_limit = Some(StepperValue {
            value: sliders.cpu_temp_c,
            min: 70,
            max: 100,
            step: 1,
            steps: Vec::new(),
            default_value: Some(95),
        });
        entry.gpu_power_boost = Some(StepperValue {
            value: sliders.gpu_boost_w,
            min: 0,
            max: 25,
            step: 5,
            steps: Vec::new(),
            default_value: Some(15),
        });
        entry.fan_table = Some(table);
        entry.fan_full_speed = Some(sliders.fan_full_speed);
        let applied_preset = entry.clone();

        self.god_mode_settings.set(gm);
        self.god_mode_settings
            .synchronize()
            .map_err(|e| e.to_string())?;

        if let Some(ref mi) = self.machine_info
            && mi.god_mode_platform.is_some()
        {
            match god_mode::apply_legion_preset(mi, &applied_preset) {
                Ok(()) => Ok("Saved and applied GodMode preset to EC/WMI".to_string()),
                Err(e) => Ok(format!("Saved godmode.json (EC apply skipped: {e})")),
            }
        } else {
            Ok("Saved GodMode preset to godmode.json".to_string())
        }
    }

    pub fn apply_gpu_overclock(
        &self,
        enabled: bool,
        core_mhz: i32,
        mem_mhz: i32,
        voltage_lock_mv: i32,
        voltage_cap_mv: i32,
    ) -> Result<bool, String> {
        let info = GPUOverclockInfo {
            core_delta_mhz: core_mhz,
            memory_delta_mhz: mem_mhz,
            voltage_lock_mv,
            voltage_cap_mv,
        };
        self.gpu_oc.save_state(enabled, info)?;
        Ok(self.gpu_oc.apply_state(true, false, false))
    }

    pub fn apply_pstate(&self, pstate_id: i32, pin_mode: PStatePinMode) -> String {
        let mut st = self.app_settings.get();
        st.locked_pstate_id = pstate_id;
        st.pstate_pin_mode = pin_mode;
        self.app_settings.set(st);
        let _ = self.app_settings.synchronize();
        format!(
            "{:?}",
            GpuController::apply_pstate(pstate_id, pin_mode, false)
        )
    }

    /// Executes user Pluto script in the isolated `llt-pluto` sandbox with live `llt.*` host API.
    pub fn run_pluto_script(&self, source: &str) -> ScriptRunReport {
        let started = Instant::now();
        let host = UiPlutoHost::new(
            Arc::clone(&self.hw_ipc),
            Arc::clone(&self.automation),
            self.bus.clone(),
        );
        let mut vm = match PlutoVm::new(host, SandboxConfig::default()) {
            Ok(vm) => vm,
            Err(err) => {
                return ScriptRunReport {
                    ok: false,
                    output: format!("VM init error: {err}"),
                    elapsed_ms: started.elapsed().as_millis() as u64,
                };
            }
        };
        match vm.eval("=console.pluto", source) {
            Ok(out) => {
                let mut lines = Vec::new();
                for line in out.stdout {
                    lines.push(line);
                }
                for log_line in out.logs {
                    lines.push(format!("[log] {log_line}"));
                }
                if let Some(ret) = out.return_value {
                    lines.push(format!("=> {ret}"));
                }
                if lines.is_empty() {
                    lines.push("(completed with no output)".to_string());
                }
                ScriptRunReport {
                    ok: true,
                    output: lines.join("\n"),
                    elapsed_ms: started.elapsed().as_millis() as u64,
                }
            }
            Err(err) => ScriptRunReport {
                ok: false,
                output: format!("Error: {err}"),
                elapsed_ms: started.elapsed().as_millis() as u64,
            },
        }
    }

    /// Discovers, validates, loads, and runs `on_load()` for `.pluto` plugins in
    /// `%LOCALAPPDATA%\LenovoLegionToolkit\plugins\`.
    pub fn reload_plugins(&self) -> Vec<PluginSummary> {
        if let Ok(mut live) = self.loaded_plugins.lock() {
            for plugin in live.drain(..) {
                let _ = plugin.unload();
            }
        }

        let root = self.folders.plugins_dir();
        let mut summaries = Vec::new();
        let mut active_plugins = Vec::new();

        if let Ok(dirs) = discover_plugin_dirs(&root) {
            for dir in dirs {
                let host = UiPlutoHost::new(
                    Arc::clone(&self.hw_ipc),
                    Arc::clone(&self.automation),
                    self.bus.clone(),
                );
                match LoadedPlugin::load_from_dir(&dir, host, SandboxConfig::default()) {
                    Ok((plugin, _out)) => {
                        let m = plugin.manifest().clone();
                        let perms = m
                            .permissions
                            .iter()
                            .map(|p| format!("{p:?}"))
                            .collect::<Vec<_>>()
                            .join(", ");
                        summaries.push(PluginSummary {
                            id: m.id,
                            name: m.name,
                            version: m.version,
                            author: m.author,
                            description: m.description,
                            permissions: perms,
                            status: "Active".to_string(),
                        });
                        active_plugins.push(plugin);
                    }
                    Err(e) => {
                        summaries.push(PluginSummary {
                            id: dir
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("unknown")
                                .to_string(),
                            name: "Plugin load error".to_string(),
                            version: "-".to_string(),
                            author: "-".to_string(),
                            description: e.to_string(),
                            permissions: String::new(),
                            status: "Error".to_string(),
                        });
                    }
                }
            }
        }
        if let Ok(mut live) = self.loaded_plugins.lock() {
            *live = active_plugins;
        }
        if let Ok(mut guard) = self.plugins.lock() {
            *guard = summaries.clone();
        }
        summaries
    }

    pub fn plugins(&self) -> Vec<PluginSummary> {
        self.plugins.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn add_pluto_quick_action(&self, name: &str, script: &str) -> Result<(), String> {
        let mut pipelines = self.automation.pipelines();
        pipelines.push(AutomationPipeline {
            id: Uuid::new_v4(),
            icon_name: Some("Code24".to_string()),
            name: Some(name.trim().to_string()),
            trigger: None,
            steps: vec![AutomationStep::PlutoScript {
                name: Some(name.trim().to_string()),
                source: script.to_string(),
                timeout_ms: 5000,
            }],
            is_exclusive: true,
            run_on_startup: false,
        });
        self.automation.reload_pipelines(pipelines);
        self.persist_automation()
    }

    pub fn persist_automation(&self) -> Result<(), String> {
        let store = TypedAutomationStore {
            is_enabled: self.automation.is_enabled(),
            pipelines: self.automation.pipelines(),
        };
        let json = serde_json::to_string_pretty(&store).map_err(|e| e.to_string())?;
        llt_core::settings::store::write_text_atomic(&self.automation_path, &json)
            .map_err(|e| e.to_string())
    }

    pub fn persist_macros(&self) {
        self.macro_settings.set(self.macros.snapshot());
        let _ = self.macro_settings.synchronize();
    }

    pub fn shutdown(&self) {
        self.stop_ipc_server();
        self.macro_hooks.stop();
        self.fps_controller.stop_monitoring();
        let _ = self.dgpu_awake.set_keep_awake(false);
        if let Ok(mut live) = self.loaded_plugins.lock() {
            for plugin in live.drain(..) {
                let _ = plugin.unload();
            }
        }
        let _ = FourZoneRgbController::set_light_control_owner(false);
        let _ = self.app_settings.synchronize();
        let _ = self.osd_settings.synchronize();
        let _ = self.integrations_settings.synchronize();
        let _ = self.macro_settings.synchronize();
    }
}

fn discover_resx_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    // 1. Installed layout: `<exe_dir>\Resources\{WPF,Lib,Automation,Macro}` or `<exe_dir>\Resources`
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        let installed_root = exe_dir.join("Resources");
        if installed_root.is_dir() {
            for sub in ["WPF", "Lib", "Automation", "Macro"] {
                let p = installed_root.join(sub);
                if p.is_dir() {
                    dirs.push(p);
                }
            }
            if dirs.is_empty() {
                dirs.push(installed_root);
            }
        }
    }
    if !dirs.is_empty() {
        return dirs;
    }

    // 2. Development repo layout
    let roots = [
        PathBuf::from("."),
        PathBuf::from(".."),
        PathBuf::from("../.."),
    ];
    let subdirs = [
        "LenovoLegionToolkit.WPF/Resources",
        "LenovoLegionToolkit.Lib/Resources",
        "LenovoLegionToolkit.Lib.Automation/Resources",
        "LenovoLegionToolkit.Lib.Macro/Resources",
    ];
    for root in roots {
        for sub in subdirs {
            let p = root.join(sub);
            if p.is_dir() {
                dirs.push(p);
            }
        }
        if !dirs.is_empty() {
            break;
        }
    }
    dirs
}
