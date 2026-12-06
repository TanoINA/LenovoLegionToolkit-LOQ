//! Deep Sensors, Dynamic NVAPI FFI, GPU Control/OC, Hardware Telemetry & ETW FPS (`llt-sensors`).

pub mod fps;
pub mod gpu;
pub mod nvapi;
pub mod sensors;
pub mod telemetry;

pub use fps::{FpsCalculator, FpsData, FpsResult, FpsSensorController};
pub use gpu::{
    AmdSystemStatus, CpuProfileMode, GPUState, GPUStatus, GpuController, GpuOverclockController,
    GpuOverclockRanges, GpuPreference, PStateApplyResult,
};
pub use nvapi::{NvApi, NvApiError, PcfPowerController, PcfPowerLimitsMw};
pub use sensors::{FanData, FanSpeedTable, SensorData, SensorsController, SensorsData};
pub use telemetry::{
    HardwareSensorSnapshot, HardwareUpdateScope, LibreHardwareMonitorInitialState, PawnIOHelper,
    PawnIOState, PowerMonitor, SensorsGroupController,
};
