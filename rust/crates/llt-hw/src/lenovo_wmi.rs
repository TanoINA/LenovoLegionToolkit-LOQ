use serde::{Deserialize, Serialize};

use crate::HwError;
use crate::wmi::{self, NS_CIMV2, NS_WMI, WmiRow, WmiValue};

/// Complete verified `CapabilityID` enum (`LenovoLegionToolkit.Lib/Enums.cs:60-101`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(u64)]
pub enum CapabilityId {
    IgpuMode = 0x0001_0000,
    FlipToStart = 0x0003_0000,
    NvidiaGpuDynamicDisplaySwitching = 0x0004_0000,
    AmdSmartShiftMode = 0x0005_0001,
    AmdSkinTemperatureTracking = 0x0005_0002,
    PowerLedBrightness = 0x0000_0604_0000,
    SupportedPowerModes = 0x0007_0000,
    LegionZoneSupportVersion = 0x0009_0000,
    AutoSwitchRefreshRate = 0x000A_0000,
    AiChip = 0x000E_0000,
    IgpuModeChangeStatus = 0x000F_0000,
    GodModeFnQSwitchable = 0x0010_0000,
    OverDrive = 0x001A_0000,
    CpuShortTermPowerLimit = 0x0101_FF00,
    CpuLongTermPowerLimit = 0x0102_FF00,
    CpuPeakPowerLimit = 0x0103_FF00,
    CpuTemperatureLimit = 0x0104_FF00,
    ApuSpptPowerLimit = 0x0105_FF00,
    CpuCrossLoadingPowerLimit = 0x0106_FF00,
    CpuPl2Tau = 0x0107_FF00,
    CpuOverclockingEnable = 0x0108_FF00,
    GpuPowerBoost = 0x0201_FF00,
    GpuConfigurableTgp = 0x0202_FF00,
    GpuTemperatureLimit = 0x0203_FF00,
    GpuTotalProcessingPowerTargetOnAcOffsetFromBaseline = 0x0204_FF00,
    GpuStatus = 0x0207_0000,
    ReevaluatePowerBudgets = 0x0208_0000,
    GpuDidVid = 0x0209_0000,
    GpuToCpuDynamicBoost = 0x020B_FF00,
    InstantBootAc = 0x0301_0001,
    InstantBootUsbPowerDelivery = 0x0301_0002,
    FanFullSpeed = 0x0402_0000,
    CpuCurrentFanSpeed = 0x0403_0001,
    GpuCurrentFanSpeed = 0x0403_0002,
    SystemCurrentFanSpeed = 0x0403_0004,
    ExtraSystemCurrentFanSpeed = 0x0403_0005,
    MotherboardCurrentTemperature = 0x0501_0000,
    CpuCurrentTemperature = 0x0504_0000,
    GpuCurrentTemperature = 0x0505_0000,
}

impl CapabilityId {
    pub fn from_u64(raw: u64) -> Option<Self> {
        match raw {
            0x0001_0000 => Some(Self::IgpuMode),
            0x0003_0000 => Some(Self::FlipToStart),
            0x0004_0000 => Some(Self::NvidiaGpuDynamicDisplaySwitching),
            0x0005_0001 => Some(Self::AmdSmartShiftMode),
            0x0005_0002 => Some(Self::AmdSkinTemperatureTracking),
            0x0000_0604_0000 => Some(Self::PowerLedBrightness),
            0x0007_0000 => Some(Self::SupportedPowerModes),
            0x0009_0000 => Some(Self::LegionZoneSupportVersion),
            0x000A_0000 => Some(Self::AutoSwitchRefreshRate),
            0x000E_0000 => Some(Self::AiChip),
            0x000F_0000 => Some(Self::IgpuModeChangeStatus),
            0x0010_0000 => Some(Self::GodModeFnQSwitchable),
            0x001A_0000 => Some(Self::OverDrive),
            0x0101_FF00 => Some(Self::CpuShortTermPowerLimit),
            0x0102_FF00 => Some(Self::CpuLongTermPowerLimit),
            0x0103_FF00 => Some(Self::CpuPeakPowerLimit),
            0x0104_FF00 => Some(Self::CpuTemperatureLimit),
            0x0105_FF00 => Some(Self::ApuSpptPowerLimit),
            0x0106_FF00 => Some(Self::CpuCrossLoadingPowerLimit),
            0x0107_FF00 => Some(Self::CpuPl2Tau),
            0x0108_FF00 => Some(Self::CpuOverclockingEnable),
            0x0201_FF00 => Some(Self::GpuPowerBoost),
            0x0202_FF00 => Some(Self::GpuConfigurableTgp),
            0x0203_FF00 => Some(Self::GpuTemperatureLimit),
            0x0204_FF00 => Some(Self::GpuTotalProcessingPowerTargetOnAcOffsetFromBaseline),
            0x0207_0000 => Some(Self::GpuStatus),
            0x0208_0000 => Some(Self::ReevaluatePowerBudgets),
            0x0209_0000 => Some(Self::GpuDidVid),
            0x020B_FF00 => Some(Self::GpuToCpuDynamicBoost),
            0x0301_0001 => Some(Self::InstantBootAc),
            0x0301_0002 => Some(Self::InstantBootUsbPowerDelivery),
            0x0402_0000 => Some(Self::FanFullSpeed),
            0x0403_0001 => Some(Self::CpuCurrentFanSpeed),
            0x0403_0002 => Some(Self::GpuCurrentFanSpeed),
            0x0403_0004 => Some(Self::SystemCurrentFanSpeed),
            0x0403_0005 => Some(Self::ExtraSystemCurrentFanSpeed),
            0x0501_0000 => Some(Self::MotherboardCurrentTemperature),
            0x0504_0000 => Some(Self::CpuCurrentTemperature),
            0x0505_0000 => Some(Self::GpuCurrentTemperature),
            _ => None,
        }
    }

    pub fn as_i32(self) -> i32 {
        (self as u64) as i32
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RangeCapability {
    pub id: u64,
    pub default_value: i32,
    pub min_value: i32,
    pub max_value: i32,
    pub step: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscreteCapability {
    pub id: u64,
    pub value: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FanTableRow {
    pub mode: i32,
    pub fan_id: u8,
    pub sensor_id: u8,
    pub fan_speeds: Vec<u16>,
    pub temps: Vec<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComputerSystemProduct {
    pub vendor: String,
    pub machine_type: String,
    pub model: String,
    pub serial_number: String,
}

fn row_i32(row: &WmiRow, key: &str) -> Result<i32, HwError> {
    row.get(key)
        .and_then(WmiValue::as_i32)
        .ok_or_else(|| HwError::Wmi {
            op: "read_i32",
            message: format!("missing or non-integer WMI field '{key}'"),
        })
}

fn row_u32(row: &WmiRow, key: &str) -> Result<u32, HwError> {
    row.get(key)
        .and_then(WmiValue::as_u32)
        .ok_or_else(|| HwError::Wmi {
            op: "read_u32",
            message: format!("missing or non-u32 WMI field '{key}'"),
        })
}

pub mod win32 {
    use super::*;

    pub fn read_computer_system_product() -> Result<ComputerSystemProduct, HwError> {
        let rows = wmi::query(NS_CIMV2, "SELECT * FROM Win32_ComputerSystemProduct")?;
        let Some(row) = rows.first() else {
            return Err(HwError::Unsupported(
                "Win32_ComputerSystemProduct returned no rows".to_string(),
            ));
        };
        Ok(ComputerSystemProduct {
            vendor: row
                .get("Vendor")
                .and_then(WmiValue::as_str)
                .unwrap_or_default()
                .trim()
                .to_string(),
            machine_type: row
                .get("Name")
                .and_then(WmiValue::as_str)
                .unwrap_or_default()
                .trim()
                .to_string(),
            model: row
                .get("Version")
                .and_then(WmiValue::as_str)
                .unwrap_or_default()
                .trim()
                .to_string(),
            serial_number: row
                .get("IdentifyingNumber")
                .and_then(WmiValue::as_str)
                .unwrap_or_default()
                .trim()
                .to_string(),
        })
    }
}

pub mod gamezone {
    use super::*;

    const Q: &str = "SELECT * FROM LENOVO_GAMEZONE_DATA";

    pub fn exists() -> bool {
        wmi::exists(NS_WMI, Q)
    }

    fn get_int(method: &str) -> Result<i32, HwError> {
        let out = wmi::call_method(NS_WMI, Q, method, &[])?;
        row_i32(&out, "Data")
    }

    fn set_int(method: &str, param: &str, val: i32) -> Result<(), HwError> {
        let _ = wmi::call_method(NS_WMI, Q, method, &[(param, WmiValue::I32(val))])?;
        Ok(())
    }

    pub fn is_support_smart_fan() -> Result<i32, HwError> {
        get_int("IsSupportSmartFan")
    }

    pub fn get_smart_fan_mode() -> Result<i32, HwError> {
        get_int("GetSmartFanMode")
    }

    pub fn set_smart_fan_mode(mode: i32) -> Result<(), HwError> {
        set_int("SetSmartFanMode", "Data", mode)
    }

    pub fn get_thermal_mode() -> Result<i32, HwError> {
        get_int("GetThermalMode")
    }

    pub fn get_intelligent_sub_mode() -> Result<i32, HwError> {
        get_int("GetIntelligentSubMode")
    }

    pub fn set_intelligent_sub_mode(mode: i32) -> Result<(), HwError> {
        set_int("SetIntelligentSubMode", "Data", mode)
    }

    pub fn is_support_gsync() -> Result<i32, HwError> {
        get_int("IsSupportGSync")
    }

    pub fn get_gsync_status() -> Result<i32, HwError> {
        get_int("GetGSyncStatus")
    }

    pub fn set_gsync_status(status: i32) -> Result<(), HwError> {
        set_int("SetGSyncStatus", "Data", status)
    }

    pub fn is_support_igpu_mode() -> Result<i32, HwError> {
        get_int("IsSupportIGPUMode")
    }

    pub fn get_igpu_mode_status() -> Result<i32, HwError> {
        get_int("GetIGPUModeStatus")
    }

    pub fn set_igpu_mode_status(mode: i32) -> Result<(), HwError> {
        set_int("SetIGPUModeStatus", "mode", mode)
    }

    pub fn notify_dgpu_status(status: i32) -> Result<(), HwError> {
        set_int("NotifyDGPUStatus", "Status", status)
    }

    pub fn is_support_disable_tp() -> Result<i32, HwError> {
        get_int("IsSupportDisableTP")
    }

    pub fn get_tp_status() -> Result<i32, HwError> {
        get_int("GetTPStatus")
    }

    pub fn set_tp_status(val: i32) -> Result<(), HwError> {
        set_int("SetTPStatus", "Data", val)
    }

    pub fn is_support_disable_win_key() -> Result<i32, HwError> {
        get_int("IsSupportDisableWinKey")
    }

    pub fn get_win_key_status() -> Result<i32, HwError> {
        get_int("GetWinKeyStatus")
    }

    pub fn set_win_key_status(val: i32) -> Result<(), HwError> {
        set_int("SetWinKeyStatus", "Data", val)
    }

    pub fn is_support_od() -> Result<i32, HwError> {
        get_int("IsSupportOD")
    }

    pub fn get_od_status() -> Result<i32, HwError> {
        get_int("GetODStatus")
    }

    pub fn set_od_status(val: i32) -> Result<(), HwError> {
        set_int("SetODStatus", "Data", val)
    }

    pub fn set_light_control_owner(owner: i32) -> Result<(), HwError> {
        set_int("SetLightControlOwner", "Data", owner)
    }

    pub fn is_ac_fit_for_oc() -> Result<i32, HwError> {
        get_int("IsACFitForOC")
    }

    pub fn get_power_charge_mode() -> Result<i32, HwError> {
        get_int("GetPowerChargeMode")
    }

    pub fn is_support_gpu_oc() -> Result<i32, HwError> {
        get_int("IsSupportGpuOC")
    }

    pub fn get_bios_oc_mode() -> Result<i32, HwError> {
        get_int("GetBIOSOCMode")
    }
}

pub mod other_method {
    use super::*;

    const Q: &str = "SELECT * FROM LENOVO_OTHER_METHOD";

    pub fn get_support_thermal_mode() -> Result<i32, HwError> {
        let out = wmi::call_method(NS_WMI, Q, "GetSupportThermalMode", &[])?;
        row_i32(&out, "mode")
    }

    pub fn get_support_legion_zone_version() -> Result<i32, HwError> {
        let out = wmi::call_method(NS_WMI, Q, "Get_Support_LegionZone_Version", &[])?;
        row_i32(&out, "Version")
    }

    pub fn get_legion_device_support_feature() -> Result<i32, HwError> {
        let out = wmi::call_method(NS_WMI, Q, "Get_Legion_Device_Support_Feature", &[])?;
        row_i32(&out, "Status")
    }

    pub fn get_device_current_support_feature() -> Result<i32, HwError> {
        let out = wmi::call_method(NS_WMI, Q, "Get_Device_Current_Support_Feature", &[])?;
        row_i32(&out, "Flag")
    }

    pub fn set_device_current_support_feature(
        function_id: i32,
        value: i32,
    ) -> Result<i32, HwError> {
        let out = wmi::call_method(
            NS_WMI,
            Q,
            "Set_Device_Current_Support_Feature",
            &[
                ("FunctionID", WmiValue::I32(function_id)),
                ("value", WmiValue::I32(value)),
            ],
        )?;
        row_i32(&out, "ret")
    }

    pub fn set_dgpu_device_status(status: i32) -> Result<(), HwError> {
        let _ = wmi::call_method(
            NS_WMI,
            Q,
            "Set_DGPU_Device_Status",
            &[("Status", WmiValue::I32(status))],
        )?;
        Ok(())
    }

    pub fn get_feature_value(id: CapabilityId) -> Result<i32, HwError> {
        get_feature_value_raw(id.as_i32())
    }

    pub fn get_feature_value_raw(id: i32) -> Result<i32, HwError> {
        let out = wmi::call_method(NS_WMI, Q, "GetFeatureValue", &[("IDs", WmiValue::I32(id))])?;
        row_i32(&out, "Value")
    }

    pub fn set_feature_value(id: CapabilityId, value: i32) -> Result<(), HwError> {
        set_feature_value_raw(id.as_i32(), value)
    }

    pub fn set_feature_value_raw(id: i32, value: i32) -> Result<(), HwError> {
        let _ = wmi::call_method(
            NS_WMI,
            Q,
            "SetFeatureValue",
            &[("IDs", WmiValue::I32(id)), ("value", WmiValue::I32(value))],
        )?;
        Ok(())
    }
}

pub mod capability {
    use super::*;

    pub fn read_capability_00() -> Result<Vec<u64>, HwError> {
        let rows = wmi::query(NS_WMI, "SELECT * FROM LENOVO_CAPABILITY_DATA_00")?;
        let mut ids = Vec::with_capacity(rows.len());
        for row in rows {
            if let Some(id) = row.get("IDs").and_then(WmiValue::as_u64) {
                ids.push(id);
            }
        }
        Ok(ids)
    }

    pub fn read_capability_01() -> Result<Vec<RangeCapability>, HwError> {
        let rows = wmi::query(NS_WMI, "SELECT * FROM LENOVO_CAPABILITY_DATA_01")?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            if let (Some(id), Some(def), Some(min), Some(max), Some(step)) = (
                row.get("IDs").and_then(WmiValue::as_u64),
                row.get("DefaultValue").and_then(WmiValue::as_i32),
                row.get("MinValue").and_then(WmiValue::as_i32),
                row.get("MaxValue").and_then(WmiValue::as_i32),
                row.get("Step").and_then(WmiValue::as_i32),
            ) {
                out.push(RangeCapability {
                    id,
                    default_value: def,
                    min_value: min,
                    max_value: max,
                    step,
                });
            }
        }
        Ok(out)
    }

    pub fn read_discrete_data() -> Result<Vec<DiscreteCapability>, HwError> {
        let rows = wmi::query(NS_WMI, "SELECT * FROM LENOVO_DISCRETE_DATA")?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            if let (Some(id), Some(val)) = (
                row.get("IDs").and_then(WmiValue::as_u64),
                row.get("Value").and_then(WmiValue::as_i32),
            ) {
                out.push(DiscreteCapability { id, value: val });
            }
        }
        Ok(out)
    }
}

pub mod fan {
    use super::*;

    const Q_METHOD: &str = "SELECT * FROM LENOVO_FAN_METHOD";

    pub fn set_table(bytes: &[u8]) -> Result<(), HwError> {
        let _ = wmi::call_method(
            NS_WMI,
            Q_METHOD,
            "Fan_Set_Table",
            &[("FanTable", WmiValue::Bytes(bytes.to_vec()))],
        )?;
        Ok(())
    }

    pub fn get_full_speed() -> Result<bool, HwError> {
        let out = wmi::call_method(NS_WMI, Q_METHOD, "Fan_Get_FullSpeed", &[])?;
        out.get("Status")
            .and_then(WmiValue::as_bool)
            .ok_or_else(|| HwError::Wmi {
                op: "Fan_Get_FullSpeed",
                message: "missing Status field".to_string(),
            })
    }

    pub fn set_full_speed(enabled: bool) -> Result<(), HwError> {
        let _ = wmi::call_method(
            NS_WMI,
            Q_METHOD,
            "Fan_Set_FullSpeed",
            &[("Status", WmiValue::I32(i32::from(enabled)))],
        )?;
        Ok(())
    }

    pub fn get_current_sensor_temperature(sensor_id: i32) -> Result<i32, HwError> {
        let out = wmi::call_method(
            NS_WMI,
            Q_METHOD,
            "Fan_GetCurrentSensorTemperature",
            &[("SensorID", WmiValue::I32(sensor_id))],
        )?;
        row_i32(&out, "CurrentSensorTemperature")
    }

    pub fn get_current_fan_speed(fan_id: i32) -> Result<i32, HwError> {
        let out = wmi::call_method(
            NS_WMI,
            Q_METHOD,
            "Fan_GetCurrentFanSpeed",
            &[("FanID", WmiValue::I32(fan_id))],
        )?;
        row_i32(&out, "CurrentFanSpeed")
    }

    pub fn read_fan_table_data() -> Result<Vec<FanTableRow>, HwError> {
        let rows = wmi::query(NS_WMI, "SELECT * FROM LENOVO_FAN_TABLE_DATA")?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let mode = row.get("Mode").and_then(WmiValue::as_i32).unwrap_or(-1);
            let fan_id = row.get("Fan_Id").and_then(WmiValue::as_u32).unwrap_or(0) as u8;
            let sensor_id = row.get("Sensor_ID").and_then(WmiValue::as_u32).unwrap_or(0) as u8;
            let fan_speeds = row
                .get("FanTable_Data")
                .and_then(WmiValue::as_u16_vec)
                .unwrap_or_default();
            let temps = row
                .get("SensorTable_Data")
                .and_then(WmiValue::as_u16_vec)
                .unwrap_or_default();
            out.push(FanTableRow {
                mode,
                fan_id,
                sensor_id,
                fan_speeds,
                temps,
            });
        }
        Ok(out)
    }
}

pub mod lighting {
    use super::*;

    const Q_METHOD: &str = "SELECT * FROM LENOVO_LIGHTING_METHOD";

    pub fn exists(lighting_id: i32, control_interface: i32, lighting_type: i32) -> bool {
        let q = format!(
            "SELECT * FROM LENOVO_LIGHTING_DATA WHERE Lighting_ID = {lighting_id} AND Control_Interface = {control_interface} AND Lighting_Type = {lighting_type}"
        );
        wmi::exists(NS_WMI, &q)
    }

    pub fn get_status(lighting_id: i32) -> Result<(i32, i32), HwError> {
        let out = wmi::call_method(
            NS_WMI,
            Q_METHOD,
            "Get_Lighting_Current_Status",
            &[("Lighting_ID", WmiValue::I32(lighting_id))],
        )?;
        let state = row_i32(&out, "Current_State_Type")?;
        let brightness = row_i32(&out, "Current_Brightness_Level")?;
        Ok((state, brightness))
    }

    pub fn set_status(lighting_id: i32, state_type: i32, brightness: i32) -> Result<(), HwError> {
        let _ = wmi::call_method(
            NS_WMI,
            Q_METHOD,
            "Set_Lighting_Current_Status",
            &[
                ("Lighting_ID", WmiValue::I32(lighting_id)),
                ("Current_State_Type", WmiValue::I32(state_type)),
                ("Current_Brightness_Level", WmiValue::I32(brightness)),
            ],
        )?;
        Ok(())
    }
}

pub mod utility {
    use super::*;

    const Q: &str = "SELECT * FROM LENOVO_UTILITY_DATA";

    pub fn set_feature(feature_type: i32) -> Result<(), HwError> {
        let _ = wmi::call_method(
            NS_WMI,
            Q,
            "SetFeature",
            &[("featuretype", WmiValue::I32(feature_type))],
        )?;
        Ok(())
    }

    pub fn get_if_support_or_version(data_type: i32) -> Result<u32, HwError> {
        let out = wmi::call_method(
            NS_WMI,
            Q,
            "GetIfSupportOrVersion",
            &[("datatype", WmiValue::I32(data_type))],
        )?;
        row_u32(&out, "Data")
    }
}
