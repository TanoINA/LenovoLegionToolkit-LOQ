use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::settings::types::*;

// Exact filenames for all 21 settings files under %LOCALAPPDATA%\LenovoLegionToolkit\
pub const FILE_AMD_OC: &str = "amd_oc.json";
pub const FILE_APPLICATION: &str = "settings.json";
pub const FILE_BALANCE_MODE: &str = "balancemode.json";
pub const FILE_GOD_MODE: &str = "godmode.json";
pub const FILE_GPU_OC: &str = "gpu_oc.json";
pub const FILE_HARDWARE_SENSORS: &str = "hardware_sensors.json";
pub const FILE_INTEGRATIONS: &str = "integrations.json";
pub const FILE_ITS_MODE: &str = "itsmode_settings.json";
pub const FILE_LAMP_ARRAY: &str = "lamp_array.json";
pub const FILE_NOTIFICATION: &str = "notification_settings.json";
pub const FILE_OSD: &str = "osd.json";
pub const FILE_PACKAGE_DOWNLOADER: &str = "package_downloader.json";
pub const FILE_RGB_KEYBOARD: &str = "rgb_keyboard.json";
pub const FILE_SPECIAL_KEY: &str = "special_key.json";
pub const FILE_SPECTRUM_KEYBOARD: &str = "spectrum_keyboard.json";
pub const FILE_SUNRISE_SUNSET: &str = "sunrise_sunset.json";
pub const FILE_UPDATE: &str = "update_settings.json";
pub const FILE_AUTOMATION: &str = "automation.json";
pub const FILE_MACRO: &str = "macro.json";
pub const FILE_DASHBOARD: &str = "dashboard.json";
pub const FILE_SENSOR_DASHBOARD: &str = "sensor_dashboard.json";

/// 1. `amd_oc.json`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AmdOverclockingSettingsStore {
    #[serde(rename = "Enabled")]
    pub enabled: bool,
    #[serde(rename = "AllowOnBattery")]
    pub allow_on_battery: bool,
    #[serde(rename = "AllowInAllPowerModes")]
    pub allow_in_all_power_modes: bool,
    #[serde(rename = "FMax")]
    pub fmax: Option<u32>,
    #[serde(rename = "CoreValues")]
    pub core_values: Vec<Option<f64>>,
    #[serde(rename = "PowerLimit1")]
    pub power_limit_1: Option<i16>,
    #[serde(rename = "PowerLimit2")]
    pub power_limit_2: Option<i16>,
    #[serde(rename = "PowerLimit3")]
    pub power_limit_3: Option<i16>,
    #[serde(rename = "EDCSoc")]
    pub edc_soc: Option<i16>,
    #[serde(rename = "EDCVdd")]
    pub edc_vdd: Option<i16>,
    #[serde(rename = "TDCSoc")]
    pub tdc_soc: Option<i16>,
    #[serde(rename = "TDCVdd")]
    pub tdc_vdd: Option<i16>,
    #[serde(rename = "CurveShapeValues")]
    pub curve_shape_values: Option<BTreeMap<CurveShapeLevel, Vec<i32>>>,
}

impl Default for AmdOverclockingSettingsStore {
    fn default() -> Self {
        Self {
            enabled: false,
            allow_on_battery: false,
            allow_in_all_power_modes: false,
            fmax: None,
            core_values: Vec::new(),
            power_limit_1: None,
            power_limit_2: None,
            power_limit_3: None,
            edc_soc: None,
            edc_vdd: None,
            tdc_soc: None,
            tdc_vdd: None,
            curve_shape_values: Some(BTreeMap::new()),
        }
    }
}

/// Nested in `settings.json`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameDetectionSettings {
    #[serde(rename = "UseDiscreteGPU")]
    pub use_discrete_gpu: bool,
    #[serde(rename = "UseGameConfigStore")]
    pub use_game_config_store: bool,
    #[serde(rename = "UseEffectiveGameMode")]
    pub use_effective_game_mode: bool,
}

impl Default for GameDetectionSettings {
    fn default() -> Self {
        Self {
            use_discrete_gpu: true,
            use_game_config_store: true,
            use_effective_game_mode: true,
        }
    }
}

/// 2. `settings.json`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ApplicationSettingsStore {
    #[serde(rename = "Theme")]
    pub theme: Theme,
    #[serde(rename = "AccentColor")]
    pub accent_color: Option<RGBColor>,
    #[serde(rename = "AccentColorSource")]
    pub accent_color_source: AccentColorSource,
    #[serde(rename = "PowerModeMappingMode")]
    pub power_mode_mapping_mode: PowerModeMappingMode,
    #[serde(rename = "PowerPlans")]
    pub power_plans: BTreeMap<PowerModeState, Uuid>,
    #[serde(rename = "PowerModes")]
    pub power_modes: BTreeMap<PowerModeState, WindowsPowerMode>,
    #[serde(rename = "Overrides")]
    pub overrides: BTreeMap<PowerModeState, BTreeMap<PowerOverrideKey, String>>,
    #[serde(rename = "ITSPowerPlans")]
    pub its_power_plans: BTreeMap<ITSMode, Uuid>,
    #[serde(rename = "ITSPowerModes")]
    pub its_power_modes: BTreeMap<ITSMode, WindowsPowerMode>,
    #[serde(rename = "ITSOverrides")]
    pub its_overrides: BTreeMap<ITSMode, BTreeMap<PowerOverrideKey, String>>,
    #[serde(rename = "MinimizeToTray")]
    pub minimize_to_tray: bool,
    #[serde(rename = "MinimizeOnClose")]
    pub minimize_on_close: bool,
    #[serde(rename = "WindowSize")]
    pub window_size: Option<WindowSize>,
    #[serde(rename = "TemperatureUnit")]
    pub temperature_unit: TemperatureUnit,
    #[serde(rename = "ExcludedRefreshRates")]
    pub excluded_refresh_rates: Vec<RefreshRate>,
    #[serde(rename = "TargetRefreshRate")]
    pub target_refresh_rate: Option<RefreshRate>,
    #[serde(rename = "WarrantyInfo")]
    pub warranty_info: Option<WarrantyInfo>,
    #[serde(rename = "SynchronizeBrightnessToAllPowerPlans")]
    pub synchronize_brightness_to_all_power_plans: bool,
    /// Flags enum (`ModifierKey` serialized by StringEnumConverter, e.g. `"None"` or `"Shift, Ctrl"`).
    #[serde(rename = "SmartFnLockFlags")]
    pub smart_fn_lock_flags: String,
    #[serde(rename = "ResetBatteryOnSinceTimerOnReboot")]
    pub reset_battery_on_since_timer_on_reboot: bool,
    #[serde(rename = "UseNewSensorDashboard")]
    pub use_new_sensor_dashboard: bool,
    #[serde(rename = "EnableHardwareSensors")]
    pub enable_hardware_sensors: bool,
    #[serde(rename = "LockWindowSize")]
    pub lock_window_size: bool,
    #[serde(rename = "AlwaysOnTop")]
    pub always_on_top: bool,
    #[serde(rename = "CompactMode")]
    pub compact_mode: bool,
    #[serde(rename = "WindowPosition")]
    pub window_position: Option<WindowPosition>,
    #[serde(rename = "RememberWindowPosition")]
    pub remember_window_position: bool,
    #[serde(rename = "EnableLogging")]
    pub enable_logging: bool,
    /// Exact C# casing: capital `G` in `BackGroundImageFilePath`.
    #[serde(rename = "BackGroundImageFilePath")]
    pub background_image_file_path: String,
    #[serde(rename = "Opacity")]
    pub opacity: f64,
    #[serde(rename = "BackgroundImageBlur")]
    pub background_image_blur: i32,
    #[serde(rename = "BackgroundImageStretch")]
    pub background_image_stretch: BackgroundImageStretchMode,
    #[serde(rename = "ExcludedProcesses")]
    pub excluded_processes: Vec<String>,
    #[serde(rename = "IncludedProcesses")]
    pub included_processes: Vec<String>,
    #[serde(rename = "GameDetection")]
    pub game_detection: GameDetectionSettings,
    #[serde(rename = "DynamicLightingWarningDontShowAgain")]
    pub dynamic_lighting_warning_dont_show_again: bool,
    #[serde(rename = "PowerButtonLedBrightness")]
    pub power_button_led_brightness: i32,
    #[serde(rename = "CustomModeWarningDontShowAgain")]
    pub custom_mode_warning_dont_show_again: bool,
    #[serde(rename = "EnableHardwareAcceleration")]
    pub enable_hardware_acceleration: bool,
    #[serde(rename = "GPUMonitoringInterval")]
    pub gpu_monitoring_interval: i32,
    #[serde(rename = "GPUMonitoringStartupDelay")]
    pub gpu_monitoring_startup_delay: i32,
    #[serde(rename = "GPUKillProcessDelay")]
    pub gpu_kill_process_delay: i32,
    #[serde(rename = "BackdropType")]
    pub backdrop_type: WindowBackdropType,
    #[serde(rename = "KeepDgpuAwake")]
    pub keep_dgpu_awake: bool,
    #[serde(rename = "LockedPStateId")]
    pub locked_pstate_id: i32,
    #[serde(rename = "PStatePinMode")]
    pub pstate_pin_mode: PStatePinMode,
    #[serde(rename = "SupportIndicatorDismissed")]
    pub support_indicator_dismissed: bool,
}

impl Default for ApplicationSettingsStore {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            accent_color: None,
            accent_color_source: AccentColorSource::System,
            power_mode_mapping_mode: PowerModeMappingMode::Disabled,
            power_plans: BTreeMap::new(),
            power_modes: BTreeMap::new(),
            overrides: BTreeMap::new(),
            its_power_plans: BTreeMap::new(),
            its_power_modes: BTreeMap::new(),
            its_overrides: BTreeMap::new(),
            minimize_to_tray: true,
            minimize_on_close: false,
            window_size: None,
            temperature_unit: TemperatureUnit::C,
            excluded_refresh_rates: Vec::new(),
            target_refresh_rate: None,
            warranty_info: None,
            synchronize_brightness_to_all_power_plans: false,
            smart_fn_lock_flags: "None".to_string(),
            reset_battery_on_since_timer_on_reboot: false,
            use_new_sensor_dashboard: false,
            enable_hardware_sensors: false,
            lock_window_size: false,
            always_on_top: false,
            compact_mode: false,
            window_position: None,
            remember_window_position: true,
            enable_logging: false,
            background_image_file_path: String::new(),
            opacity: 0.3,
            background_image_blur: 0,
            background_image_stretch: BackgroundImageStretchMode::Crop,
            excluded_processes: Vec::new(),
            included_processes: Vec::new(),
            game_detection: GameDetectionSettings::default(),
            dynamic_lighting_warning_dont_show_again: false,
            power_button_led_brightness: 4,
            custom_mode_warning_dont_show_again: false,
            enable_hardware_acceleration: false,
            gpu_monitoring_interval: 5000,
            gpu_monitoring_startup_delay: 1000,
            gpu_kill_process_delay: 500,
            backdrop_type: WindowBackdropType::Mica,
            keep_dgpu_awake: false,
            locked_pstate_id: -1,
            pstate_pin_mode: PStatePinMode::Max,
            support_indicator_dismissed: false,
        }
    }
}

/// 3. `balancemode.json`
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BalanceModeSettingsStore {
    #[serde(rename = "AIModeEnabled")]
    pub ai_mode_enabled: bool,
}

/// 4. `godmode.json`
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GodModePreset {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Overrides")]
    pub overrides: BTreeMap<PowerOverrideKey, String>,
    #[serde(rename = "CPULongTermPowerLimit")]
    pub cpu_long_term_power_limit: Option<StepperValue>,
    #[serde(rename = "CPUShortTermPowerLimit")]
    pub cpu_short_term_power_limit: Option<StepperValue>,
    #[serde(rename = "CPUPeakPowerLimit")]
    pub cpu_peak_power_limit: Option<StepperValue>,
    #[serde(rename = "CPUCrossLoadingPowerLimit")]
    pub cpu_cross_loading_power_limit: Option<StepperValue>,
    #[serde(rename = "CPUPL2Tau")]
    pub cpu_pl2_tau: Option<StepperValue>,
    #[serde(rename = "APUsPPTPowerLimit")]
    pub apu_sppt_power_limit: Option<StepperValue>,
    #[serde(rename = "CPUTemperatureLimit")]
    pub cpu_temperature_limit: Option<StepperValue>,
    #[serde(rename = "PrecisionBoostOverdriveScaler")]
    pub precision_boost_overdrive_scaler: Option<StepperValue>,
    #[serde(rename = "PrecisionBoostOverdriveBoostFrequency")]
    pub precision_boost_overdrive_boost_frequency: Option<StepperValue>,
    #[serde(rename = "AllCoreCurveOptimizer")]
    pub all_core_curve_optimizer: Option<StepperValue>,
    #[serde(rename = "GPUPowerBoost")]
    pub gpu_power_boost: Option<StepperValue>,
    #[serde(rename = "GPUConfigurableTGP")]
    pub gpu_configurable_tgp: Option<StepperValue>,
    #[serde(rename = "GPUTemperatureLimit")]
    pub gpu_temperature_limit: Option<StepperValue>,
    #[serde(rename = "GPUTotalProcessingPowerTargetOnAcOffsetFromBaseline")]
    pub gpu_total_processing_power_target_on_ac_offset_from_baseline: Option<StepperValue>,
    #[serde(rename = "GPUTotalProcessingPowerTargetOnAcOffsetFromBaselineNVAPI")]
    pub gpu_total_processing_power_target_on_ac_offset_from_baseline_nvapi: Option<StepperValue>,
    #[serde(rename = "GPUToCPUDynamicBoost")]
    pub gpu_to_cpu_dynamic_boost: Option<StepperValue>,
    #[serde(rename = "EnableAllCoreCurveOptimizer")]
    pub enable_all_core_curve_optimizer: Option<bool>,
    #[serde(rename = "EnableOverclocking")]
    pub enable_overclocking: Option<bool>,
    #[serde(rename = "FanTable")]
    pub fan_table: Option<FanTable>,
    #[serde(rename = "FanFullSpeed")]
    pub fan_full_speed: Option<bool>,
    #[serde(rename = "MinValueOffset")]
    pub min_value_offset: Option<i32>,
    #[serde(rename = "MaxValueOffset")]
    pub max_value_offset: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GodModeSettingsStore {
    #[serde(rename = "ActivePresetId")]
    pub active_preset_id: Uuid,
    #[serde(rename = "Presets")]
    pub presets: BTreeMap<Uuid, GodModePreset>,
}

/// 5. `gpu_oc.json`
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GPUOverclockSettingsStore {
    #[serde(rename = "Enabled")]
    pub enabled: bool,
    #[serde(rename = "Info")]
    pub info: GPUOverclockInfo,
}

/// 6. `hardware_sensors.json`
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct HardwareSensorSettingsStore {
    #[serde(rename = "SelectedGpuIsIgpu")]
    pub selected_gpu_is_igpu: bool,
    #[serde(rename = "ShowCpuAverageFrequency")]
    pub show_cpu_average_frequency: bool,
    #[serde(rename = "DisplayMemoryInGigabytes")]
    pub display_memory_in_gigabytes: bool,
    #[serde(rename = "CpuVoltageMode")]
    pub cpu_voltage_mode: CpuVoltageMode,
    #[serde(rename = "CpuVoltageCoreIndex")]
    pub cpu_voltage_core_index: i32,
    #[serde(rename = "CpuTemperatureSource")]
    pub cpu_temperature_source: CpuTemperatureSource,
}

/// 7. `integrations.json`
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct IntegrationsSettingsStore {
    #[serde(rename = "HWiNFO")]
    pub hwinfo: bool,
    #[serde(rename = "CLI")]
    pub cli: bool,
}

/// 8. `itsmode_settings.json`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ITSModeSettingsStore {
    #[serde(rename = "LastState")]
    pub last_state: ITSMode,
    #[serde(rename = "RestoreLastStateOnStartup")]
    pub restore_last_state_on_startup: bool,
    #[serde(rename = "FnQModeOrder")]
    pub fn_q_mode_order: Vec<ITSMode>,
    #[serde(rename = "DisabledModes")]
    pub disabled_modes: Vec<ITSMode>,
}

impl Default for ITSModeSettingsStore {
    fn default() -> Self {
        Self {
            last_state: ITSMode::None,
            restore_last_state_on_startup: true,
            fn_q_mode_order: Vec::new(),
            disabled_modes: Vec::new(),
        }
    }
}

/// 9. `lamp_array.json`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LampArraySettingsStore {
    #[serde(rename = "Brightness")]
    pub brightness: f64,
    #[serde(rename = "Speed")]
    pub speed: f64,
    #[serde(rename = "SmoothTransition")]
    pub smooth_transition: bool,
    #[serde(rename = "DefaultEffect")]
    pub default_effect: LampEffectConfig,
    #[serde(rename = "PerLampEffects")]
    pub per_lamp_effects: BTreeMap<i32, LampEffectConfig>,
}

impl Default for LampArraySettingsStore {
    fn default() -> Self {
        Self {
            brightness: 1.0,
            speed: 1.0,
            smooth_transition: true,
            default_effect: LampEffectConfig::default(),
            per_lamp_effects: BTreeMap::new(),
        }
    }
}

/// 10. `notification_settings.json`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationsFlags {
    #[serde(rename = "UpdateAvailable")]
    pub update_available: bool,
    #[serde(rename = "CapsLock")]
    pub caps_lock: bool,
    #[serde(rename = "NumLock")]
    pub num_lock: bool,
    #[serde(rename = "FnLock")]
    pub fn_lock: bool,
    #[serde(rename = "TouchpadLock")]
    pub touchpad_lock: bool,
    #[serde(rename = "KeyboardBacklight")]
    pub keyboard_backlight: bool,
    #[serde(rename = "CameraLock")]
    pub camera_lock: bool,
    #[serde(rename = "AirplaneMode")]
    pub airplane_mode: bool,
    #[serde(rename = "Microphone")]
    pub microphone: bool,
    #[serde(rename = "PowerMode")]
    pub power_mode: bool,
    #[serde(rename = "RefreshRate")]
    pub refresh_rate: bool,
    #[serde(rename = "ACAdapter")]
    pub ac_adapter: bool,
    #[serde(rename = "SmartKey")]
    pub smart_key: bool,
    #[serde(rename = "AutomationNotification")]
    pub automation_notification: bool,
    #[serde(rename = "ITSMode")]
    pub its_mode: bool,
    #[serde(rename = "IconOverrides")]
    pub icon_overrides: BTreeMap<NotificationType, i32>,
    #[serde(rename = "ColorOverrides")]
    pub color_overrides: BTreeMap<NotificationType, RGBColor>,
    #[serde(rename = "TextColorOverrides")]
    pub text_color_overrides: BTreeMap<NotificationType, RGBColor>,
    #[serde(rename = "PositionOverrides")]
    pub position_overrides: BTreeMap<NotificationType, NotificationPosition>,
    #[serde(rename = "DurationOverrides")]
    pub duration_overrides: BTreeMap<NotificationType, NotificationDuration>,
}

impl Default for NotificationsFlags {
    fn default() -> Self {
        Self {
            update_available: true,
            caps_lock: true,
            num_lock: true,
            fn_lock: true,
            touchpad_lock: true,
            keyboard_backlight: true,
            camera_lock: true,
            airplane_mode: true,
            microphone: true,
            power_mode: true,
            refresh_rate: true,
            ac_adapter: false,
            smart_key: false,
            automation_notification: true,
            its_mode: true,
            icon_overrides: BTreeMap::new(),
            color_overrides: BTreeMap::new(),
            text_color_overrides: BTreeMap::new(),
            position_overrides: BTreeMap::new(),
            duration_overrides: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationSettingsStore {
    #[serde(rename = "DontShowNotifications")]
    pub dont_show_notifications: bool,
    #[serde(rename = "NotificationPosition")]
    pub notification_position: NotificationPosition,
    #[serde(rename = "NotificationDuration")]
    pub notification_duration: NotificationDuration,
    #[serde(rename = "NotificationAlwaysOnTop")]
    pub notification_always_on_top: bool,
    #[serde(rename = "NotificationOnAllScreens")]
    pub notification_on_all_screens: bool,
    #[serde(rename = "Notifications")]
    pub notifications: NotificationsFlags,
}

/// 11. `osd.json`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OsdSettingsStore {
    #[serde(rename = "ShowOsd")]
    pub show_osd: bool,
    #[serde(rename = "OsdRefreshInterval")]
    pub osd_refresh_interval: f64,
    #[serde(rename = "SelectedStyleIndex")]
    pub selected_style_index: i32,
    #[serde(rename = "Items")]
    pub items: Vec<OsdItem>,
    #[serde(rename = "VisibleSystemFanIds")]
    pub visible_system_fan_ids: Option<Vec<i32>>,
    #[serde(rename = "BackgroundOpacity")]
    pub background_opacity: f64,
    #[serde(rename = "BackgroundColor")]
    pub background_color: String,
    #[serde(rename = "FontSize")]
    pub font_size: i32,
    #[serde(rename = "CornerRadiusTop")]
    pub corner_radius_top: i32,
    #[serde(rename = "CornerRadiusBottom")]
    pub corner_radius_bottom: i32,
    #[serde(rename = "IsLocked")]
    pub is_locked: bool,
    #[serde(rename = "PanelPosition")]
    pub panel_position: Option<OsdPosition>,
    #[serde(rename = "BarPosition")]
    pub bar_position: Option<OsdPosition>,
    #[serde(rename = "TempThresholdWarning")]
    pub temp_threshold_warning: i32,
    #[serde(rename = "TempThresholdCritical")]
    pub temp_threshold_critical: i32,
    #[serde(rename = "UsageThresholdWarning")]
    pub usage_threshold_warning: i32,
    #[serde(rename = "UsageThresholdCritical")]
    pub usage_threshold_critical: i32,
    #[serde(rename = "FpsThresholdCritical")]
    pub fps_threshold_critical: i32,
    #[serde(rename = "LowFpsDeltaThreshold")]
    pub low_fps_delta_threshold: i32,
    #[serde(rename = "CategoryColor")]
    pub category_color: String,
    #[serde(rename = "LabelColor")]
    pub label_color: String,
    #[serde(rename = "ValueColor")]
    pub value_color: String,
    #[serde(rename = "WarningColor")]
    pub warning_color: String,
    #[serde(rename = "CriticalColor")]
    pub critical_color: String,
    #[serde(rename = "SnapThreshold")]
    pub snap_threshold: i32,
}

impl Default for OsdSettingsStore {
    fn default() -> Self {
        Self {
            show_osd: false,
            osd_refresh_interval: 1.0,
            selected_style_index: 0,
            items: OsdItem::all_default_order(),
            visible_system_fan_ids: None,
            background_opacity: 0.6,
            background_color: "#1E1E1E".to_string(),
            font_size: 12,
            corner_radius_top: 6,
            corner_radius_bottom: 6,
            is_locked: false,
            panel_position: None,
            bar_position: None,
            temp_threshold_warning: 75,
            temp_threshold_critical: 90,
            usage_threshold_warning: 70,
            usage_threshold_critical: 90,
            fps_threshold_critical: 30,
            low_fps_delta_threshold: 30,
            category_color: "#2196F3".to_string(),
            label_color: "#ADFF2F".to_string(),
            value_color: "#FFFFFF".to_string(),
            warning_color: "#FFFF00".to_string(),
            critical_color: "#FF0000".to_string(),
            snap_threshold: 20,
        }
    }
}

/// 12. `package_downloader.json`
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PackageDownloaderSettingsStore {
    #[serde(rename = "DownloadPath")]
    pub download_path: Option<String>,
    #[serde(rename = "OnlyShowUpdates")]
    pub only_show_updates: bool,
    #[serde(rename = "HiddenPackages")]
    pub hidden_packages: BTreeSet<String>,
}

/// 13. `rgb_keyboard.json`
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RGBKeyboardSettingsStore {
    #[serde(rename = "State")]
    pub state: RGBKeyboardBacklightState,
}

/// 14. `special_key.json`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpecialKeySettingsStore {
    #[serde(rename = "KeyModes")]
    pub key_modes: BTreeMap<i32, CustomSpecialKey>,
    #[serde(rename = "KeySinglePressActions")]
    pub key_single_press_actions: BTreeMap<i32, Vec<Uuid>>,
    #[serde(rename = "KeyDoublePressActions")]
    pub key_double_press_actions: BTreeMap<i32, Vec<Uuid>>,
    #[serde(rename = "KeyDescriptions")]
    pub key_descriptions: BTreeMap<i32, String>,
    #[serde(rename = "HiddenKeys")]
    pub hidden_keys: BTreeSet<i32>,
}

impl Default for SpecialKeySettingsStore {
    fn default() -> Self {
        Self {
            key_modes: BTreeMap::new(),
            key_single_press_actions: BTreeMap::new(),
            key_double_press_actions: BTreeMap::new(),
            key_descriptions: BTreeMap::new(),
            hidden_keys: [
                2, 3, 12, 13, 24, 25, 26, 32, 33, 34, 35, 36, 37, 38, 64, 65, 66,
            ]
            .into_iter()
            .collect(),
        }
    }
}

/// 15. `spectrum_keyboard.json`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpectrumKeyboardSettingsStore {
    #[serde(rename = "KeyboardLayout")]
    pub keyboard_layout: Option<KeyboardLayout>,
    #[serde(rename = "AuroraVantageColorBoost")]
    pub aurora_vantage_color_boost: bool,
    #[serde(rename = "AuroraVantageColorBoostFloor")]
    pub aurora_vantage_color_boost_floor: i32,
    #[serde(rename = "AuroraVantageColorBoostTarget")]
    pub aurora_vantage_color_boost_target: i32,
    #[serde(rename = "AuroraVantageColorBoostWhite")]
    pub aurora_vantage_color_boost_white: i32,
    #[serde(rename = "AuroraVantageColorBoostBrightnessFactor")]
    pub aurora_vantage_color_boost_brightness_factor: i32,
}

impl Default for SpectrumKeyboardSettingsStore {
    fn default() -> Self {
        Self {
            keyboard_layout: None,
            aurora_vantage_color_boost: false,
            aurora_vantage_color_boost_floor: 20,
            aurora_vantage_color_boost_target: 80,
            aurora_vantage_color_boost_white: 224,
            aurora_vantage_color_boost_brightness_factor: 50,
        }
    }
}

/// 16. `sunrise_sunset.json`
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SunriseSunsetSettingsStore {
    #[serde(rename = "LastCheckDateTime")]
    pub last_check_date_time: Option<DateTime<Utc>>,
    #[serde(rename = "Sunrise")]
    pub sunrise: Option<TimeOfDay>,
    #[serde(rename = "Sunset")]
    pub sunset: Option<TimeOfDay>,
}

/// 17. `update_settings.json`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateSettingsStore {
    #[serde(rename = "LastUpdateCheckDateTime")]
    pub last_update_check_date_time: Option<DateTime<Utc>>,
    #[serde(rename = "UpdateCheckFrequency")]
    pub update_check_frequency: UpdateCheckFrequency,
    #[serde(rename = "UpdateChannel")]
    pub update_channel: UpdateChannel,
    #[serde(rename = "UpdateMethod")]
    pub update_method: UpdateMethod,
}

impl Default for UpdateSettingsStore {
    fn default() -> Self {
        Self {
            last_update_check_date_time: None,
            update_check_frequency: UpdateCheckFrequency::PerDay,
            update_channel: UpdateChannel::Stable,
            update_method: UpdateMethod::GitHub,
        }
    }
}

/// 18. `automation.json`
///
/// Preserves Newtonsoft `TypeNameHandling.Auto` `$type` discriminators losslessly on `Trigger` and `Steps`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutomationPipelineRecord {
    #[serde(rename = "Id")]
    pub id: Uuid,
    #[serde(rename = "IconName")]
    pub icon_name: Option<String>,
    #[serde(rename = "Name")]
    pub name: Option<String>,
    #[serde(rename = "Trigger")]
    pub trigger: Option<Value>,
    #[serde(rename = "Steps")]
    pub steps: Vec<Value>,
    #[serde(rename = "IsExclusive")]
    pub is_exclusive: bool,
    #[serde(rename = "RunOnStartup")]
    pub run_on_startup: bool,
}

impl Default for AutomationPipelineRecord {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            icon_name: None,
            name: None,
            trigger: None,
            steps: Vec::new(),
            is_exclusive: true,
            run_on_startup: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutomationSettingsStore {
    #[serde(rename = "IsEnabled")]
    pub is_enabled: bool,
    #[serde(rename = "Pipelines")]
    pub pipelines: Vec<AutomationPipelineRecord>,
}

impl Default for AutomationSettingsStore {
    fn default() -> Self {
        Self {
            is_enabled: false,
            pipelines: vec![
                AutomationPipelineRecord {
                    id: Uuid::new_v4(),
                    icon_name: None,
                    name: None,
                    trigger: Some(json!({
                        "$type": "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.ACAdapterConnectedAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
                    })),
                    steps: vec![json!({
                        "$type": "LenovoLegionToolkit.Lib.Automation.Steps.PowerModeAutomationStep, LenovoLegionToolkit.Lib.Automation",
                        "State": "Balance"
                    })],
                    is_exclusive: true,
                    run_on_startup: false,
                },
                AutomationPipelineRecord {
                    id: Uuid::new_v4(),
                    icon_name: None,
                    name: None,
                    trigger: Some(json!({
                        "$type": "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.ACAdapterDisconnectedAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
                    })),
                    steps: vec![json!({
                        "$type": "LenovoLegionToolkit.Lib.Automation.Steps.PowerModeAutomationStep, LenovoLegionToolkit.Lib.Automation",
                        "State": "Quiet"
                    })],
                    is_exclusive: true,
                    run_on_startup: false,
                },
                AutomationPipelineRecord {
                    id: Uuid::new_v4(),
                    icon_name: None,
                    name: Some("Deactivate dGPU".to_string()),
                    trigger: None,
                    steps: vec![json!({
                        "$type": "LenovoLegionToolkit.Lib.Automation.Steps.DeactivateGPUAutomationStep, LenovoLegionToolkit.Lib.Automation",
                        "State": "KillApps"
                    })],
                    is_exclusive: true,
                    run_on_startup: false,
                },
            ],
        }
    }
}

/// 19. `macro.json`
///
/// Dictionary key is C# `MacroIdentifierTypeConverter` format `"Source,Key"` (e.g. `"Keyboard,65"`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MacroSettingsStore {
    #[serde(rename = "IsEnabled")]
    pub is_enabled: bool,
    #[serde(rename = "Sequences")]
    pub sequences: BTreeMap<String, MacroSequence>,
}

/// 20. `dashboard.json`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DashboardSettingsStore {
    #[serde(rename = "ShowSensors")]
    pub show_sensors: bool,
    #[serde(rename = "SensorsRefreshIntervalSeconds")]
    pub sensors_refresh_interval_seconds: f64,
    #[serde(rename = "Groups")]
    pub groups: Option<Vec<DashboardGroup>>,
}

impl Default for DashboardSettingsStore {
    fn default() -> Self {
        Self {
            show_sensors: true,
            sensors_refresh_interval_seconds: 2.0,
            groups: None,
        }
    }
}

/// 21. `sensor_dashboard.json`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SensorsControlSettingsStore {
    #[serde(rename = "ShowSensors")]
    pub show_sensors: bool,
    #[serde(rename = "SensorsRefreshIntervalSeconds")]
    pub sensors_refresh_interval_seconds: f64,
    #[serde(rename = "Groups")]
    pub groups: Option<Vec<SensorGroup>>,
    #[serde(rename = "VisibleItems")]
    pub visible_items: Option<Vec<SensorItem>>,
    #[serde(rename = "VisibleSystemFanIds")]
    pub visible_system_fan_ids: Option<Vec<i32>>,
    #[serde(rename = "CardOrder")]
    pub card_order: Option<Vec<SensorCardType>>,
}

impl Default for SensorsControlSettingsStore {
    fn default() -> Self {
        let groups = SensorGroup::default_groups();
        let visible_items: Vec<SensorItem> = groups
            .iter()
            .flat_map(|g| g.items.iter().copied())
            .collect();
        Self {
            show_sensors: true,
            sensors_refresh_interval_seconds: 2.0,
            groups: Some(groups),
            visible_items: Some(visible_items),
            visible_system_fan_ids: None,
            card_order: None,
        }
    }
}
