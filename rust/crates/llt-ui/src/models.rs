//! Pure, unit-testable view models and domain helpers for `llt-ui`:
//! - 10-point monotonic `FanCurveModel` (matches `FanCurveControl.cs` + `FanTable`)
//! - OSD threshold severity evaluator (matches `OsdWindowBase.cs` + `osd.json`)
//! - 4-Zone RGB & Spectrum preset helpers
//! - Localized UI string bundle bridging `llt-core::i18n::LocalizationCatalog` (29 locales).

use llt_core::i18n::LocalizationCatalog;
use llt_core::settings::schemas::OsdSettingsStore;
use llt_core::settings::types::FanTable;
use llt_hw::god_mode::{MIN_FAN_SPEEDS_LEGION, fan_table_from_speeds};

/// 10-point monotonic fan curve model matching `FanCurveControl.xaml.cs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FanCurveModel {
    /// 10 normalized slider values `0..=10`.
    pub points: [u16; 10],
    /// Hardware minimum allowed value per point (`0..=10`).
    pub min_points: [u16; 10],
    /// Temperature axis labels (deg C) per point.
    pub temps_c: [u16; 10],
    /// RPM lookup corresponding to slider level `0..=10`.
    pub rpm_scale: [u16; 11],
}

impl Default for FanCurveModel {
    fn default() -> Self {
        Self {
            points: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
            min_points: MIN_FAN_SPEEDS_LEGION,
            temps_c: [40, 45, 50, 55, 60, 65, 70, 75, 80, 85],
            rpm_scale: [
                0, 1400, 1800, 2200, 2600, 3000, 3400, 3800, 4200, 4600, 5000,
            ],
        }
    }
}

impl FanCurveModel {
    pub fn from_fan_table(table: &FanTable) -> Self {
        let mut model = Self::default();
        let raw = [
            table.fss0, table.fss1, table.fss2, table.fss3, table.fss4, table.fss5, table.fss6,
            table.fss7, table.fss8, table.fss9,
        ];
        if raw.iter().any(|&v| v > 0) {
            for (i, &v) in raw.iter().enumerate() {
                model.points[i] = v.min(10).max(model.min_points[i]);
            }
            model.enforce_monotonic_from(0);
        }
        model
    }

    pub fn to_fan_table(&self) -> FanTable {
        fan_table_from_speeds(self.points)
    }

    /// Updates point `idx` while enforcing exact C# `FanCurveControl` invariants:
    /// 1. Clamped to `[min_points[idx], 10]`.
    /// 2. Non-decreasing curve: all points `< idx` are clamped `<= val`, and all points `> idx` are raised `>= val`.
    pub fn set_point(&mut self, idx: usize, value: u16) {
        if idx >= 10 {
            return;
        }
        let clamped = value.clamp(self.min_points[idx], 10);
        self.points[idx] = clamped;

        // Propagate backwards: earlier points cannot exceed `points[idx]`.
        for i in (0..idx).rev() {
            let cap = self.points[i + 1];
            if self.points[i] > cap {
                self.points[i] = cap.max(self.min_points[i]);
            }
        }
        // Propagate forwards: later points cannot be below `points[idx]`.
        for i in (idx + 1)..10 {
            let floor = self.points[i - 1].max(self.min_points[i]);
            if self.points[i] < floor {
                self.points[i] = floor.min(10);
            }
        }
    }

    pub fn enforce_monotonic_from(&mut self, start: usize) {
        for i in start..10 {
            let prev = if i > 0 { self.points[i - 1] } else { 0 };
            self.points[i] = self.points[i].max(prev).max(self.min_points[i]).min(10);
        }
    }

    pub fn reset_default(&mut self) {
        let def = Self::default();
        self.points = def.points;
    }

    pub fn rpm_for_point(&self, idx: usize) -> u16 {
        let level = self.points.get(idx).copied().unwrap_or(0) as usize;
        self.rpm_scale.get(level).copied().unwrap_or(0)
    }

    pub fn tooltip_for_point(&self, idx: usize) -> String {
        if idx >= 10 {
            return String::new();
        }
        format!("{} C @ {} RPM", self.temps_c[idx], self.rpm_for_point(idx))
    }
}

// ---------------------------------------------------------------------------
// OSD Threshold Severity Evaluator
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OsdSeverity {
    Normal,
    Warning,
    Critical,
}

pub fn evaluate_temp_severity(temp_c: f32, cfg: &OsdSettingsStore) -> OsdSeverity {
    if temp_c < 0.0 {
        return OsdSeverity::Normal;
    }
    if temp_c >= cfg.temp_threshold_critical as f32 {
        OsdSeverity::Critical
    } else if temp_c >= cfg.temp_threshold_warning as f32 {
        OsdSeverity::Warning
    } else {
        OsdSeverity::Normal
    }
}

pub fn evaluate_usage_severity(usage_pct: f32, cfg: &OsdSettingsStore) -> OsdSeverity {
    if usage_pct < 0.0 {
        return OsdSeverity::Normal;
    }
    if usage_pct >= cfg.usage_threshold_critical as f32 {
        OsdSeverity::Critical
    } else if usage_pct >= cfg.usage_threshold_warning as f32 {
        OsdSeverity::Warning
    } else {
        OsdSeverity::Normal
    }
}

pub fn evaluate_fps_severity(fps: f64, cfg: &OsdSettingsStore) -> OsdSeverity {
    if fps <= 0.0 {
        return OsdSeverity::Normal;
    }
    if fps < cfg.fps_threshold_critical as f64 {
        OsdSeverity::Critical
    } else {
        OsdSeverity::Normal
    }
}

pub fn evaluate_low_fps_severity(fps: f64, low_fps: f64, cfg: &OsdSettingsStore) -> OsdSeverity {
    if fps <= 0.0 || low_fps <= 0.0 {
        return OsdSeverity::Normal;
    }
    if low_fps < cfg.fps_threshold_critical as f64 {
        OsdSeverity::Critical
    } else if (fps - low_fps) >= cfg.low_fps_delta_threshold as f64 {
        OsdSeverity::Warning
    } else {
        OsdSeverity::Normal
    }
}

// ---------------------------------------------------------------------------
// Localized UI String Bundle (`llt-core::i18n` 29-locale bridge)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct UiStrings {
    pub locale: String,
    pub available_locales: Vec<String>,
    pub nav_dashboard: String,
    pub nav_keyboard: String,
    pub nav_battery: String,
    pub nav_automation: String,
    pub nav_macro: String,
    pub nav_packages: String,
    pub nav_pluto: String,
    pub nav_settings: String,
    pub nav_donate: String,
    pub nav_about: String,
    pub section_power: String,
    pub section_graphics: String,
    pub section_display: String,
    pub section_other: String,
    pub power_mode: String,
    pub battery_mode: String,
    pub hybrid_mode: String,
    pub discrete_gpu: String,
    pub overclock_gpu: String,
    pub resolution: String,
    pub refresh_rate: String,
    pub hdr: String,
    pub overdrive: String,
    pub touchpad_lock: String,
    pub fn_lock: String,
    pub win_key_lock: String,
    pub open_label: String,
    pub close_label: String,
}

impl UiStrings {
    pub fn from_catalog(catalog: &mut LocalizationCatalog, locale: &str) -> Self {
        catalog.set_active_locale(locale);
        let t = |cat: &LocalizationCatalog, key: &str, fallback: &str| -> String {
            let val = cat.get(key);
            if val == key {
                fallback.to_string()
            } else {
                val.to_string()
            }
        };
        let mut available_locales = catalog.available_locales();
        if available_locales.is_empty() {
            available_locales.push("en".to_string());
        }
        Self {
            locale: catalog.active_locale().to_string(),
            available_locales,
            nav_dashboard: t(catalog, "DashboardPage_Title", "Dashboard"),
            nav_keyboard: t(catalog, "KeyboardBacklightPage_Title", "Keyboard"),
            nav_battery: t(catalog, "BatteryPage_Title", "Battery"),
            nav_automation: t(catalog, "AutomationPage_Title", "Automation"),
            nav_macro: t(catalog, "MacroPage_Title", "Macro"),
            nav_packages: t(catalog, "PackagesPage_Title", "Packages"),
            nav_pluto: "Pluto & Plugins".to_string(),
            nav_settings: t(catalog, "SettingsPage_Title", "Settings"),
            nav_donate: t(catalog, "DonatePage_Title", "Donate"),
            nav_about: t(catalog, "AboutPage_Title", "About"),
            section_power: t(catalog, "DashboardGroupType_Power", "Power"),
            section_graphics: t(catalog, "DashboardGroupType_Graphics", "Graphics"),
            section_display: t(catalog, "DashboardGroupType_Display", "Display"),
            section_other: t(catalog, "DashboardGroupType_Other", "Other"),
            power_mode: t(catalog, "PowerModeControl_Title", "Power Mode"),
            battery_mode: t(catalog, "BatteryModeControl_Title", "Battery Mode"),
            hybrid_mode: t(catalog, "HybridModeControl_Title", "GPU Working Mode"),
            discrete_gpu: t(catalog, "DiscreteGPUControl_Title", "Discrete GPU"),
            overclock_gpu: t(
                catalog,
                "OverclockDiscreteGPUControl_Title",
                "Overclock GPU",
            ),
            resolution: t(catalog, "ResolutionControl_Title", "Resolution"),
            refresh_rate: t(catalog, "RefreshRateControl_Title", "Refresh Rate"),
            hdr: t(catalog, "HDRControl_Title", "HDR"),
            overdrive: t(catalog, "OverDriveControl_Title", "Over Drive"),
            touchpad_lock: t(catalog, "TouchpadLockControl_Title", "Touchpad Lock"),
            fn_lock: t(catalog, "FnLockControl_Title", "Fn Lock"),
            win_key_lock: t(catalog, "WinKeyLockControl_Title", "Win Key"),
            open_label: t(catalog, "Open", "Open"),
            close_label: t(catalog, "Close", "Close"),
        }
    }
}

/// Real hardware state fetched asynchronously on startup (off the GUI thread) to hydrate
/// Dashboard, Keyboard, Packages, and Settings controls accurately.
#[derive(Debug, Clone)]
pub struct HardwareHydration {
    pub power_mode_idx: i32,
    pub battery_mode_idx: i32,
    pub always_on_usb_idx: i32,
    pub hybrid_mode_idx: i32,
    pub hdr_on: bool,
    pub over_drive_on: bool,
    pub acm_on: bool,
    pub mic_on: bool,
    pub touchpad_locked: bool,
    pub fn_locked: bool,
    pub win_key_locked: bool,
    pub white_kb_idx: i32,
    pub resolutions: Vec<String>,
    pub selected_res_idx: i32,
    pub refresh_rates: Vec<String>,
    pub selected_rr_idx: i32,
    pub dpi_scales: Vec<String>,
    pub selected_dpi_idx: i32,
    pub autorun_idx: i32,
    pub machine_type: String,
    pub four_zone_supported: bool,
    pub spectrum_supported: bool,
}

impl Default for HardwareHydration {
    fn default() -> Self {
        Self {
            power_mode_idx: 1,
            battery_mode_idx: 1,
            always_on_usb_idx: 0,
            hybrid_mode_idx: 0,
            hdr_on: false,
            over_drive_on: false,
            acm_on: false,
            mic_on: true,
            touchpad_locked: false,
            fn_locked: false,
            win_key_locked: false,
            white_kb_idx: 0,
            resolutions: vec!["1920x1080".to_string()],
            selected_res_idx: 0,
            refresh_rates: vec!["60 Hz".to_string(), "144 Hz".to_string()],
            selected_rr_idx: 0,
            dpi_scales: vec!["100%".to_string(), "125%".to_string(), "150%".to_string()],
            selected_dpi_idx: 0,
            autorun_idx: 0,
            machine_type: String::new(),
            four_zone_supported: false,
            spectrum_supported: false,
        }
    }
}

/// Parses a `#RRGGBB` or `#AARRGGBB` hex color string into `(r, g, b)`.
pub fn parse_hex_rgb(hex: &str, fallback: (u8, u8, u8)) -> (u8, u8, u8) {
    let trimmed = hex.trim().trim_start_matches('#');
    let rgb_hex = if trimmed.len() == 8 {
        &trimmed[2..]
    } else {
        trimmed
    };
    if rgb_hex.len() != 6 {
        return fallback;
    }
    let Ok(r) = u8::from_str_radix(&rgb_hex[0..2], 16) else {
        return fallback;
    };
    let Ok(g) = u8::from_str_radix(&rgb_hex[2..4], 16) else {
        return fallback;
    };
    let Ok(b) = u8::from_str_radix(&rgb_hex[4..6], 16) else {
        return fallback;
    };
    (r, g, b)
}

#[cfg(test)]
#[allow(clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn fan_curve_enforces_monotonic_and_min_curve_invariants() {
        let mut curve = FanCurveModel::default();
        // Push point 3 up to 8 -> points 4..9 must rise to at least 8
        curve.set_point(3, 8);
        assert_eq!(curve.points[3], 8);
        for i in 4..10 {
            assert!(curve.points[i] >= 8);
        }
        // Pull point 6 down to 5 -> points 3..5 must drop to 5 (respecting min_points)
        curve.set_point(6, 5);
        assert_eq!(curve.points[6], 5);
        assert!(curve.points[5] <= 5);
        assert!(curve.points[4] <= 5);
        // Hardware min_point floor cannot be violated
        curve.set_point(9, 0);
        assert_eq!(curve.points[9], curve.min_points[9]);

        let table = curve.to_fan_table();
        assert_eq!(table.fstl, 10);
        let restored = FanCurveModel::from_fan_table(&table);
        assert_eq!(restored.points, curve.points);
    }

    #[test]
    fn hex_rgb_parser_supports_rrggbb_aarrggbb_and_fallback() {
        assert_eq!(parse_hex_rgb("#1E2A3C", (0, 0, 0)), (0x1E, 0x2A, 0x3C));
        assert_eq!(parse_hex_rgb("#FF76B9FF", (0, 0, 0)), (0x76, 0xB9, 0xFF));
        assert_eq!(parse_hex_rgb("invalid", (9, 8, 7)), (9, 8, 7));
    }

    #[test]
    fn osd_threshold_evaluator_matches_csharp_defaults() {
        let cfg = OsdSettingsStore::default();
        assert_eq!(evaluate_temp_severity(60.0, &cfg), OsdSeverity::Normal);
        assert_eq!(evaluate_temp_severity(75.0, &cfg), OsdSeverity::Warning);
        assert_eq!(evaluate_temp_severity(90.0, &cfg), OsdSeverity::Critical);
        assert_eq!(evaluate_usage_severity(70.0, &cfg), OsdSeverity::Warning);
        assert_eq!(evaluate_usage_severity(90.0, &cfg), OsdSeverity::Critical);
        assert_eq!(evaluate_fps_severity(25.0, &cfg), OsdSeverity::Critical);
        assert_eq!(
            evaluate_low_fps_severity(120.0, 80.0, &cfg),
            OsdSeverity::Warning
        );
    }
}
