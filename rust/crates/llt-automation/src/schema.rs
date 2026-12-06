use llt_core::settings::types::{
    ITSMode, NotificationDuration, NotificationPosition, PowerModeState, RGBColor,
    RGBKeyboardBacklightPreset, RefreshRate, TimeOfDay, ToggleState,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessInfo {
    #[serde(rename = "Name", default)]
    pub name: String,
    #[serde(rename = "ExecutablePath", default)]
    pub executable_path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DelaySpec {
    #[serde(rename = "DelaySeconds", default)]
    pub delay_seconds: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DpiScaleSpec {
    #[serde(rename = "Scale", default)]
    pub scale: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolutionSpec {
    #[serde(rename = "Width", default)]
    pub width: i32,
    #[serde(rename = "Height", default)]
    pub height: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeactivateGpuStepState {
    KillApps,
    RestartGPU,
}

/// Complete polymorphic parity of all 34 C# `IAutomationPipelineTrigger` classes with exact
/// Newtonsoft `"$type"` discriminators.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "$type")]
pub enum AutomationTrigger {
    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.ACAdapterConnectedAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    AcAdapterConnected,

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.ACAdapterDisconnectedAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    AcAdapterDisconnected,

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.LowWattageACAdapterConnectedAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    LowWattageAcAdapterConnected,

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.AndAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    And {
        #[serde(rename = "Triggers", default)]
        triggers: Vec<AutomationTrigger>,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.OrAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    Or {
        #[serde(rename = "Triggers", default)]
        triggers: Vec<AutomationTrigger>,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.BatteryPercentageAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    BatteryPercentage {
        #[serde(rename = "Percentage", default = "default_battery_pct")]
        percentage: i32,
        #[serde(rename = "IsBelow", default = "default_true")]
        is_below: bool,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.DeviceConnectedAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    DeviceConnected {
        #[serde(rename = "InstanceIds", default)]
        instance_ids: Vec<String>,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.DeviceDisconnectedAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    DeviceDisconnected {
        #[serde(rename = "InstanceIds", default)]
        instance_ids: Vec<String>,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.DisplayOffAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    DisplayOff,

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.DisplayOnAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    DisplayOn,

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.ExternalDisplayConnectedAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    ExternalDisplayConnected,

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.ExternalDisplayDisconnectedAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    ExternalDisplayDisconnected,

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.GamesAreRunningAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    GamesAreRunning,

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.GamesStopAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    GamesStop,

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.GodModePresetChangedAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    GodModePresetChanged {
        #[serde(rename = "PresetId")]
        preset_id: Uuid,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.HDROffAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    HdrOff,

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.HDROnAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    HdrOn,

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.HybridModeAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    HybridMode {
        #[serde(rename = "HybridModeState")]
        hybrid_mode_state: String,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.ITSModeAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    ItsMode {
        #[serde(rename = "ITSModeState")]
        its_mode_state: ITSMode,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.LidClosedAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    LidClosed,

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.LidOpenedAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    LidOpened,

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.OnResumeAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    OnResume,

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.OnStartupAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    OnStartup,

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.PeriodicAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    Periodic {
        #[serde(rename = "Period", default)]
        period: String,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.PowerModeAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    PowerMode {
        #[serde(rename = "PowerModeState")]
        power_mode_state: PowerModeState,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.ProcessesAreRunningAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    ProcessesAreRunning {
        #[serde(rename = "Processes", default)]
        processes: Vec<ProcessInfo>,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.ProcessesStopRunningAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    ProcessesStopRunning {
        #[serde(rename = "Processes", default)]
        processes: Vec<ProcessInfo>,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.SessionLockAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    SessionLock,

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.SessionUnlockAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    SessionUnlock,

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.TimeAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    Time {
        #[serde(rename = "IsSunrise", default)]
        is_sunrise: bool,
        #[serde(rename = "IsSunset", default)]
        is_sunset: bool,
        #[serde(rename = "Time", default)]
        time: Option<TimeOfDay>,
        #[serde(rename = "Days", default)]
        days: Vec<String>,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.TimeRangeAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    TimeRange {
        #[serde(rename = "IsSunriseToSunset", default)]
        is_sunrise_to_sunset: bool,
        #[serde(rename = "IsSunsetToSunrise", default)]
        is_sunset_to_sunrise: bool,
        #[serde(rename = "StartTime", default)]
        start_time: Option<TimeOfDay>,
        #[serde(rename = "EndTime", default)]
        end_time: Option<TimeOfDay>,
        #[serde(rename = "Days", default)]
        days: Vec<String>,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.UserInactivityAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    UserInactivity {
        #[serde(rename = "InactivityTimeSpan", default)]
        inactivity_time_span: String,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.WiFiConnectedAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    WiFiConnected {
        #[serde(rename = "Ssids", default)]
        ssids: Vec<String>,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.WiFiDisconnectedAutomationPipelineTrigger, LenovoLegionToolkit.Lib.Automation"
    )]
    WiFiDisconnected,
}

/// Complete polymorphic parity of all 49 C# `IAutomationStep` classes + native `PlutoScriptAutomationStep`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "$type")]
pub enum AutomationStep {
    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.AIEngineAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    AiEngine {
        #[serde(rename = "State")]
        state: ToggleState,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.AirplaneModeAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    AirplaneMode {
        #[serde(rename = "State")]
        state: ToggleState,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.AlwaysOnUsbAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    AlwaysOnUsb {
        #[serde(rename = "State")]
        state: String,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.AutoColorManagementAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    AutoColorManagement {
        #[serde(rename = "State")]
        state: String,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.BatteryAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    Battery {
        #[serde(rename = "State")]
        state: String,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.BatteryNightChargeAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    BatteryNightCharge {
        #[serde(rename = "State")]
        state: String,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.CloseAppAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    CloseApp,

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.CycleGodModePresetAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    CycleGodModePreset,

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.DeactivateGPUAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    DeactivateGpu {
        #[serde(rename = "State")]
        state: DeactivateGpuStepState,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.DelayAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    Delay {
        #[serde(rename = "State")]
        state: DelaySpec,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.DisplayBrightnessAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    DisplayBrightness {
        #[serde(rename = "Brightness")]
        brightness: i32,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.DpiScaleAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    DpiScale {
        #[serde(rename = "State")]
        state: DpiScaleSpec,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.FanMaxSpeedAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    FanMaxSpeed {
        #[serde(rename = "State")]
        state: ToggleState,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.FlipToStartAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    FlipToStart {
        #[serde(rename = "State")]
        state: String,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.FnLockAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    FnLock {
        #[serde(rename = "State")]
        state: String,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.GodModePresetAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    GodModePreset {
        #[serde(rename = "PresetId")]
        preset_id: Uuid,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.HardwareSensorsAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    HardwareSensors {
        #[serde(rename = "State")]
        state: String,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.HDRAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    Hdr {
        #[serde(rename = "State")]
        state: String,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.HybridModeAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    HybridMode {
        #[serde(rename = "State")]
        state: String,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.InstantBootAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    InstantBoot {
        #[serde(rename = "State")]
        state: String,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.ITSModeAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    ItsMode {
        #[serde(rename = "State")]
        state: ITSMode,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.MacroAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    Macro {
        #[serde(rename = "State")]
        state: ToggleState,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.MicrophoneAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    Microphone {
        #[serde(rename = "State")]
        state: String,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.NotificationAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    Notification {
        #[serde(rename = "Text", default)]
        text: Option<String>,
        #[serde(rename = "IconOverride", default)]
        icon_override: Option<i32>,
        #[serde(rename = "ColorOverride", default)]
        color_override: Option<RGBColor>,
        #[serde(rename = "TextColorOverride", default)]
        text_color_override: Option<RGBColor>,
        #[serde(rename = "PositionOverride", default)]
        position_override: Option<NotificationPosition>,
        #[serde(rename = "DurationOverride", default)]
        duration_override: Option<NotificationDuration>,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.OneLevelWhiteKeyboardBacklightAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    OneLevelWhiteKeyboardBacklight {
        #[serde(rename = "State")]
        state: String,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.OsdAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    Osd {
        #[serde(rename = "State")]
        state: ToggleState,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.OsdLockPositionAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    OsdLockPosition {
        #[serde(rename = "State")]
        state: ToggleState,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.OverclockDiscreteGPUAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    OverclockDiscreteGpu {
        #[serde(rename = "State")]
        state: ToggleState,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.OverDriveAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    OverDrive {
        #[serde(rename = "State")]
        state: String,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.PanelLogoBacklightAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    PanelLogoBacklight {
        #[serde(rename = "State")]
        state: String,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.PlaySoundAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    PlaySound {
        #[serde(rename = "Path", default)]
        path: Option<String>,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.PortsBacklightAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    PortsBacklight {
        #[serde(rename = "State")]
        state: String,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.PowerModeAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    PowerMode {
        #[serde(rename = "State")]
        state: PowerModeState,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.QuickActionAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    QuickAction {
        #[serde(rename = "PipelineId", default)]
        pipeline_id: Option<Uuid>,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.RefreshRateAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    RefreshRate {
        #[serde(rename = "State")]
        state: RefreshRate,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.ResolutionAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    Resolution {
        #[serde(rename = "State")]
        state: ResolutionSpec,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.RGBKeyboardBacklightAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    RgbKeyboardBacklight {
        #[serde(rename = "State")]
        state: RGBKeyboardBacklightPreset,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.RunAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    Run {
        #[serde(rename = "ScriptPath", default)]
        script_path: Option<String>,
        #[serde(rename = "ScriptArguments", default)]
        script_arguments: Option<String>,
        #[serde(rename = "RunSilently", default = "default_true")]
        run_silently: bool,
        #[serde(rename = "WaitUntilFinished", default)]
        wait_until_finished: bool,
        #[serde(rename = "CheckInstance", default)]
        check_instance: bool,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.ShowAppAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    ShowApp,

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.SpeakerAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    Speaker {
        #[serde(rename = "State")]
        state: String,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.SpeakerVolumeAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    SpeakerVolume {
        #[serde(rename = "Volume")]
        volume: i32,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.SpectrumKeyboardBacklightBrightnessAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    SpectrumBrightness {
        #[serde(rename = "State")]
        state: i32,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.SpectrumKeyboardBacklightImportProfileAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    SpectrumImportProfile {
        #[serde(rename = "Path", default)]
        path: Option<String>,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.SpectrumKeyboardBacklightProfileAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    SpectrumProfile {
        #[serde(rename = "State")]
        state: i32,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.TouchpadLockAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    TouchpadLock {
        #[serde(rename = "State")]
        state: String,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.TurnOffMonitorsAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    TurnOffMonitors,

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.WhiteKeyboardBacklightAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    WhiteKeyboardBacklight {
        #[serde(rename = "State")]
        state: String,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.WiFiAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    WiFi {
        #[serde(rename = "State")]
        state: ToggleState,
    },

    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.WinKeyAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    WinKey {
        #[serde(rename = "State")]
        state: String,
    },

    /// Native Rust+Pluto extension step (ADR-003): executes sandboxed Pluto code with full `llt.*` host API.
    #[serde(
        rename = "LenovoLegionToolkit.Lib.Automation.Steps.PlutoScriptAutomationStep, LenovoLegionToolkit.Lib.Automation"
    )]
    PlutoScript {
        #[serde(rename = "Name", default)]
        name: Option<String>,
        #[serde(rename = "Source", default)]
        source: String,
        #[serde(rename = "TimeoutMs", default = "default_pluto_timeout")]
        timeout_ms: u64,
    },
}

impl AutomationStep {
    /// Exact parity with the 6 C# steps declaring `IsDangerousOnStartup => true`.
    pub fn is_dangerous_on_startup(&self) -> bool {
        matches!(
            self,
            Self::AirplaneMode { .. }
                | Self::CloseApp
                | Self::DeactivateGpu { .. }
                | Self::HybridMode { .. }
                | Self::TurnOffMonitors
                | Self::WiFi { .. }
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutomationPipeline {
    #[serde(rename = "Id")]
    pub id: Uuid,
    #[serde(rename = "IconName")]
    pub icon_name: Option<String>,
    #[serde(rename = "Name")]
    pub name: Option<String>,
    #[serde(rename = "Trigger")]
    pub trigger: Option<AutomationTrigger>,
    #[serde(rename = "Steps")]
    pub steps: Vec<AutomationStep>,
    #[serde(rename = "IsExclusive")]
    pub is_exclusive: bool,
    #[serde(rename = "RunOnStartup")]
    pub run_on_startup: bool,
}

impl Default for AutomationPipeline {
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

impl AutomationPipeline {
    pub fn is_quick_action(&self) -> bool {
        self.trigger.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TypedAutomationStore {
    #[serde(rename = "IsEnabled")]
    pub is_enabled: bool,
    #[serde(rename = "Pipelines")]
    pub pipelines: Vec<AutomationPipeline>,
}

impl Default for TypedAutomationStore {
    fn default() -> Self {
        Self {
            is_enabled: false,
            pipelines: vec![
                AutomationPipeline {
                    id: Uuid::new_v4(),
                    icon_name: None,
                    name: None,
                    trigger: Some(AutomationTrigger::AcAdapterConnected),
                    steps: vec![AutomationStep::PowerMode {
                        state: PowerModeState::Balance,
                    }],
                    is_exclusive: true,
                    run_on_startup: false,
                },
                AutomationPipeline {
                    id: Uuid::new_v4(),
                    icon_name: None,
                    name: None,
                    trigger: Some(AutomationTrigger::AcAdapterDisconnected),
                    steps: vec![AutomationStep::PowerMode {
                        state: PowerModeState::Quiet,
                    }],
                    is_exclusive: true,
                    run_on_startup: false,
                },
                AutomationPipeline {
                    id: Uuid::new_v4(),
                    icon_name: None,
                    name: Some("Deactivate dGPU".to_string()),
                    trigger: None,
                    steps: vec![AutomationStep::DeactivateGpu {
                        state: DeactivateGpuStepState::KillApps,
                    }],
                    is_exclusive: true,
                    run_on_startup: false,
                },
            ],
        }
    }
}

pub fn parse_automation_json(raw: &str) -> Result<TypedAutomationStore, serde_json::Error> {
    serde_json::from_str(raw)
}

pub fn normalize_unknown_fields(val: Value) -> Value {
    val
}

fn default_battery_pct() -> i32 {
    50
}

fn default_true() -> bool {
    true
}

fn default_pluto_timeout() -> u64 {
    5_000
}
