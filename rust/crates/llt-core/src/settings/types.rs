use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

// Every enum below matches `LenovoLegionToolkit.Lib/Enums.cs` and `WPF/Enums.cs` with
// `StringEnumConverter` (PascalCase variant names).

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum AccentColorSource {
    #[default]
    System,
    Custom,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum PowerModeMappingMode {
    #[default]
    Disabled,
    WindowsPowerMode,
    WindowsPowerPlan,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum PowerModeState {
    Quiet,
    #[default]
    Balance,
    Performance,
    Extreme,
    GodMode,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum WindowsPowerMode {
    BestPowerEfficiency,
    #[default]
    Balanced,
    BestPerformance,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PowerOverrideKey {
    PowerPlan,
    PowerModeOnAc,
    PowerModeOnDc,
    PowerPlanBalanceOnAc,
    PowerPlanBalanceOnDc,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum ITSMode {
    #[default]
    None,
    ItsAuto,
    MmcCool,
    MmcPerformance,
    MmcGeek,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum TemperatureUnit {
    #[default]
    C,
    F,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum BackgroundImageStretchMode {
    Fill,
    Fit,
    #[default]
    Crop,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum WindowBackdropType {
    None,
    #[default]
    Mica,
    Acrylic,
    Tabbed,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum PStatePinMode {
    #[default]
    Max,
    Min,
    None,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum CpuVoltageMode {
    #[default]
    Average,
    Maximum,
    Core,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum CpuTemperatureSource {
    #[default]
    Auto,
    Average,
    Package,
    CoreMax,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum CurveShapeLevel {
    Min,
    Low,
    Med,
    High,
    Max,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum LampEffectType {
    Static,
    Breathe,
    Wave,
    #[default]
    Rainbow,
    Meteor,
    Ripple,
    Sparkle,
    Gradient,
    CustomPattern,
    RainbowWave,
    SpiralRainbow,
    AuroraSync,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum NotificationPosition {
    BottomRight,
    #[default]
    BottomCenter,
    BottomLeft,
    CenterLeft,
    TopLeft,
    TopCenter,
    TopRight,
    CenterRight,
    Center,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum NotificationDuration {
    Short,
    #[default]
    Normal,
    Long,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum NotificationType {
    ACAdapterConnected,
    ACAdapterConnectedLowWattage,
    ACAdapterDisconnected,
    AirplaneModeOn,
    AirplaneModeOff,
    AutomationNotification,
    CameraOn,
    CameraOff,
    CapsLockOn,
    CapsLockOff,
    FnLockOn,
    FnLockOff,
    MicrophoneOff,
    MicrophoneOn,
    NumLockOn,
    NumLockOff,
    PanelLogoLightingOn,
    PanelLogoLightingOff,
    PortLightingOn,
    PortLightingOff,
    PowerModeQuiet,
    PowerModeBalance,
    PowerModePerformance,
    PowerModeExtreme,
    PowerModeGodMode,
    RefreshRate,
    RGBKeyboardBacklightChanged,
    RGBKeyboardBacklightOff,
    SmartKeyDoublePress,
    SmartKeySinglePress,
    SpectrumBacklightChanged,
    SpectrumBacklightOff,
    SpectrumBacklightPresetChanged,
    TouchpadOn,
    TouchpadOff,
    UpdateAvailable,
    WhiteKeyboardBacklightChanged,
    WhiteKeyboardBacklightChangedSpecial,
    WhiteKeyboardBacklightOff,
    ITSModeAuto,
    ITSModeCool,
    ITSModePerformance,
    ITSModeGeek,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum OsdItem {
    Fps,
    LowFps,
    FrameTime,
    CpuFrequency,
    CpuPCoreFrequency,
    CpuECoreFrequency,
    CpuUtilization,
    CpuTemperature,
    CpuPower,
    CpuVoltage,
    CpuFan,
    GpuFrequency,
    GpuUtilization,
    GpuTemperature,
    GpuVramUtilization,
    GpuVramTemperature,
    GpuPower,
    GpuFan,
    MemoryUtilization,
    MemoryTemperature,
    Disk1Temperature,
    Disk2Temperature,
    MotherboardTemperature,
    SystemFans,
}

impl OsdItem {
    pub fn all_default_order() -> Vec<Self> {
        vec![
            Self::Fps,
            Self::LowFps,
            Self::FrameTime,
            Self::CpuFrequency,
            Self::CpuPCoreFrequency,
            Self::CpuECoreFrequency,
            Self::CpuUtilization,
            Self::CpuTemperature,
            Self::CpuPower,
            Self::CpuVoltage,
            Self::CpuFan,
            Self::GpuFrequency,
            Self::GpuUtilization,
            Self::GpuTemperature,
            Self::GpuVramUtilization,
            Self::GpuVramTemperature,
            Self::GpuPower,
            Self::GpuFan,
            Self::MemoryUtilization,
            Self::MemoryTemperature,
            Self::Disk1Temperature,
            Self::Disk2Temperature,
            Self::MotherboardTemperature,
            Self::SystemFans,
        ]
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum RGBKeyboardBacklightPreset {
    #[default]
    Off,
    One,
    Two,
    Three,
    Four,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum RGBKeyboardBacklightEffect {
    #[default]
    Static,
    Breath,
    Smooth,
    WaveRTL,
    WaveLTR,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum RGBKeyboardBacklightSpeed {
    #[default]
    Slowest,
    Slow,
    Fast,
    Fastest,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum RGBKeyboardBacklightBrightness {
    #[default]
    Low,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum KeyboardLayout {
    Ansi,
    Iso,
    Jis,
    Keyboard24Zone,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum UpdateCheckFrequency {
    Never,
    PerHour,
    PerThreeHours,
    PerTwelveHours,
    #[default]
    PerDay,
    PerWeek,
    PerMonth,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum UpdateChannel {
    #[default]
    Stable,
    Beta,
    Dev,
    Test,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum UpdateMethod {
    #[default]
    GitHub,
    Server,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum CustomSpecialKey {
    #[default]
    Default,
    Custom,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum ToggleState {
    #[default]
    Off,
    On,
    Toggle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum DashboardGroupType {
    Power,
    Graphics,
    Display,
    Other,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum DashboardItem {
    PowerMode,
    BatteryMode,
    BatteryNightChargeMode,
    ChargeThreshold,
    AlwaysOnUsb,
    InstantBoot,
    HybridMode,
    DiscreteGpu,
    OverclockDiscreteGpu,
    PanelLogoBacklight,
    PortsBacklight,
    PowerButtonLed,
    Resolution,
    RefreshRate,
    DpiScale,
    Hdr,
    AutoColorManagement,
    OverDrive,
    TurnOffMonitors,
    Microphone,
    FlipToStart,
    TouchpadLock,
    FnLock,
    WinKeyLock,
    WhiteKeyboardBacklight,
    ItsMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SensorGroupType {
    CPU,
    GPU,
    Motherboard,
    Battery,
    Memory,
    Disk,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SensorItem {
    CpuUtilization,
    CpuFrequency,
    CpuMaxFrequency,
    CpuAverageFrequency,
    CpuPMaxFrequency,
    CpuPAverageFrequency,
    CpuEMaxFrequency,
    CpuEAverageFrequency,
    CpuFanSpeed,
    CpuTemperature,
    CpuPower,
    CpuVoltage,
    GpuUtilization,
    GpuFrequency,
    GpuFanSpeed,
    GpuCoreTemperature,
    GpuVramTemperature,
    GpuTemperatures,
    GpuPower,
    GpuVramUsed,
    GpuVramTotal,
    SystemFans,
    MotherboardTemperature,
    BatteryState,
    BatteryLevel,
    MemoryUtilization,
    MemoryUsed,
    MemoryTotal,
    MemoryTemperature,
    Disk1Temperature,
    Disk2Temperature,
    GpuVramUtilization,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SensorCardType {
    CPU,
    GPU,
    Motherboard,
    MemoryDisk,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum MacroSource {
    Unknown,
    Keyboard,
    Mouse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum MacroDirection {
    Unknown,
    Down,
    Up,
    Wheel,
    HorizontalWheel,
    Move,
}

// --- Structs ---

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RGBColor {
    #[serde(rename = "R")]
    pub r: u8,
    #[serde(rename = "G")]
    pub g: u8,
    #[serde(rename = "B")]
    pub b: u8,
}

impl RGBColor {
    pub const GREEN: Self = Self {
        r: 142,
        g: 255,
        b: 0,
    };
    pub const TEAL: Self = Self {
        r: 0,
        g: 212,
        b: 255,
    };
    pub const PURPLE: Self = Self {
        r: 101,
        g: 0,
        b: 255,
    };
    pub const PINK: Self = Self {
        r: 186,
        g: 0,
        b: 255,
    };
    pub const RED: Self = Self { r: 255, g: 0, b: 0 };
    pub const WHITE: Self = Self {
        r: 255,
        g: 255,
        b: 255,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowSize {
    #[serde(rename = "Width")]
    pub width: f64,
    #[serde(rename = "Height")]
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowPosition {
    #[serde(rename = "Left")]
    pub left: f64,
    #[serde(rename = "Top")]
    pub top: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RefreshRate {
    #[serde(rename = "Frequency")]
    pub frequency: i32,
    #[serde(rename = "IsDynamic", default)]
    pub is_dynamic: bool,
    #[serde(rename = "BaseFrequency", default)]
    pub base_frequency: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WarrantyInfo {
    #[serde(rename = "Start", default)]
    pub start: Option<DateTime<Utc>>,
    #[serde(rename = "End", default)]
    pub end: Option<DateTime<Utc>>,
    #[serde(rename = "Link", default)]
    pub link: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StepperValue {
    #[serde(rename = "Value")]
    pub value: i32,
    #[serde(rename = "Min")]
    pub min: i32,
    #[serde(rename = "Max")]
    pub max: i32,
    #[serde(rename = "Step")]
    pub step: i32,
    #[serde(rename = "Steps", default)]
    pub steps: Vec<i32>,
    #[serde(rename = "DefaultValue", default)]
    pub default_value: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FanTable {
    #[serde(rename = "FSTM")]
    pub fstm: u8,
    #[serde(rename = "FSID")]
    pub fsid: u8,
    #[serde(rename = "FSTL")]
    pub fstl: u32,
    #[serde(rename = "FSS0")]
    pub fss0: u16,
    #[serde(rename = "FSS1")]
    pub fss1: u16,
    #[serde(rename = "FSS2")]
    pub fss2: u16,
    #[serde(rename = "FSS3")]
    pub fss3: u16,
    #[serde(rename = "FSS4")]
    pub fss4: u16,
    #[serde(rename = "FSS5")]
    pub fss5: u16,
    #[serde(rename = "FSS6")]
    pub fss6: u16,
    #[serde(rename = "FSS7")]
    pub fss7: u16,
    #[serde(rename = "FSS8")]
    pub fss8: u16,
    #[serde(rename = "FSS9")]
    pub fss9: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GPUOverclockInfo {
    #[serde(rename = "CoreDeltaMhz")]
    pub core_delta_mhz: i32,
    #[serde(rename = "MemoryDeltaMhz")]
    pub memory_delta_mhz: i32,
    #[serde(rename = "VoltageLockMv", default)]
    pub voltage_lock_mv: i32,
    #[serde(rename = "VoltageCapMv", default)]
    pub voltage_cap_mv: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TimeOfDay {
    #[serde(rename = "Hour")]
    pub hour: i32,
    #[serde(rename = "Minute")]
    pub minute: i32,
    #[serde(rename = "Second", default)]
    pub second: i32,
    #[serde(rename = "TotalSeconds", default)]
    pub total_seconds: i32,
}

impl TimeOfDay {
    pub fn new(hour: i32, minute: i32, second: i32) -> Self {
        Self {
            hour,
            minute,
            second,
            total_seconds: hour * 3600 + minute * 60 + second,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RGBKeyboardBacklightPresetDescription {
    #[serde(rename = "Effect")]
    pub effect: RGBKeyboardBacklightEffect,
    #[serde(rename = "Speed")]
    pub speed: RGBKeyboardBacklightSpeed,
    #[serde(rename = "Brightness")]
    pub brightness: RGBKeyboardBacklightBrightness,
    #[serde(rename = "Zone1")]
    pub zone1: RGBColor,
    #[serde(rename = "Zone2")]
    pub zone2: RGBColor,
    #[serde(rename = "Zone3")]
    pub zone3: RGBColor,
    #[serde(rename = "Zone4")]
    pub zone4: RGBColor,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RGBKeyboardBacklightState {
    #[serde(rename = "SelectedPreset")]
    pub selected_preset: RGBKeyboardBacklightPreset,
    #[serde(rename = "Presets")]
    pub presets: BTreeMap<RGBKeyboardBacklightPreset, RGBKeyboardBacklightPresetDescription>,
}

impl Default for RGBKeyboardBacklightState {
    fn default() -> Self {
        let mut presets = BTreeMap::new();
        presets.insert(
            RGBKeyboardBacklightPreset::One,
            RGBKeyboardBacklightPresetDescription {
                effect: RGBKeyboardBacklightEffect::Static,
                speed: RGBKeyboardBacklightSpeed::Slowest,
                brightness: RGBKeyboardBacklightBrightness::Low,
                zone1: RGBColor::GREEN,
                zone2: RGBColor::TEAL,
                zone3: RGBColor::PURPLE,
                zone4: RGBColor::PINK,
            },
        );
        presets.insert(
            RGBKeyboardBacklightPreset::Two,
            RGBKeyboardBacklightPresetDescription {
                effect: RGBKeyboardBacklightEffect::Static,
                speed: RGBKeyboardBacklightSpeed::Slowest,
                brightness: RGBKeyboardBacklightBrightness::Low,
                zone1: RGBColor::RED,
                zone2: RGBColor::RED,
                zone3: RGBColor::RED,
                zone4: RGBColor::RED,
            },
        );
        presets.insert(
            RGBKeyboardBacklightPreset::Three,
            RGBKeyboardBacklightPresetDescription {
                effect: RGBKeyboardBacklightEffect::Breath,
                speed: RGBKeyboardBacklightSpeed::Slowest,
                brightness: RGBKeyboardBacklightBrightness::Low,
                zone1: RGBColor::WHITE,
                zone2: RGBColor::WHITE,
                zone3: RGBColor::WHITE,
                zone4: RGBColor::WHITE,
            },
        );
        presets.insert(
            RGBKeyboardBacklightPreset::Four,
            RGBKeyboardBacklightPresetDescription {
                effect: RGBKeyboardBacklightEffect::Smooth,
                speed: RGBKeyboardBacklightSpeed::Slowest,
                brightness: RGBKeyboardBacklightBrightness::Low,
                zone1: RGBColor::WHITE,
                zone2: RGBColor::WHITE,
                zone3: RGBColor::WHITE,
                zone4: RGBColor::WHITE,
            },
        );
        Self {
            selected_preset: RGBKeyboardBacklightPreset::Off,
            presets,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OsdPosition {
    #[serde(rename = "XRatio")]
    pub x_ratio: f64,
    #[serde(rename = "YRatio")]
    pub y_ratio: f64,
    #[serde(rename = "MonitorName", default)]
    pub monitor_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LampEffectConfig {
    #[serde(rename = "EffectType")]
    pub effect_type: LampEffectType,
    #[serde(rename = "Parameters", default)]
    pub parameters: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DashboardGroup {
    #[serde(rename = "Type")]
    pub group_type: DashboardGroupType,
    #[serde(rename = "CustomName", default)]
    pub custom_name: Option<String>,
    #[serde(rename = "Items", default)]
    pub items: Vec<DashboardItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SensorGroup {
    #[serde(rename = "Type")]
    pub group_type: SensorGroupType,
    #[serde(rename = "Items", default)]
    pub items: Vec<SensorItem>,
}

impl SensorGroup {
    pub fn default_groups() -> Vec<Self> {
        vec![
            Self {
                group_type: SensorGroupType::CPU,
                items: vec![
                    SensorItem::CpuUtilization,
                    SensorItem::CpuFrequency,
                    SensorItem::CpuFanSpeed,
                    SensorItem::CpuTemperature,
                    SensorItem::CpuPower,
                    SensorItem::CpuVoltage,
                ],
            },
            Self {
                group_type: SensorGroupType::GPU,
                items: vec![
                    SensorItem::GpuUtilization,
                    SensorItem::GpuFrequency,
                    SensorItem::GpuFanSpeed,
                    SensorItem::GpuTemperatures,
                    SensorItem::GpuPower,
                    SensorItem::GpuVramUtilization,
                ],
            },
            Self {
                group_type: SensorGroupType::Motherboard,
                items: vec![SensorItem::MotherboardTemperature, SensorItem::SystemFans],
            },
            Self {
                group_type: SensorGroupType::Battery,
                items: vec![SensorItem::BatteryState, SensorItem::BatteryLevel],
            },
            Self {
                group_type: SensorGroupType::Memory,
                items: vec![SensorItem::MemoryUtilization, SensorItem::MemoryTemperature],
            },
            Self {
                group_type: SensorGroupType::Disk,
                items: vec![SensorItem::Disk1Temperature, SensorItem::Disk2Temperature],
            },
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacroEvent {
    #[serde(rename = "Source")]
    pub source: MacroSource,
    #[serde(rename = "Direction")]
    pub direction: MacroDirection,
    #[serde(rename = "Key")]
    pub key: u32,
    /// Matches C# `System.Drawing.Point` TypeConverter string format `"X, Y"`.
    #[serde(rename = "Point", default)]
    pub point: String,
    /// Matches C# `TimeSpan` string format `"hh:mm:ss[.fffffff]"`.
    #[serde(rename = "Delay", default)]
    pub delay: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MacroSequence {
    #[serde(rename = "RepeatCount", default)]
    pub repeat_count: i32,
    #[serde(rename = "IgnoreDelays", default)]
    pub ignore_delays: bool,
    #[serde(rename = "InterruptOnOtherKey", default)]
    pub interrupt_on_other_key: bool,
    #[serde(rename = "Events", default)]
    pub events: Option<Vec<MacroEvent>>,
}
