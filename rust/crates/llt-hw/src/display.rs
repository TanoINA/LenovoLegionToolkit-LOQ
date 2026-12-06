use std::mem::size_of;

use serde::{Deserialize, Serialize};
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_DEVICE_INFO_TYPE, DISPLAYCONFIG_MODE_INFO,
    DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, DISPLAYCONFIG_MODE_INFO_TYPE_TARGET,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED,
    DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME,
    DisplayConfigGetDeviceInfo, DisplayConfigSetDeviceInfo, GetDisplayConfigBufferSizes,
    QDC_ONLY_ACTIVE_PATHS, QDC_VIRTUAL_MODE_AWARE, QueryDisplayConfig,
};
use windows::Win32::Foundation::{LPARAM, LUID, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CDS_UPDATEREGISTRY, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_SUCCESSFUL,
    ENUM_CURRENT_SETTINGS, ENUM_DISPLAY_SETTINGS_MODE, EnumDisplaySettingsExW,
    EnumDisplaySettingsW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SC_MONITORPOWER, SendMessageW, WM_SYSCOMMAND,
};
use windows::core::PCWSTR;

use crate::HwError;

const DPI_SCALE_TABLE: &[u32] = &[100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500];

// Undocumented / Win11 CCD device info types verified from LLT.WindowsDisplayAPI
const DEVICE_INFO_GET_ADVANCED_COLOR_INFO: i32 = 9;
const DEVICE_INFO_SET_ADVANCED_COLOR_STATE: i32 = 10;
const DEVICE_INFO_GET_ADVANCED_COLOR_INFO2: i32 = 15;
const DEVICE_INFO_SET_HDR_STATE: i32 = 16;
const DEVICE_INFO_SET_WCG_STATE: i32 = 17;
const DEVICE_INFO_GET_SOURCE_DPI_SCALE: i32 = -3;
const DEVICE_INFO_SET_SOURCE_DPI_SCALE: i32 = -4;

#[repr(C)]
#[derive(Clone, Copy)]
struct DisplayConfigGetAdvancedColorInfo {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    value: u32,
    color_encoding: i32,
    bits_per_color_channel: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DisplayConfigGetAdvancedColorInfo2 {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    value: u32,
    color_encoding: i32,
    bits_per_color_channel: u32,
    active_color_mode: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DisplayConfigSetBoolState {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    value: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DisplayConfigGetSourceDpiScale {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    min_scale_steps: i32,
    current_scale_steps: i32,
    max_scale_steps: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DisplayConfigSetSourceDpiScale {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    scale_steps: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DisplayResolution {
    pub width: u32,
    pub height: u32,
}

impl DisplayResolution {
    pub fn format_cli(self) -> String {
        format!("{}x{}", self.width, self.height)
    }

    pub fn parse_cli(s: &str) -> Result<Self, HwError> {
        let (w, h) = s
            .split_once('x')
            .or_else(|| s.split_once('X'))
            .ok_or_else(|| HwError::InvalidInput(format!("invalid resolution '{s}'")))?;
        let width = w
            .trim()
            .parse::<u32>()
            .map_err(|_| HwError::InvalidInput(format!("invalid width in '{s}'")))?;
        let height = h
            .trim()
            .parse::<u32>()
            .map_err(|_| HwError::InvalidInput(format!("invalid height in '{s}'")))?;
        Ok(Self { width, height })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdvancedColorStatus {
    pub hdr_supported: bool,
    pub hdr_enabled: bool,
    pub hdr_force_disabled: bool,
    pub acm_supported: bool,
    pub acm_enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveDisplayInfo {
    pub gdi_device_name: String,
    pub friendly_name: String,
    pub adapter_luid_low: u32,
    pub adapter_luid_high: i32,
    pub source_id: u32,
    pub target_id: u32,
    pub is_internal: bool,
    pub width: u32,
    pub height: u32,
    pub refresh_rate_hz: u32,
}

impl ActiveDisplayInfo {
    fn adapter_luid(&self) -> LUID {
        LUID {
            LowPart: self.adapter_luid_low,
            HighPart: self.adapter_luid_high,
        }
    }
}

pub fn enumerate_active_displays() -> Result<Vec<ActiveDisplayInfo>, HwError> {
    let flags = QDC_ONLY_ACTIVE_PATHS | QDC_VIRTUAL_MODE_AWARE;
    let mut path_count = 0u32;
    let mut mode_count = 0u32;

    // SAFETY: Queries required buffer sizes for active display paths and modes.
    let size_err = unsafe { GetDisplayConfigBufferSizes(flags, &mut path_count, &mut mode_count) };
    if size_err.0 != 0 {
        return Err(HwError::Win32 {
            op: "GetDisplayConfigBufferSizes",
            message: format!("Win32 error {}", size_err.0),
        });
    }

    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];

    // SAFETY: Populates `paths` and `modes` buffers sized by `GetDisplayConfigBufferSizes`.
    let query_err = unsafe {
        QueryDisplayConfig(
            flags,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        )
    };
    if query_err.0 != 0 {
        return Err(HwError::Win32 {
            op: "QueryDisplayConfig",
            message: format!("Win32 error {}", query_err.0),
        });
    }

    paths.truncate(path_count as usize);
    modes.truncate(mode_count as usize);

    let mut out = Vec::with_capacity(paths.len());
    for path in &paths {
        let adapter_id = path.sourceInfo.adapterId;
        let source_id = path.sourceInfo.id;
        let target_id = path.targetInfo.id;

        let gdi_device_name = get_source_gdi_name(adapter_id, source_id).unwrap_or_default();
        let friendly_name = get_target_friendly_name(adapter_id, target_id).unwrap_or_default();

        let tech = path.targetInfo.outputTechnology;
        let is_internal = tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS
            || tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED
            || tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED
            || tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL;

        let (mut width, mut height) = (0u32, 0u32);
        let mut refresh_rate_hz = 0u32;

        // Read resolution from matching source mode if available
        let src_idx = unsafe { path.sourceInfo.Anonymous.modeInfoIdx } as usize;
        if let Some(m) = modes.get(src_idx)
            && m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE
        {
            let src = unsafe { m.Anonymous.sourceMode };
            width = src.width;
            height = src.height;
        }

        // Read vertical refresh rate from target mode signal info
        let tgt_idx = unsafe { path.targetInfo.Anonymous.modeInfoIdx } as usize;
        if let Some(m) = modes.get(tgt_idx)
            && m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_TARGET
        {
            let tgt = unsafe { m.Anonymous.targetMode };
            let vsync = tgt.targetVideoSignalInfo.vSyncFreq;
            if vsync.Denominator > 0 {
                refresh_rate_hz =
                    ((f64::from(vsync.Numerator) / f64::from(vsync.Denominator)).round()) as u32;
            }
        }

        // Fallback to GDI current settings for exact active resolution/Hz if needed
        if (width == 0 || refresh_rate_hz == 0)
            && !gdi_device_name.is_empty()
            && let Ok(dm) = get_current_devmode(&gdi_device_name)
        {
            if width == 0 {
                width = dm.dmPelsWidth;
                height = dm.dmPelsHeight;
            }
            if refresh_rate_hz == 0 {
                refresh_rate_hz = dm.dmDisplayFrequency;
            }
        }

        out.push(ActiveDisplayInfo {
            gdi_device_name,
            friendly_name,
            adapter_luid_low: adapter_id.LowPart,
            adapter_luid_high: adapter_id.HighPart,
            source_id,
            target_id,
            is_internal,
            width,
            height,
            refresh_rate_hz,
        });
    }

    Ok(out)
}

pub fn get_internal_display() -> Result<ActiveDisplayInfo, HwError> {
    let all = enumerate_active_displays()?;
    if let Some(internal) = all.iter().find(|d| d.is_internal) {
        return Ok(internal.clone());
    }
    all.into_iter()
        .next()
        .ok_or_else(|| HwError::Unsupported("no active display found".to_string()))
}

pub fn get_supported_resolutions(
    display: &ActiveDisplayInfo,
) -> Result<Vec<DisplayResolution>, HwError> {
    let current = get_current_devmode(&display.gdi_device_name)?;
    let wide = to_wide_null(&display.gdi_device_name);
    let mut set = std::collections::BTreeSet::new();

    for idx in 0u32..512 {
        let mut dm = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        // SAFETY: Enumerates supported display modes for GDI device name.
        if !unsafe {
            EnumDisplaySettingsW(
                PCWSTR(wide.as_ptr()),
                ENUM_DISPLAY_SETTINGS_MODE(idx),
                &mut dm,
            )
        }
        .as_bool()
        {
            break;
        }
        if dm.dmBitsPerPel == current.dmBitsPerPel
            && dm.dmDisplayFrequency == current.dmDisplayFrequency
            && dm.dmPelsWidth.max(dm.dmPelsHeight) >= 1000
        {
            set.insert(DisplayResolution {
                width: dm.dmPelsWidth,
                height: dm.dmPelsHeight,
            });
        }
    }

    Ok(set.into_iter().collect())
}

pub fn get_supported_refresh_rates(display: &ActiveDisplayInfo) -> Result<Vec<u32>, HwError> {
    let current = get_current_devmode(&display.gdi_device_name)?;
    let wide = to_wide_null(&display.gdi_device_name);
    let mut set = std::collections::BTreeSet::new();

    for idx in 0u32..512 {
        let mut dm = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        // SAFETY: Enumerates supported display modes for GDI device name.
        if !unsafe {
            EnumDisplaySettingsW(
                PCWSTR(wide.as_ptr()),
                ENUM_DISPLAY_SETTINGS_MODE(idx),
                &mut dm,
            )
        }
        .as_bool()
        {
            break;
        }
        if dm.dmPelsWidth == current.dmPelsWidth
            && dm.dmPelsHeight == current.dmPelsHeight
            && dm.dmBitsPerPel == current.dmBitsPerPel
            && dm.dmDisplayFrequency > 0
        {
            set.insert(dm.dmDisplayFrequency);
        }
    }

    Ok(set.into_iter().collect())
}

pub fn set_resolution(display: &ActiveDisplayInfo, res: DisplayResolution) -> Result<(), HwError> {
    let mut dm = get_current_devmode(&display.gdi_device_name)?;
    dm.dmPelsWidth = res.width;
    dm.dmPelsHeight = res.height;
    apply_devmode(&display.gdi_device_name, &dm)
}

pub fn set_refresh_rate(display: &ActiveDisplayInfo, hz: u32) -> Result<(), HwError> {
    let mut dm = get_current_devmode(&display.gdi_device_name)?;
    dm.dmDisplayFrequency = hz;
    apply_devmode(&display.gdi_device_name, &dm)
}

pub fn get_advanced_color_status(
    display: &ActiveDisplayInfo,
) -> Result<AdvancedColorStatus, HwError> {
    // Prefer Win11 DisplayConfigGetAdvancedColorInfo2 (Type=15, Size=36)
    let mut info2 = DisplayConfigGetAdvancedColorInfo2 {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(DEVICE_INFO_GET_ADVANCED_COLOR_INFO2),
            size: size_of::<DisplayConfigGetAdvancedColorInfo2>() as u32,
            adapterId: display.adapter_luid(),
            id: display.target_id,
        },
        value: 0,
        color_encoding: 0,
        bits_per_color_channel: 0,
        active_color_mode: 0,
    };

    // SAFETY: `info2.header` is sized by exact `size_of::<DisplayConfigGetAdvancedColorInfo2>()` (36 bytes).
    let rc2 = unsafe { DisplayConfigGetDeviceInfo(&mut info2.header) };
    if rc2 == 0 {
        let v = info2.value;
        return Ok(AdvancedColorStatus {
            hdr_supported: (v & 0x10) != 0,
            hdr_enabled: (v & 0x20) != 0 || info2.active_color_mode == 2,
            hdr_force_disabled: false,
            acm_supported: (v & 0x40) != 0,
            acm_enabled: (v & 0x80) != 0,
        });
    }

    // Fallback to Win10 DisplayConfigGetAdvancedColorInfo (Type=9, Size=32)
    let mut info1 = DisplayConfigGetAdvancedColorInfo {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(DEVICE_INFO_GET_ADVANCED_COLOR_INFO),
            size: size_of::<DisplayConfigGetAdvancedColorInfo>() as u32,
            adapterId: display.adapter_luid(),
            id: display.target_id,
        },
        value: 0,
        color_encoding: 0,
        bits_per_color_channel: 0,
    };

    // SAFETY: `info1.header` is sized by exact `size_of::<DisplayConfigGetAdvancedColorInfo>()` (32 bytes).
    let rc1 = unsafe { DisplayConfigGetDeviceInfo(&mut info1.header) };
    if rc1 != 0 {
        return Err(HwError::Win32 {
            op: "DisplayConfigGetDeviceInfo(AdvancedColorInfo)",
            message: format!("Win32 error {rc1}"),
        });
    }
    let v = info1.value;
    Ok(AdvancedColorStatus {
        hdr_supported: (v & 0x1) != 0,
        hdr_enabled: (v & 0x2) != 0,
        hdr_force_disabled: (v & 0x8) != 0,
        acm_supported: false,
        acm_enabled: false,
    })
}

pub fn set_hdr_enabled(display: &ActiveDisplayInfo, enabled: bool) -> Result<(), HwError> {
    let mut req = DisplayConfigSetBoolState {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(DEVICE_INFO_SET_HDR_STATE),
            size: size_of::<DisplayConfigSetBoolState>() as u32,
            adapterId: display.adapter_luid(),
            id: display.target_id,
        },
        value: u32::from(enabled),
    };
    // SAFETY: `req.header.size` matches `size_of::<DisplayConfigSetBoolState>()` (24 bytes).
    let rc = unsafe { DisplayConfigSetDeviceInfo(&req.header) };
    if rc == 0 {
        return Ok(());
    }

    // Fallback to legacy SetAdvancedColorState (Type=10)
    req.header.r#type = DISPLAYCONFIG_DEVICE_INFO_TYPE(DEVICE_INFO_SET_ADVANCED_COLOR_STATE);
    // SAFETY: Legacy Win10 HDR setter with identical 24-byte layout.
    let rc2 = unsafe { DisplayConfigSetDeviceInfo(&req.header) };
    if rc2 == 0 {
        Ok(())
    } else {
        Err(HwError::Win32 {
            op: "DisplayConfigSetDeviceInfo(HDR)",
            message: format!("Win32 error {rc2}"),
        })
    }
}

pub fn set_acm_enabled(display: &ActiveDisplayInfo, enabled: bool) -> Result<(), HwError> {
    let req = DisplayConfigSetBoolState {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(DEVICE_INFO_SET_WCG_STATE),
            size: size_of::<DisplayConfigSetBoolState>() as u32,
            adapterId: display.adapter_luid(),
            id: display.target_id,
        },
        value: u32::from(enabled),
    };
    // SAFETY: `req.header.size` matches `size_of::<DisplayConfigSetBoolState>()` (24 bytes).
    let rc = unsafe { DisplayConfigSetDeviceInfo(&req.header) };
    if rc == 0 {
        Ok(())
    } else {
        Err(HwError::Win32 {
            op: "DisplayConfigSetDeviceInfo(WCG/ACM)",
            message: format!("Win32 error {rc}"),
        })
    }
}

pub fn get_dpi_scale(display: &ActiveDisplayInfo) -> Result<(u32, Vec<u32>), HwError> {
    let mut info = DisplayConfigGetSourceDpiScale {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(DEVICE_INFO_GET_SOURCE_DPI_SCALE),
            size: size_of::<DisplayConfigGetSourceDpiScale>() as u32,
            adapterId: display.adapter_luid(),
            id: display.source_id,
        },
        min_scale_steps: 0,
        current_scale_steps: 0,
        max_scale_steps: 0,
    };
    // SAFETY: Queries undocumented Win10/11 DPI scale info (Type=-3, Size=32).
    let rc = unsafe { DisplayConfigGetDeviceInfo(&mut info.header) };
    if rc != 0 {
        return Err(HwError::Win32 {
            op: "DisplayConfigGetDeviceInfo(SourceDpiScale)",
            message: format!("Win32 error {rc}"),
        });
    }

    let recommended_idx = (-info.min_scale_steps).clamp(0, (DPI_SCALE_TABLE.len() - 1) as i32);
    let current_idx = (recommended_idx + info.current_scale_steps)
        .clamp(0, (DPI_SCALE_TABLE.len() - 1) as i32) as usize;
    let max_idx = (recommended_idx + info.max_scale_steps)
        .clamp(0, (DPI_SCALE_TABLE.len() - 1) as i32) as usize;

    let current = DPI_SCALE_TABLE[current_idx];
    let available = DPI_SCALE_TABLE[..=max_idx].to_vec();
    Ok((current, available))
}

pub fn set_dpi_scale(display: &ActiveDisplayInfo, scale_percent: u32) -> Result<(), HwError> {
    let target_idx = DPI_SCALE_TABLE
        .iter()
        .position(|&s| s == scale_percent)
        .ok_or_else(|| HwError::InvalidInput(format!("unsupported DPI scale {scale_percent}")))?;

    let mut info = DisplayConfigGetSourceDpiScale {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(DEVICE_INFO_GET_SOURCE_DPI_SCALE),
            size: size_of::<DisplayConfigGetSourceDpiScale>() as u32,
            adapterId: display.adapter_luid(),
            id: display.source_id,
        },
        min_scale_steps: 0,
        current_scale_steps: 0,
        max_scale_steps: 0,
    };
    // SAFETY: Queries current recommended offset before setting relative DPI steps.
    let rc = unsafe { DisplayConfigGetDeviceInfo(&mut info.header) };
    if rc != 0 {
        return Err(HwError::Win32 {
            op: "DisplayConfigGetDeviceInfo(SourceDpiScale)",
            message: format!("Win32 error {rc}"),
        });
    }

    let recommended_idx = -info.min_scale_steps;
    let relative_steps = (target_idx as i32) - recommended_idx;

    let req = DisplayConfigSetSourceDpiScale {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(DEVICE_INFO_SET_SOURCE_DPI_SCALE),
            size: size_of::<DisplayConfigSetSourceDpiScale>() as u32,
            adapterId: display.adapter_luid(),
            id: display.source_id,
        },
        scale_steps: relative_steps,
    };
    // SAFETY: Sets source DPI scale steps (Type=-4, Size=24).
    let set_rc = unsafe { DisplayConfigSetDeviceInfo(&req.header) };
    if set_rc == 0 {
        Ok(())
    } else {
        Err(HwError::Win32 {
            op: "DisplayConfigSetDeviceInfo(SourceDpiScale)",
            message: format!("Win32 error {set_rc}"),
        })
    }
}

pub fn turn_off_monitors() {
    // SAFETY: Broadcasts `WM_SYSCOMMAND / SC_MONITORPOWER = 2` (power off) matching C# NativeWindowsMessageListener.
    unsafe {
        let _ = SendMessageW(
            HWND_BROADCAST,
            WM_SYSCOMMAND,
            Some(WPARAM(SC_MONITORPOWER as usize)),
            Some(LPARAM(2)),
        );
    }
}

fn get_source_gdi_name(adapter_id: LUID, source_id: u32) -> Option<String> {
    let mut info = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
            adapterId: adapter_id,
            id: source_id,
        },
        ..Default::default()
    };
    // SAFETY: `info.header.size` matches `size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>()`.
    if unsafe { DisplayConfigGetDeviceInfo(&mut info.header) } == 0 {
        let end = info
            .viewGdiDeviceName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.viewGdiDeviceName.len());
        Some(String::from_utf16_lossy(&info.viewGdiDeviceName[..end]))
    } else {
        None
    }
}

fn get_target_friendly_name(adapter_id: LUID, target_id: u32) -> Option<String> {
    let mut info = DISPLAYCONFIG_TARGET_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
            adapterId: adapter_id,
            id: target_id,
        },
        ..Default::default()
    };
    // SAFETY: `info.header.size` matches `size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>()`.
    if unsafe { DisplayConfigGetDeviceInfo(&mut info.header) } == 0 {
        let end = info
            .monitorFriendlyDeviceName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.monitorFriendlyDeviceName.len());
        Some(String::from_utf16_lossy(
            &info.monitorFriendlyDeviceName[..end],
        ))
    } else {
        None
    }
}

fn get_current_devmode(gdi_name: &str) -> Result<DEVMODEW, HwError> {
    let wide = to_wide_null(gdi_name);
    let mut dm = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: Reads active GDI display settings for `gdi_name`.
    let ok = unsafe {
        EnumDisplaySettingsExW(
            PCWSTR(wide.as_ptr()),
            ENUM_CURRENT_SETTINGS,
            &mut dm,
            Default::default(),
        )
    };
    if ok.as_bool() {
        Ok(dm)
    } else {
        Err(HwError::Win32 {
            op: "EnumDisplaySettingsExW",
            message: format!("failed to query current mode for {gdi_name}"),
        })
    }
}

fn apply_devmode(gdi_name: &str, dm: &DEVMODEW) -> Result<(), HwError> {
    let wide = to_wide_null(gdi_name);
    // SAFETY: Applies updated resolution/frequency to `gdi_name` and persists to registry.
    let rc = unsafe {
        ChangeDisplaySettingsExW(
            PCWSTR(wide.as_ptr()),
            Some(dm),
            None,
            CDS_UPDATEREGISTRY,
            None,
        )
    };
    if rc == DISP_CHANGE_SUCCESSFUL {
        Ok(())
    } else {
        Err(HwError::Win32 {
            op: "ChangeDisplaySettingsExW",
            message: format!("DISP_CHANGE code {}", rc.0),
        })
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_config_abi_struct_sizes_match_windows_spec() {
        assert_eq!(size_of::<DISPLAYCONFIG_DEVICE_INFO_HEADER>(), 20);
        assert_eq!(size_of::<DisplayConfigGetAdvancedColorInfo>(), 32);
        assert_eq!(size_of::<DisplayConfigGetAdvancedColorInfo2>(), 36);
        assert_eq!(size_of::<DisplayConfigSetBoolState>(), 24);
        assert_eq!(size_of::<DisplayConfigGetSourceDpiScale>(), 32);
        assert_eq!(size_of::<DisplayConfigSetSourceDpiScale>(), 24);
    }

    #[test]
    fn resolution_cli_roundtrip() {
        let parsed = DisplayResolution::parse_cli("2560x1600").ok();
        assert_eq!(
            parsed,
            Some(DisplayResolution {
                width: 2560,
                height: 1600
            })
        );
        assert_eq!(
            parsed.map(DisplayResolution::format_cli).as_deref(),
            Some("2560x1600")
        );
    }

    #[test]
    fn live_display_enumeration_succeeds() {
        let displays = enumerate_active_displays();
        assert!(
            displays.is_ok(),
            "enumerate_active_displays failed: {displays:?}"
        );
    }
}
