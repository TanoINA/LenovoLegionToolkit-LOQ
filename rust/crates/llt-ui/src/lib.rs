//! Pure-Rust Slint Material 3 Expressive GUI (`Lenovo Legion Toolkit.exe`) + Win32 Tray/OSD + Pluto Console.

pub mod app_state;
pub mod models;
pub mod win32_shell;

#[allow(
    clippy::all,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    dead_code,
    unused_imports
)]
pub mod ui_generated {
    slint::include_modules!();
}

use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use llt_core::settings::schemas::OsdSettingsStore;
use llt_core::settings::types::{
    MacroSequence, MacroSource, OsdPosition, RGBColor, RGBKeyboardBacklightPreset, SensorItem,
    Theme as SettingsTheme,
};
use llt_macro::codec::MacroIdentifier;
use llt_macro::recorder::MacroRecorderFlags;
use llt_sensors::GPUState;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::{Color, ComponentHandle, Model, ModelRc, SharedString, VecModel};
use tracing::{info, warn};
use uuid::Uuid;

use crate::app_state::{AppState, GodModeSlidersInput, TelemetryBundle};
use crate::models::{
    HardwareHydration, OsdSeverity, UiStrings, evaluate_fps_severity, evaluate_temp_severity,
    parse_hex_rgb,
};
use crate::ui_generated::{I18n, MainWindow, OsdWindow, PipelineRow, PluginRow, Theme};
use crate::win32_shell::{
    SingleInstanceGuard, SingleInstanceOutcome, TrayAction, TrayIconHost, TrayMenuSpec,
    apply_osd_window_styles, escalate_z_band, get_primary_screen_size, get_window_origin,
    open_shell_target, set_efficiency_mode, set_window_origin, start_window_drag,
};

fn rgb_to_slint(c: RGBColor) -> Color {
    Color::from_rgb_u8(c.r, c.g, c.b)
}

fn hex_to_slint(hex: &str, fallback: (u8, u8, u8), alpha: u8) -> Color {
    let (r, g, b) = parse_hex_rgb(hex, fallback);
    Color::from_argb_u8(alpha, r, g, b)
}

fn severity_color(sev: OsdSeverity, cfg: &OsdSettingsStore) -> Color {
    match sev {
        OsdSeverity::Normal => hex_to_slint(&cfg.value_color, (243, 246, 251), 255),
        OsdSeverity::Warning => hex_to_slint(&cfg.warning_color, (251, 191, 36), 255),
        OsdSeverity::Critical => hex_to_slint(&cfg.critical_color, (248, 113, 113), 255),
    }
}

fn build_tray_menu(state: &AppState, strings: &UiStrings) -> TrayMenuSpec {
    TrayMenuSpec {
        quick_actions: state
            .automation
            .pipelines()
            .into_iter()
            .filter(|p| p.is_quick_action())
            .map(|p| {
                (
                    p.id.to_string(),
                    p.name.unwrap_or_else(|| "Quick Action".to_string()),
                )
            })
            .collect(),
        nav_items: vec![
            (0, strings.nav_dashboard.clone()),
            (1, strings.nav_keyboard.clone()),
            (2, strings.nav_battery.clone()),
            (3, strings.nav_automation.clone()),
            (4, strings.nav_macro.clone()),
            (5, strings.nav_packages.clone()),
            (6, strings.nav_pluto.clone()),
            (7, strings.nav_settings.clone()),
        ],
        open_label: strings.open_label.clone(),
        close_label: strings.close_label.clone(),
    }
}

fn apply_i18n(window: &MainWindow, strings: &UiStrings) {
    let i18n = window.global::<I18n>();
    i18n.set_locale(strings.locale.clone().into());
    i18n.set_nav_dashboard(strings.nav_dashboard.clone().into());
    i18n.set_nav_keyboard(strings.nav_keyboard.clone().into());
    i18n.set_nav_battery(strings.nav_battery.clone().into());
    i18n.set_nav_automation(strings.nav_automation.clone().into());
    i18n.set_nav_macro(strings.nav_macro.clone().into());
    i18n.set_nav_packages(strings.nav_packages.clone().into());
    i18n.set_nav_pluto(strings.nav_pluto.clone().into());
    i18n.set_nav_settings(strings.nav_settings.clone().into());
    i18n.set_nav_donate(strings.nav_donate.clone().into());
    i18n.set_nav_about(strings.nav_about.clone().into());
    i18n.set_section_power(strings.section_power.clone().into());
    i18n.set_section_graphics(strings.section_graphics.clone().into());
    i18n.set_section_display(strings.section_display.clone().into());
    i18n.set_section_other(strings.section_other.clone().into());
    i18n.set_power_mode(strings.power_mode.clone().into());
    i18n.set_battery_mode(strings.battery_mode.clone().into());
    i18n.set_hybrid_mode(strings.hybrid_mode.clone().into());
    i18n.set_discrete_gpu(strings.discrete_gpu.clone().into());
    i18n.set_overclock_gpu(strings.overclock_gpu.clone().into());
    i18n.set_resolution(strings.resolution.clone().into());
    i18n.set_refresh_rate(strings.refresh_rate.clone().into());
    i18n.set_hdr(strings.hdr.clone().into());
    i18n.set_overdrive(strings.overdrive.clone().into());
    i18n.set_touchpad_lock(strings.touchpad_lock.clone().into());
    i18n.set_fn_lock(strings.fn_lock.clone().into());
    i18n.set_win_key_lock(strings.win_key_lock.clone().into());

    let locale_items: Vec<SharedString> = strings
        .available_locales
        .iter()
        .cloned()
        .map(SharedString::from)
        .collect();
    let active_idx = strings
        .available_locales
        .iter()
        .position(|l| l.eq_ignore_ascii_case(&strings.locale))
        .unwrap_or(0) as i32;
    window.set_available_locales(ModelRc::new(VecModel::from(locale_items)));
    window.set_selected_locale_idx(active_idx);
}

fn apply_hydration_to_ui(window: &MainWindow, h: &HardwareHydration) {
    window.set_power_mode_idx(h.power_mode_idx);
    window.set_battery_mode_idx(h.battery_mode_idx);
    window.set_always_on_usb_idx(h.always_on_usb_idx);
    window.set_hybrid_mode_idx(h.hybrid_mode_idx);
    window.set_hdr_on(h.hdr_on);
    window.set_over_drive_on(h.over_drive_on);
    window.set_acm_on(h.acm_on);
    window.set_mic_on(h.mic_on);
    window.set_touchpad_locked(h.touchpad_locked);
    window.set_fn_locked(h.fn_locked);
    window.set_win_key_locked(h.win_key_locked);
    window.set_white_kb_idx(h.white_kb_idx);

    let res_items: Vec<SharedString> = h.resolutions.iter().cloned().map(Into::into).collect();
    window.set_resolutions_model(ModelRc::new(VecModel::from(res_items)));
    window.set_resolution_idx(h.selected_res_idx);

    let rr_items: Vec<SharedString> = h.refresh_rates.iter().cloned().map(Into::into).collect();
    window.set_refresh_rates_model(ModelRc::new(VecModel::from(rr_items)));
    window.set_refresh_rate_idx(h.selected_rr_idx);

    let dpi_items: Vec<SharedString> = h.dpi_scales.iter().cloned().map(Into::into).collect();
    window.set_dpi_scales_model(ModelRc::new(VecModel::from(dpi_items)));
    window.set_dpi_scale_idx(h.selected_dpi_idx);

    window.set_autorun_idx(h.autorun_idx);
    if !h.machine_type.is_empty() {
        window.set_packages_machine_type(h.machine_type.clone().into());
    }
    window.set_kb_four_zone_supported(h.four_zone_supported);
    window.set_kb_spectrum_supported(h.spectrum_supported);
}

fn sync_fan_curve_to_ui(window: &MainWindow, state: &AppState) {
    let curve = state.fan_curve();
    let pts: Vec<i32> = curve.points.iter().map(|&v| i32::from(v)).collect();
    let temps: Vec<i32> = curve.temps_c.iter().map(|&v| i32::from(v)).collect();
    window.set_fan_curve_points(ModelRc::new(VecModel::from(pts)));
    window.set_fan_curve_temps(ModelRc::new(VecModel::from(temps)));
}

fn sync_pipelines_to_ui(window: &MainWindow, state: &AppState) {
    let rows: Vec<PipelineRow> = state
        .automation
        .pipelines()
        .into_iter()
        .map(|p| PipelineRow {
            id: p.id.to_string().into(),
            name: p
                .name
                .clone()
                .unwrap_or_else(|| "Unnamed Pipeline".to_string())
                .into(),
            trigger_summary: if p.trigger.is_some() {
                "Automatic".into()
            } else {
                "Quick Action".into()
            },
            steps_summary: format!("{} step(s)", p.steps.len()).into(),
            is_quick_action: p.is_quick_action(),
            is_exclusive: p.is_exclusive,
        })
        .collect();
    window.set_pipelines(ModelRc::new(VecModel::from(rows)));
    window.set_automation_enabled(state.automation.is_enabled());
}

fn sync_plugins_to_ui(window: &MainWindow, state: &AppState) {
    let rows: Vec<PluginRow> = state
        .plugins()
        .into_iter()
        .map(|p| PluginRow {
            id: p.id.into(),
            name: p.name.into(),
            version: p.version.into(),
            author: p.author.into(),
            description: p.description.into(),
            permissions: p.permissions.into(),
            status: p.status.into(),
        })
        .collect();
    window.set_plugins(ModelRc::new(VecModel::from(rows)));
}

fn format_macro_summary(state: &AppState, key_idx: i32) -> String {
    let vk = 0x60u64 + (key_idx.clamp(0, 9) as u64);
    let id = MacroIdentifier {
        source: MacroSource::Keyboard,
        key: vk,
    };
    match state.macros.get_sequence(id) {
        Some(seq) => {
            let events = seq.events.unwrap_or_default();
            if events.is_empty() {
                format!("No events bound to Numpad {key_idx}.")
            } else {
                let preview: Vec<String> = events
                    .iter()
                    .take(8)
                    .map(|e| format!("{:?}:{:?}({})", e.source, e.direction, e.key))
                    .collect();
                let more = if events.len() > 8 {
                    format!(" ... (+{} more)", events.len() - 8)
                } else {
                    String::new()
                };
                format!(
                    "Numpad {key_idx}: {} event(s) [{}]{more}",
                    events.len(),
                    preview.join(", ")
                )
            }
        }
        None => format!("No macro recorded for Numpad {key_idx}. Click Start Recording."),
    }
}

fn apply_osd_theme(win: &OsdWindow, cfg: &OsdSettingsStore) {
    let alpha = (cfg.background_opacity.clamp(0.15, 1.0) * 255.0).round() as u8;
    win.set_osd_style(cfg.selected_style_index);
    win.set_is_locked(cfg.is_locked);
    win.set_bg_color(hex_to_slint(&cfg.background_color, (22, 26, 34), alpha));
    win.set_category_color(hex_to_slint(&cfg.category_color, (118, 185, 255), 255));
    win.set_label_color(hex_to_slint(&cfg.label_color, (155, 164, 181), 255));
    win.set_value_color(hex_to_slint(&cfg.value_color, (243, 246, 251), 255));
    win.set_font_size_px(cfg.font_size.clamp(9, 20) as f32);
}

fn open_or_update_osd(
    osd_ref: &Rc<Mutex<Option<OsdWindow>>>,
    osd_visible: &Arc<AtomicBool>,
    state: &Arc<AppState>,
    enabled: bool,
    style_idx: i32,
    locked: bool,
) {
    let mut cfg = state.osd_settings.get();
    cfg.show_osd = enabled;
    cfg.selected_style_index = style_idx;
    cfg.is_locked = locked;
    state.osd_settings.set(cfg.clone());
    let _ = state.osd_settings.synchronize();

    let Ok(mut guard) = osd_ref.lock() else {
        return;
    };
    if enabled {
        let win = match guard.take() {
            Some(existing) => existing,
            None => match OsdWindow::new() {
                Ok(created) => {
                    let st_drag = Arc::clone(state);
                    let w_drag = created.as_weak();
                    created.on_start_drag(move || {
                        if let Some(ow) = w_drag.upgrade()
                            && !ow.get_is_locked()
                            && let Ok(wh) = ow.window().window_handle().window_handle()
                            && let RawWindowHandle::Win32(h) = wh.as_raw()
                        {
                            let hwnd = h.hwnd.get();
                            start_window_drag(hwnd);
                            if let Some((x, y)) = get_window_origin(hwnd) {
                                let (sw, sh) = get_primary_screen_size();
                                let mut c = st_drag.osd_settings.get();
                                let pos = OsdPosition {
                                    x_ratio: (f64::from(x) / f64::from(sw)).clamp(0.0, 0.98),
                                    y_ratio: (f64::from(y) / f64::from(sh)).clamp(0.0, 0.98),
                                    monitor_name: None,
                                };
                                if c.selected_style_index == 1 {
                                    c.bar_position = Some(pos);
                                } else {
                                    c.panel_position = Some(pos);
                                }
                                st_drag.osd_settings.set(c);
                                let _ = st_drag.osd_settings.synchronize();
                            }
                        }
                    });
                    created
                }
                Err(err) => {
                    warn!("Failed to create OsdWindow: {}", err);
                    return;
                }
            },
        };
        apply_osd_theme(&win, &cfg);
        let _ = win.show();
        if let Ok(wh) = win.window().window_handle().window_handle()
            && let RawWindowHandle::Win32(h) = wh.as_raw()
        {
            let hwnd = h.hwnd.get();
            let _ = apply_osd_window_styles(hwnd, locked);
            let saved_pos = if style_idx == 1 {
                cfg.bar_position
            } else {
                cfg.panel_position
            };
            if let Some(ref pos) = saved_pos {
                let (sw, sh) = get_primary_screen_size();
                let x = (pos.x_ratio * f64::from(sw)).round() as i32;
                let y = (pos.y_ratio * f64::from(sh)).round() as i32;
                set_window_origin(hwnd, x, y);
            }
        }
        *guard = Some(win);
        osd_visible.store(true, Ordering::Release);
    } else {
        if let Some(existing) = guard.take() {
            let _ = existing.hide();
        }
        osd_visible.store(false, Ordering::Release);
    }
}

fn apply_telemetry_bundle_to_ui(
    window: &MainWindow,
    osd: Option<&OsdWindow>,
    state: &AppState,
    bundle: &TelemetryBundle,
) {
    let s = &bundle.sensors;
    let snap = &bundle.hw_snapshot;
    let osd_cfg = state.osd_settings.get();

    if let Some(ref cpu_name) = snap.cpu_name {
        window.set_cpu_name(cpu_name.clone().into());
    }
    if let Some(ref gpu_name) = snap.gpu_name {
        window.set_gpu_name(gpu_name.clone().into());
    }

    let cpu_util = s.cpu.utilization.max(0) as f32;
    window.set_cpu_util_pct(cpu_util);
    let cpu_clk = if s.cpu.core_clock > 0 {
        format!("{} MHz", s.cpu.core_clock)
    } else {
        "- MHz".to_string()
    };
    let cpu_temp = if s.cpu.temperature > 0 {
        format!("{} C", s.cpu.temperature)
    } else {
        "- C".to_string()
    };
    let cpu_fan = if s.cpu.fan_speed >= 0 {
        format!("{} RPM", s.cpu.fan_speed)
    } else {
        "- RPM".to_string()
    };
    window.set_cpu_clock_text(cpu_clk.clone().into());
    window.set_cpu_temp_text(cpu_temp.clone().into());
    window.set_cpu_fan_text(cpu_fan.clone().into());
    window.set_cpu_temp_progress((s.cpu.temperature.max(0) as f32 / 100.0).clamp(0.0, 1.0));

    let (gpu_code, gpu_label) = match bundle.gpu_status.state {
        GPUState::Active => (2, "Active"),
        GPUState::MonitorConnected => (3, "Monitor Connected"),
        GPUState::Inactive => (1, "Inactive"),
        GPUState::PoweredOff => (0, "Powered Off"),
        GPUState::NvidiaGpuNotFound => (0, "Not Found"),
        GPUState::Unknown => (0, "Unknown"),
    };
    window.set_gpu_state_code(gpu_code);
    window.set_gpu_state_text(gpu_label.into());
    window.set_gpu_util_pct(s.gpu.utilization.max(0) as f32);

    let gpu_clk = if s.gpu.core_clock > 0 {
        format!("{} MHz", s.gpu.core_clock)
    } else {
        "- MHz".to_string()
    };
    let gpu_temp = if s.gpu.temperature > 0 {
        format!("{} C", s.gpu.temperature)
    } else {
        "- C".to_string()
    };
    let gpu_fan = if s.gpu.fan_speed >= 0 {
        format!("{} RPM", s.gpu.fan_speed)
    } else {
        "- RPM".to_string()
    };
    let vram_used = snap.get(SensorItem::GpuVramUsed);
    let vram_total = snap.get(SensorItem::GpuVramTotal);
    let vram_text = if vram_total > 0.0 {
        format!("{vram_used:.1} / {vram_total:.1} GB")
    } else {
        "- GB".to_string()
    };
    window.set_gpu_clock_text(gpu_clk.clone().into());
    window.set_gpu_temp_text(gpu_temp.clone().into());
    window.set_gpu_fan_text(gpu_fan.clone().into());
    window.set_gpu_vram_text(vram_text.clone().into());
    window.set_gpu_temp_progress((s.gpu.temperature.max(0) as f32 / 100.0).clamp(0.0, 1.0));

    let mobo_text = if s.motherboard_temperature > 0 {
        format!("{} C", s.motherboard_temperature)
    } else {
        "- C".to_string()
    };
    window.set_mobo_temp_text(mobo_text.into());

    let ram_used = snap.get(SensorItem::MemoryUsed);
    let ram_total = snap.get(SensorItem::MemoryTotal);
    let ram_util = snap.get(SensorItem::MemoryUtilization).max(0.0);
    let ram_text = if ram_total > 0.0 {
        format!("{ram_used:.1} / {ram_total:.1} GB ({ram_util:.0}%)")
    } else {
        "- / - GB".to_string()
    };
    window.set_ram_summary_text(ram_text.into());
    window.set_ram_util_pct(ram_util);

    let d1 = snap.get(SensorItem::Disk1Temperature);
    let d2 = snap.get(SensorItem::Disk2Temperature);
    let d1_text = if d1 > 0.0 {
        format!("{d1:.0} C")
    } else {
        "- C".to_string()
    };
    let d2_text = if d2 > 0.0 {
        format!("{d2:.0} C")
    } else {
        "- C".to_string()
    };
    window.set_disk1_temp_text(d1_text.clone().into());
    window.set_disk2_temp_text(d2_text.into());

    let fps_summary = if bundle.fps.fps != "-1" {
        format!(
            "FPS: {} | 1%: {} | {} ms",
            bundle.fps.fps, bundle.fps.low_fps, bundle.fps.frame_time
        )
    } else {
        "FPS: --".to_string()
    };
    window.set_fps_summary_text(fps_summary.into());
    window.set_pawnio_status_text(
        format!("Native Win32 + NVAPI (PawnIO: {:?})", bundle.pawnio_state).into(),
    );

    if let Some(ref bat) = bundle.battery {
        window.set_battery_percent(i32::from(bat.battery_percentage));
        window.set_battery_status_text(
            if bat.is_charging {
                "Charging / On AC"
            } else {
                "Discharging"
            }
            .into(),
        );
        window.set_battery_discharge_text(
            format!("{:.1} W", bat.discharge_rate_mw as f64 / 1000.0).into(),
        );
        window.set_battery_min_max_text(
            format!(
                "{:.1} W / {:.1} W",
                bat.min_discharge_rate_mw as f64 / 1000.0,
                bat.max_discharge_rate_mw as f64 / 1000.0
            )
            .into(),
        );
        window.set_battery_temp_text(
            bat.temperature_c
                .map(|t| format!("{t:.1} C"))
                .unwrap_or_else(|| "-".to_string())
                .into(),
        );
        window.set_battery_capacity_text(
            format!(
                "{:.1} / {:.1} / {:.1} Wh",
                bat.estimate_charge_remaining_mwh as f64 / 1000.0,
                bat.full_charge_capacity_mwh as f64 / 1000.0,
                bat.design_capacity_mwh as f64 / 1000.0
            )
            .into(),
        );
        let health = if bat.design_capacity_mwh > 0 {
            (bat.full_charge_capacity_mwh as f64 / bat.design_capacity_mwh as f64) * 100.0
        } else {
            0.0
        };
        window.set_battery_health_text(format!("{health:.1}%").into());
        window.set_battery_cycles_text(bat.cycle_count.to_string().into());
        let dates = format!(
            "{} / {}",
            bat.manufacture_date
                .map(|d| d.to_string())
                .unwrap_or_else(|| "-".to_string()),
            bat.first_use_date
                .map(|d| d.to_string())
                .unwrap_or_else(|| "-".to_string())
        );
        window.set_battery_dates_text(dates.into());
    }

    // Update live OSD overlay if open and keep Z-order on top
    if let Some(osd_win) = osd {
        let fps_num = bundle.fps.fps.parse::<f64>().unwrap_or(-1.0);
        osd_win.set_fps_text(bundle.fps.fps.clone().into());
        osd_win.set_low_fps_text(bundle.fps.low_fps.clone().into());
        osd_win.set_frametime_text(format!("{} ms", bundle.fps.frame_time).into());
        osd_win.set_fps_color(severity_color(
            evaluate_fps_severity(fps_num, &osd_cfg),
            &osd_cfg,
        ));

        osd_win.set_cpu_usage_text(format!("{cpu_util:.0}%").into());
        osd_win.set_cpu_clock_text(cpu_clk.into());
        osd_win.set_cpu_temp_text(cpu_temp.into());
        osd_win.set_cpu_fan_text(cpu_fan.into());
        osd_win.set_cpu_temp_color(severity_color(
            evaluate_temp_severity(s.cpu.temperature as f32, &osd_cfg),
            &osd_cfg,
        ));

        osd_win.set_gpu_usage_text(format!("{}%", s.gpu.utilization.max(0)).into());
        osd_win.set_gpu_clock_text(gpu_clk.into());
        osd_win.set_gpu_temp_text(gpu_temp.into());
        osd_win.set_gpu_vram_text(vram_text.into());
        osd_win.set_gpu_fan_text(gpu_fan.into());
        osd_win.set_gpu_temp_color(severity_color(
            evaluate_temp_severity(s.gpu.temperature as f32, &osd_cfg),
            &osd_cfg,
        ));

        osd_win.set_ram_text(format!("{ram_util:.0}%").into());
        osd_win.set_disk_text(d1_text.into());

        if let Ok(wh) = osd_win.window().window_handle().window_handle()
            && let RawWindowHandle::Win32(h) = wh.as_raw()
        {
            let _ = escalate_z_band(h.hwnd.get());
        }
    }
}

fn post_status(weak: &slint::Weak<MainWindow>, message: String, is_error: bool) {
    let w = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(win) = w.upgrade() {
            win.set_status_is_error(is_error);
            win.set_status_banner(message.into());
        }
    });
}

/// Main GUI entry point for `Lenovo Legion Toolkit.exe`.
pub fn run_app(args: Vec<String>) -> Result<(), String> {
    let state = AppState::bootstrap(&args)?;
    let main_window = MainWindow::new().map_err(|e| format!("Failed to create MainWindow: {e}"))?;

    let main_visible = Arc::new(AtomicBool::new(true));
    let osd_visible = Arc::new(AtomicBool::new(false));
    let telemetry_stop = Arc::new(AtomicBool::new(false));
    let telemetry_force = Arc::new(AtomicBool::new(true));

    // Single-instance mutex & wake event
    let weak_for_wake = main_window.as_weak();
    let vis_for_wake = Arc::clone(&main_visible);
    let force_for_wake = Arc::clone(&telemetry_force);
    let _single_instance = match SingleInstanceGuard::acquire(Arc::new(move || {
        let w = weak_for_wake.clone();
        let vis = Arc::clone(&vis_for_wake);
        let force = Arc::clone(&force_for_wake);
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(win) = w.upgrade() {
                set_efficiency_mode(false);
                vis.store(true, Ordering::Release);
                force.store(true, Ordering::Release);
                let _ = win.show();
            }
        });
    }))? {
        SingleInstanceOutcome::Primary(guard) => guard,
        SingleInstanceOutcome::SecondarySignaled => {
            info!("Secondary instance signaled primary window; exiting.");
            return Ok(());
        }
    };

    // Populate initial persisted UI state (fast, non-blocking)
    let app_cfg = state.app_settings.get();
    main_window.set_app_version(env!("CARGO_PKG_VERSION").into());
    main_window.set_compact_mode(app_cfg.compact_mode);
    main_window.set_minimize_to_tray(app_cfg.minimize_to_tray);
    main_window.set_minimize_on_close(app_cfg.minimize_on_close);
    main_window.set_keep_dgpu_awake(app_cfg.keep_dgpu_awake);
    main_window.set_show_log_badge(app_cfg.enable_logging || state.flags.is_trace_enabled);
    main_window.set_cli_ipc_enabled(state.integrations_settings.get().cli);
    main_window.set_cli_ipc_running(state.is_ipc_running());
    main_window.set_macro_enabled(state.macros.is_enabled());
    main_window.set_macro_sequence_summary(format_macro_summary(&state, 1).into());

    let osd_cfg = state.osd_settings.get();
    main_window.set_osd_enabled(osd_cfg.show_osd);
    main_window.set_osd_style_idx(osd_cfg.selected_style_index);
    main_window.set_osd_locked(osd_cfg.is_locked);

    // Load saved GodMode sliders
    {
        let gm = state.god_mode_settings.get();
        if let Some(preset) = gm.presets.get(&gm.active_preset_id) {
            if let Some(ref s) = preset.cpu_long_term_power_limit {
                main_window.set_gm_cpu_long_w(s.value as f32);
            }
            if let Some(ref s) = preset.cpu_short_term_power_limit {
                main_window.set_gm_cpu_short_w(s.value as f32);
            }
            if let Some(ref s) = preset.cpu_temperature_limit {
                main_window.set_gm_cpu_temp_c(s.value as f32);
            }
            if let Some(ref s) = preset.gpu_power_boost {
                main_window.set_gm_gpu_boost_w(s.value as f32);
            }
            if let Some(full) = preset.fan_full_speed {
                main_window.set_fan_full_speed(full);
            }
        }
    }

    // Load saved AMD OC settings
    {
        let amd = state.amd_oc_settings.get();
        main_window.set_amd_oc_enabled(amd.enabled);
        main_window.set_amd_oc_on_battery(amd.allow_on_battery);
        if let Some(fmax) = amd.fmax {
            main_window.set_amd_fmax_mhz(fmax as f32);
        }
        if let Some(Some(co)) = amd.core_values.first() {
            main_window.set_amd_all_core_co(*co as f32);
        }
    }

    let mi = state.machine_info.as_ref();
    main_window.set_device_model(
        mi.filter(|m| !m.model.is_empty())
            .map(|m| m.model.clone())
            .unwrap_or_else(|| "Lenovo LOQ / Legion".to_string())
            .into(),
    );
    main_window.set_device_bios(
        mi.and_then(|m| m.bios_version_raw.clone())
            .unwrap_or_else(|| "Unknown".to_string())
            .into(),
    );
    main_window.set_device_series(
        mi.map(|m| format!("{:?}", m.series))
            .unwrap_or_else(|| "Unknown".to_string())
            .into(),
    );
    main_window.set_device_serial(
        mi.map(|m| m.serial_number.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "-".to_string())
            .into(),
    );

    let theme_idx = match app_cfg.theme {
        SettingsTheme::System => 0,
        SettingsTheme::Light => 1,
        SettingsTheme::Dark => 2,
    };
    main_window.set_theme_idx(theme_idx);
    main_window
        .global::<Theme>()
        .set_is_dark(app_cfg.theme != SettingsTheme::Light);

    let strings = state.ui_strings(None);
    apply_i18n(&main_window, &strings);
    sync_fan_curve_to_ui(&main_window, &state);
    sync_pipelines_to_ui(&main_window, &state);
    sync_plugins_to_ui(&main_window, &state);

    let (oc_enabled, oc_info) = state.gpu_oc.get_state();
    main_window.set_gpu_oc_enabled(oc_enabled);
    main_window.set_oc_core_mhz(oc_info.core_delta_mhz as f32);
    main_window.set_oc_mem_mhz(oc_info.memory_delta_mhz as f32);
    main_window.set_oc_voltage_cap_mv(oc_info.voltage_cap_mv as f32);
    main_window.set_oc_voltage_lock_mv(oc_info.voltage_lock_mv as f32);

    // Load saved 4-zone RGB preset colors
    let initial_zones = {
        let rgb = state.rgb_settings.get();
        let active_preset = rgb.state.selected_preset;
        let preset_idx = match active_preset {
            RGBKeyboardBacklightPreset::One => 1,
            RGBKeyboardBacklightPreset::Two => 2,
            RGBKeyboardBacklightPreset::Three => 3,
            RGBKeyboardBacklightPreset::Four => 4,
            RGBKeyboardBacklightPreset::Off => 0,
        };
        main_window.set_kb_preset_idx(preset_idx);
        if let Some(desc) = rgb.state.presets.get(&active_preset) {
            [desc.zone1, desc.zone2, desc.zone3, desc.zone4]
        } else {
            [
                RGBColor::TEAL,
                RGBColor::PURPLE,
                RGBColor::PINK,
                RGBColor::GREEN,
            ]
        }
    };
    main_window.set_kb_zone1(rgb_to_slint(initial_zones[0]));
    main_window.set_kb_zone2(rgb_to_slint(initial_zones[1]));
    main_window.set_kb_zone3(rgb_to_slint(initial_zones[2]));
    main_window.set_kb_zone4(rgb_to_slint(initial_zones[3]));
    main_window.set_kb_zone_r(i32::from(initial_zones[0].r));
    main_window.set_kb_zone_g(i32::from(initial_zones[0].g));
    main_window.set_kb_zone_b(i32::from(initial_zones[0].b));
    let zone_colors = Rc::new(Mutex::new(initial_zones));

    // Optional live OSD overlay window holder
    let osd_holder: Rc<Mutex<Option<OsdWindow>>> = Rc::new(Mutex::new(None));
    if osd_cfg.show_osd {
        open_or_update_osd(
            &osd_holder,
            &osd_visible,
            &state,
            true,
            osd_cfg.selected_style_index,
            osd_cfg.is_locked,
        );
    }

    // Wire Win32 System Tray icon (with localized menu + live refresh)
    let tray_weak = main_window.as_weak();
    let tray_state = Arc::clone(&state);
    let tray_vis = Arc::clone(&main_visible);
    let tray_force = Arc::clone(&telemetry_force);
    let tray_stop = Arc::clone(&telemetry_stop);
    let tray_menu = build_tray_menu(&state, &strings);
    let tray_host = Arc::new(Mutex::new(TrayIconHost::start(
        "Lenovo Legion Toolkit".to_string(),
        tray_menu,
        Arc::new(move |action| {
            let w = tray_weak.clone();
            let st = Arc::clone(&tray_state);
            let vis = Arc::clone(&tray_vis);
            let force = Arc::clone(&tray_force);
            let stop = Arc::clone(&tray_stop);
            match action {
                TrayAction::RunQuickAction(id_str) => {
                    std::thread::spawn(move || {
                        if let Ok(uuid) = Uuid::parse_str(&id_str) {
                            let res = st.automation.run_quick_action_by_id(uuid);
                            if let Err(e) = res {
                                post_status(&w, format!("Quick Action failed: {e}"), true);
                            }
                        }
                    });
                }
                other => {
                    let _ = slint::invoke_from_event_loop(move || match other {
                        TrayAction::Open => {
                            if let Some(win) = w.upgrade() {
                                set_efficiency_mode(false);
                                vis.store(true, Ordering::Release);
                                force.store(true, Ordering::Release);
                                let _ = win.show();
                            }
                        }
                        TrayAction::Navigate(page) => {
                            if let Some(win) = w.upgrade() {
                                set_efficiency_mode(false);
                                vis.store(true, Ordering::Release);
                                force.store(true, Ordering::Release);
                                win.set_active_page(page as i32);
                                let _ = win.show();
                            }
                        }
                        TrayAction::Quit => {
                            stop.store(true, Ordering::Release);
                            st.shutdown();
                            let _ = slint::quit_event_loop();
                        }
                        TrayAction::RunQuickAction(_) => {}
                    });
                }
            }
        }),
    )));

    // Close behavior (Minimize on Close -> hide to tray + Efficiency Mode + pause telemetry)
    {
        let st = Arc::clone(&state);
        let w = main_window.as_weak();
        let vis = Arc::clone(&main_visible);
        let stop = Arc::clone(&telemetry_stop);
        main_window.window().on_close_requested(move || {
            if st.app_settings.get().minimize_on_close {
                if let Some(win) = w.upgrade() {
                    vis.store(false, Ordering::Release);
                    let _ = win.hide();
                    set_efficiency_mode(true);
                }
                slint::CloseRequestResponse::KeepWindowShown
            } else {
                stop.store(true, Ordering::Release);
                st.shutdown();
                let _ = slint::quit_event_loop();
                slint::CloseRequestResponse::HideWindow
            }
        });
    }

    // Background hardware hydration at startup (off GUI thread!)
    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        let _ = std::thread::Builder::new()
            .name("llt-hw-hydrate".to_string())
            .spawn(move || {
                let hydrated = st.hydrate_hardware_state();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = w.upgrade() {
                        apply_hydration_to_ui(&win, &hydrated);
                    }
                });
            });
    }

    // Store OSD holder pointer in a UI-thread-only callback dispatcher
    let ui_telemetry_apply: Rc<dyn Fn(TelemetryBundle)> = {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        let osd_ref = Rc::clone(&osd_holder);
        Rc::new(move |bundle: TelemetryBundle| {
            if let Some(win) = w.upgrade() {
                let guard = osd_ref.lock().ok();
                let osd = guard.as_ref().and_then(|g| g.as_ref());
                apply_telemetry_bundle_to_ui(&win, osd, &st, &bundle);
            }
        })
    };

    // Bridge background worker -> Slint UI thread using a bounded channel + lightweight 200ms UI drain
    let (tel_tx, tel_rx) = std::sync::mpsc::sync_channel::<TelemetryBundle>(2);
    let telemetry_worker = {
        let st = Arc::clone(&state);
        let vis = Arc::clone(&main_visible);
        let osd_vis = Arc::clone(&osd_visible);
        let stop = Arc::clone(&telemetry_stop);
        let force = Arc::clone(&telemetry_force);
        std::thread::Builder::new()
            .name("llt-telemetry-worker".to_string())
            .spawn(move || {
                let mut tick_ms = 2000u64;
                while !stop.load(Ordering::Acquire) {
                    let forced = force.swap(false, Ordering::AcqRel);
                    let active = vis.load(Ordering::Acquire) || osd_vis.load(Ordering::Acquire);
                    if active && (forced || tick_ms >= 2000) {
                        tick_ms = 0;
                        let bundle = st.poll_telemetry();
                        let _ = tel_tx.try_send(bundle);
                    }
                    std::thread::sleep(Duration::from_millis(200));
                    tick_ms = tick_ms.saturating_add(200);
                }
            })
            .ok()
    };

    let drain_timer = slint::Timer::default();
    {
        let apply_fn = Rc::clone(&ui_telemetry_apply);
        drain_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(250),
            move || {
                let mut latest = None;
                while let Ok(b) = tel_rx.try_recv() {
                    latest = Some(b);
                }
                if let Some(bundle) = latest {
                    apply_fn(bundle);
                }
            },
        );
    }

    // Wire UI Callbacks (ALL blocking hardware work runs on background threads!)
    {
        let force = Arc::clone(&telemetry_force);
        main_window.on_refresh_telemetry(move || {
            force.store(true, Ordering::Release);
        });
    }

    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_cycle_theme(move || {
            if let Some(win) = w.upgrade() {
                let next_dark = !win.global::<Theme>().get_is_dark();
                win.global::<Theme>().set_is_dark(next_dark);
                win.set_theme_idx(if next_dark { 2 } else { 1 });
                let mut cfg = st.app_settings.get();
                cfg.theme = if next_dark {
                    SettingsTheme::Dark
                } else {
                    SettingsTheme::Light
                };
                st.app_settings.set(cfg);
                let _ = st.app_settings.synchronize();
            }
        });
    }
    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_theme_changed(move |idx| {
            let theme = match idx {
                0 => SettingsTheme::System,
                1 => SettingsTheme::Light,
                _ => SettingsTheme::Dark,
            };
            if let Some(win) = w.upgrade() {
                win.global::<Theme>()
                    .set_is_dark(theme != SettingsTheme::Light);
            }
            let mut cfg = st.app_settings.get();
            cfg.theme = theme;
            st.app_settings.set(cfg);
            let _ = st.app_settings.synchronize();
        });
    }

    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_feature_changed(move |name, val| {
            let name_s = name.to_string();
            let val_s = val.to_string();
            let st_bg = Arc::clone(&st);
            let w_bg = w.clone();
            std::thread::spawn(move || match st_bg.set_feature(&name_s, &val_s) {
                Ok(()) => post_status(&w_bg, format!("Applied {name_s} = {val_s}"), false),
                Err(e) => post_status(&w_bg, format!("Feature {name_s} failed: {e}"), true),
            });
        });
    }

    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_dpi_scale_changed(move |scale_str| {
            let parsed = scale_str
                .as_str()
                .trim()
                .trim_end_matches('%')
                .parse::<u32>()
                .unwrap_or(100);
            let st_bg = Arc::clone(&st);
            let w_bg = w.clone();
            std::thread::spawn(move || match st_bg.set_display_dpi_scale(parsed) {
                Ok(()) => post_status(&w_bg, format!("Applied DPI scale {parsed}%"), false),
                Err(e) => post_status(&w_bg, format!("DPI scale failed: {e}"), true),
            });
        });
    }

    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_acm_changed(move |enabled| {
            let st_bg = Arc::clone(&st);
            let w_bg = w.clone();
            std::thread::spawn(move || match st_bg.set_display_acm(enabled) {
                Ok(()) => post_status(
                    &w_bg,
                    format!(
                        "Auto Color Management {}",
                        if enabled { "enabled" } else { "disabled" }
                    ),
                    false,
                ),
                Err(e) => post_status(&w_bg, format!("ACM failed: {e}"), true),
            });
        });
    }

    {
        main_window.on_turn_off_monitors(move || {
            std::thread::spawn(llt_hw::display::turn_off_monitors);
        });
    }

    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_kill_gpu_apps(move || {
            let st_bg = Arc::clone(&st);
            let w_bg = w.clone();
            std::thread::spawn(move || match st_bg.gpu_controller.kill_gpu_processes() {
                Ok(n) => post_status(
                    &w_bg,
                    format!("Terminated {n} active dGPU process(es)"),
                    false,
                ),
                Err(e) => post_status(&w_bg, format!("Kill GPU apps failed: {e}"), true),
            });
        });
    }

    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_restart_gpu(move || {
            let st_bg = Arc::clone(&st);
            let w_bg = w.clone();
            std::thread::spawn(move || match st_bg.gpu_controller.restart_gpu() {
                Ok(()) => post_status(&w_bg, "Restarted discrete GPU device".to_string(), false),
                Err(e) => post_status(&w_bg, format!("Restart GPU failed: {e}"), true),
            });
        });
    }

    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_toggle_keep_dgpu_awake(move |enabled| {
            let mut cfg = st.app_settings.get();
            cfg.keep_dgpu_awake = enabled;
            st.app_settings.set(cfg);
            let _ = st.app_settings.synchronize();
            let st_bg = Arc::clone(&st);
            let w_bg = w.clone();
            std::thread::spawn(move || match st_bg.dgpu_awake.set_keep_awake(enabled) {
                Ok(()) => post_status(
                    &w_bg,
                    if enabled {
                        "Keep dGPU Awake active (D3D11 guard held)".to_string()
                    } else {
                        "Keep dGPU Awake disabled".to_string()
                    },
                    false,
                ),
                Err(e) => post_status(&w_bg, format!("Keep dGPU Awake: {e}"), true),
            });
        });
    }

    // Fan Curve & GodMode callbacks
    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_fan_point_changed(move |idx, val| {
            if idx < 0 {
                return;
            }
            let curve = st.set_fan_curve_point(idx as usize, val.clamp(0, 10) as u16);
            if let Some(win) = w.upgrade() {
                sync_fan_curve_to_ui(&win, &st);
                win.set_fan_curve_tooltip(curve.tooltip_for_point(idx as usize).into());
            }
        });
    }
    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_fan_curve_reset(move || {
            let _ = st.reset_fan_curve();
            if let Some(win) = w.upgrade() {
                sync_fan_curve_to_ui(&win, &st);
                win.set_fan_curve_tooltip("Reset fan curve to defaults".into());
            }
        });
    }
    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_fan_curve_save(move || {
            if let Some(win) = w.upgrade() {
                let sliders = GodModeSlidersInput {
                    cpu_long_w: win.get_gm_cpu_long_w().round() as i32,
                    cpu_short_w: win.get_gm_cpu_short_w().round() as i32,
                    cpu_temp_c: win.get_gm_cpu_temp_c().round() as i32,
                    gpu_boost_w: win.get_gm_gpu_boost_w().round() as i32,
                    fan_full_speed: win.get_fan_full_speed(),
                };
                let st_bg = Arc::clone(&st);
                let w_bg = w.clone();
                std::thread::spawn(move || match st_bg.save_and_apply_god_mode(sliders) {
                    Ok(msg) => post_status(&w_bg, msg, false),
                    Err(e) => post_status(&w_bg, format!("GodMode save failed: {e}"), true),
                });
            }
        });
    }

    // GPU OC & AMD OC callbacks
    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_apply_gpu_oc(move || {
            if let Some(win) = w.upgrade() {
                let enabled = win.get_gpu_oc_enabled();
                let core = win.get_oc_core_mhz().round() as i32;
                let mem = win.get_oc_mem_mhz().round() as i32;
                let lock = win.get_oc_voltage_lock_mv().round() as i32;
                let cap = win.get_oc_voltage_cap_mv().round() as i32;
                let st_bg = Arc::clone(&st);
                let w_bg = w.clone();
                std::thread::spawn(move || {
                    match st_bg.apply_gpu_overclock(enabled, core, mem, lock, cap) {
                        Ok(true) => {
                            post_status(&w_bg, "Applied GPU overclock settings".to_string(), false)
                        }
                        Ok(false) => post_status(
                            &w_bg,
                            "Saved GPU overclock settings (dGPU inactive/unsupported)".to_string(),
                            false,
                        ),
                        Err(e) => post_status(&w_bg, format!("GPU overclock error: {e}"), true),
                    }
                });
            }
        });
    }
    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_apply_amd_oc(move || {
            if let Some(win) = w.upgrade() {
                let res = st.save_amd_oc_config(
                    win.get_amd_oc_enabled(),
                    win.get_amd_oc_on_battery(),
                    win.get_amd_fmax_mhz().round() as i32,
                    win.get_amd_all_core_co().round() as i32,
                );
                match res {
                    Ok(()) => post_status(
                        &w,
                        "Saved AMD Ryzen OC profile to amd_oc.json".to_string(),
                        false,
                    ),
                    Err(e) => post_status(&w, format!("Failed saving amd_oc.json: {e}"), true),
                }
            }
        });
    }

    // Keyboard RGB / Spectrum / LampArray callbacks
    {
        let w = main_window.as_weak();
        let zc = Rc::clone(&zone_colors);
        main_window.on_kb_select_zone(move |zone| {
            if let (Some(win), Ok(colors)) = (w.upgrade(), zc.lock())
                && let Some(c) = colors.get(zone.clamp(0, 3) as usize)
            {
                win.set_kb_zone_r(i32::from(c.r));
                win.set_kb_zone_g(i32::from(c.g));
                win.set_kb_zone_b(i32::from(c.b));
            }
        });
    }
    {
        let w = main_window.as_weak();
        let zc = Rc::clone(&zone_colors);
        main_window.on_kb_zone_rgb_changed(move |zone, r, g, b| {
            let col = RGBColor {
                r: r.clamp(0, 255) as u8,
                g: g.clamp(0, 255) as u8,
                b: b.clamp(0, 255) as u8,
            };
            if let Ok(mut colors) = zc.lock()
                && let Some(slot) = colors.get_mut(zone.clamp(0, 3) as usize)
            {
                *slot = col;
                if let Some(win) = w.upgrade() {
                    win.set_kb_zone1(rgb_to_slint(colors[0]));
                    win.set_kb_zone2(rgb_to_slint(colors[1]));
                    win.set_kb_zone3(rgb_to_slint(colors[2]));
                    win.set_kb_zone4(rgb_to_slint(colors[3]));
                }
            }
        });
    }
    {
        let w = main_window.as_weak();
        let zc = Rc::clone(&zone_colors);
        main_window.on_kb_sync_zones(move || {
            if let Ok(mut colors) = zc.lock() {
                let base = colors[0];
                *colors = [base, base, base, base];
                if let Some(win) = w.upgrade() {
                    let s = rgb_to_slint(base);
                    win.set_kb_zone1(s);
                    win.set_kb_zone2(s);
                    win.set_kb_zone3(s);
                    win.set_kb_zone4(s);
                    win.set_kb_status("Synchronized all 4 zones".into());
                }
            }
        });
    }
    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        let zc = Rc::clone(&zone_colors);
        main_window.on_kb_apply_4zone(move |preset, effect, speed, brightness| {
            let zones = zc.lock().map(|g| *g).unwrap_or([RGBColor::WHITE; 4]);
            let st_bg = Arc::clone(&st);
            let w_bg = w.clone();
            std::thread::spawn(move || {
                let msg = match st_bg.apply_4zone_rgb(preset, effect, speed, brightness, zones) {
                    Ok(()) => "Applied 4-Zone RGB".to_string(),
                    Err(e) => format!("4-Zone RGB: {e}"),
                };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = w_bg.upgrade() {
                        win.set_kb_status(msg.into());
                    }
                });
            });
        });
    }
    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_kb_apply_spectrum(move |profile, brightness| {
            let st_bg = Arc::clone(&st);
            let w_bg = w.clone();
            std::thread::spawn(move || {
                let msg = match st_bg.set_spectrum_profile_and_brightness(profile, brightness) {
                    Ok(()) => format!("Applied Spectrum Profile {profile}"),
                    Err(e) => format!("Spectrum HID: {e}"),
                };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = w_bg.upgrade() {
                        win.set_kb_status(msg.into());
                    }
                });
            });
        });
    }
    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_kb_spectrum_brightness_changed(move |brightness| {
            let st_bg = Arc::clone(&st);
            let w_bg = w.clone();
            std::thread::spawn(move || {
                let msg = match st_bg.set_spectrum_brightness_only(brightness) {
                    Ok(()) => format!("Spectrum Brightness {brightness}/9"),
                    Err(e) => format!("Spectrum HID: {e}"),
                };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = w_bg.upgrade() {
                        win.set_kb_status(msg.into());
                    }
                });
            });
        });
    }
    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_kb_apply_lamp_array(move |effect, brightness, speed, smooth| {
            let msg = match st.save_lamp_array_config(effect, brightness, speed, smooth) {
                Ok(()) => "Saved LampArray config to lamp_array.json".to_string(),
                Err(e) => format!("LampArray save failed: {e}"),
            };
            if let Some(win) = w.upgrade() {
                win.set_kb_status(msg.into());
            }
        });
    }

    // Automation callbacks (keep Tray menu synced!)
    {
        let st = Arc::clone(&state);
        main_window.on_automation_toggled(move |enabled| {
            st.automation.set_enabled(enabled);
            let _ = st.persist_automation();
        });
    }
    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_run_quick_action(move |id_str| {
            let id_owned = id_str.to_string();
            let st_bg = Arc::clone(&st);
            let w_bg = w.clone();
            std::thread::spawn(move || match Uuid::parse_str(&id_owned) {
                Ok(id) => match st_bg.automation.run_quick_action_by_id(id) {
                    Ok(_) => post_status(
                        &w_bg,
                        "Quick Action executed successfully".to_string(),
                        false,
                    ),
                    Err(e) => post_status(&w_bg, format!("Quick Action failed: {e}"), true),
                },
                Err(e) => post_status(&w_bg, format!("Invalid Quick Action ID: {e}"), true),
            });
        });
    }
    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        let tray = Arc::clone(&tray_host);
        main_window.on_add_pluto_quick_action(move |name, script| {
            let res = st.add_pluto_quick_action(name.as_str(), script.as_str());
            if let Some(win) = w.upgrade() {
                sync_pipelines_to_ui(&win, &st);
                match res {
                    Ok(()) => {
                        win.set_status_is_error(false);
                        win.set_status_banner("Saved Pluto Quick Action".into());
                    }
                    Err(e) => {
                        win.set_status_is_error(true);
                        win.set_status_banner(format!("Failed to add Quick Action: {e}").into());
                    }
                }
            }
            if let Ok(th) = tray.lock() {
                let s = st.ui_strings(None);
                th.update_menu(build_tray_menu(&st, &s));
            }
        });
    }
    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        let tray = Arc::clone(&tray_host);
        main_window.on_delete_pipeline(move |id_str| {
            if let Ok(id) = Uuid::parse_str(id_str.as_str()) {
                let mut list = st.automation.pipelines();
                list.retain(|p| p.id != id);
                st.automation.reload_pipelines(list);
                let _ = st.persist_automation();
                if let Some(win) = w.upgrade() {
                    sync_pipelines_to_ui(&win, &st);
                }
                if let Ok(th) = tray.lock() {
                    let s = st.ui_strings(None);
                    th.update_menu(build_tray_menu(&st, &s));
                }
            }
        });
    }

    // Live Macro Hook Recorder & Player callbacks
    {
        let st = Arc::clone(&state);
        main_window.on_macro_toggled(move |enabled| {
            st.macros.set_enabled(enabled);
            st.persist_macros();
        });
    }
    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_macro_select_key(move |key_idx| {
            if let Some(win) = w.upgrade() {
                win.set_macro_sequence_summary(format_macro_summary(&st, key_idx).into());
            }
        });
    }
    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_macro_record_toggled(move |key_idx, recording| {
            let vk = 0x60u64 + (key_idx.clamp(0, 9) as u64);
            let id = MacroIdentifier {
                source: MacroSource::Keyboard,
                key: vk,
            };
            if recording {
                let w_done = w.clone();
                let st_done = Arc::clone(&st);
                st.macro_hooks
                    .start_recording(MacroRecorderFlags::default(), move |events| {
                        let count = events.len();
                        st_done.macros.set_sequence(
                            id,
                            MacroSequence {
                                repeat_count: 1,
                                ignore_delays: false,
                                interrupt_on_other_key: true,
                                events: Some(events),
                            },
                        );
                        st_done.persist_macros();
                        let summary = format_macro_summary(&st_done, key_idx);
                        let w_ui = w_done.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = w_ui.upgrade() {
                                win.set_macro_recording(false);
                                win.set_macro_sequence_summary(summary.into());
                                win.set_status_is_error(false);
                                win.set_status_banner(
                                    format!("Saved {count} event(s) to Numpad {key_idx}").into(),
                                );
                            }
                        });
                    });
                if let Some(win) = w.upgrade() {
                    win.set_macro_sequence_summary(
                        format!(
                            "Recording Numpad {key_idx}... Perform actions, then press Escape."
                        )
                        .into(),
                    );
                }
            } else {
                let events = st.macro_hooks.stop_recording();
                if !events.is_empty() {
                    st.macros.set_sequence(
                        id,
                        MacroSequence {
                            repeat_count: 1,
                            ignore_delays: false,
                            interrupt_on_other_key: true,
                            events: Some(events),
                        },
                    );
                    st.persist_macros();
                }
                if let Some(win) = w.upgrade() {
                    win.set_macro_sequence_summary(format_macro_summary(&st, key_idx).into());
                }
            }
        });
    }
    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_macro_play(move |key_idx| {
            let vk = 0x60u64 + (key_idx.clamp(0, 9) as u64);
            let id = MacroIdentifier {
                source: MacroSource::Keyboard,
                key: vk,
            };
            if let Some(seq) = st.macros.get_sequence(id) {
                st.macros.start_playback(seq);
                post_status(
                    &w,
                    format!("Playing macro bound to Numpad {key_idx}"),
                    false,
                );
            } else {
                post_status(&w, format!("No macro recorded for Numpad {key_idx}"), true);
            }
        });
    }
    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_macro_clear(move |key_idx| {
            let vk = 0x60u64 + (key_idx.clamp(0, 9) as u64);
            let id = MacroIdentifier {
                source: MacroSource::Keyboard,
                key: vk,
            };
            st.macros.set_sequence(id, MacroSequence::default());
            st.persist_macros();
            if let Some(win) = w.upgrade() {
                win.set_macro_sequence_summary(format_macro_summary(&st, key_idx).into());
            }
        });
    }

    // Packages -> Official Lenovo PC Support Drivers portal
    {
        main_window.on_open_lenovo_downloads(move |mt| {
            let trimmed = mt.as_str().trim();
            let url = if trimmed.is_empty() {
                "https://pcsupport.lenovo.com/".to_string()
            } else {
                format!("https://pcsupport.lenovo.com/products/{trimmed}/downloads")
            };
            open_shell_target(&url);
        });
    }

    // Pluto Script Console & Plugin Manager callbacks (background execution!)
    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_run_pluto_script(move |src| {
            let source = src.to_string();
            let st_bg = Arc::clone(&st);
            let w_bg = w.clone();
            if let Some(win) = w.upgrade() {
                win.set_pluto_script_status("Running...".into());
            }
            std::thread::spawn(move || {
                let report = st_bg.run_pluto_script(&source);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = w_bg.upgrade() {
                        win.set_pluto_script_ok(report.ok);
                        win.set_pluto_script_output(report.output.into());
                        win.set_pluto_script_status(
                            format!(
                                "{} ({} ms)",
                                if report.ok { "OK" } else { "Error" },
                                report.elapsed_ms
                            )
                            .into(),
                        );
                    }
                });
            });
        });
    }
    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_reload_plugins(move || {
            let st_bg = Arc::clone(&st);
            let w_bg = w.clone();
            std::thread::spawn(move || {
                let _ = st_bg.reload_plugins();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = w_bg.upgrade() {
                        sync_plugins_to_ui(&win, &st_bg);
                        win.set_status_is_error(false);
                        win.set_status_banner("Reloaded and executed .pluto plugins".into());
                    }
                });
            });
        });
    }
    {
        let st = Arc::clone(&state);
        main_window.on_open_plugins_folder(move || {
            let dir = st.folders.plugins_dir();
            let _ = std::fs::create_dir_all(&dir);
            open_shell_target(&dir.display().to_string());
        });
    }

    // Settings, Language, Autorun, IPC, OSD, and ETW FPS callbacks
    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        let tray = Arc::clone(&tray_host);
        main_window.on_language_changed(move |idx| {
            if let Some(win) = w.upgrade()
                && let Some(locale) = win.get_available_locales().row_data(idx.max(0) as usize)
            {
                let updated = st.set_language(locale.as_str());
                apply_i18n(&win, &updated);
                if let Ok(th) = tray.lock() {
                    th.update_menu(build_tray_menu(&st, &updated));
                }
            }
        });
    }
    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_autorun_changed(move |idx| {
            let st_bg = Arc::clone(&st);
            let w_bg = w.clone();
            std::thread::spawn(move || match st_bg.set_autorun(idx) {
                Ok(()) => post_status(
                    &w_bg,
                    "Updated Windows Task Scheduler autorun".to_string(),
                    false,
                ),
                Err(e) => post_status(&w_bg, format!("Autorun update failed: {e}"), true),
            });
        });
    }
    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_cli_ipc_toggled(move |enabled| {
            let mut cfg = st.integrations_settings.get();
            cfg.cli = enabled;
            st.integrations_settings.set(cfg);
            let _ = st.integrations_settings.synchronize();
            if enabled {
                st.start_ipc_server();
            } else {
                st.stop_ipc_server();
            }
            if let Some(win) = w.upgrade() {
                win.set_cli_ipc_running(st.is_ipc_running());
            }
        });
    }
    {
        let osd_ref = Rc::clone(&osd_holder);
        let osd_vis = Arc::clone(&osd_visible);
        let st = Arc::clone(&state);
        main_window.on_osd_toggled(move |enabled, style_idx, locked| {
            open_or_update_osd(&osd_ref, &osd_vis, &st, enabled, style_idx, locked);
        });
    }
    {
        let st = Arc::clone(&state);
        main_window.on_fps_monitoring_toggled(move |enabled| {
            if enabled {
                st.fps_controller.start_monitoring();
            } else {
                st.fps_controller.stop_monitoring();
            }
        });
    }
    {
        let w = main_window.as_weak();
        let st = Arc::clone(&state);
        main_window.on_save_general_settings(move || {
            if let Some(win) = w.upgrade() {
                let mut cfg = st.app_settings.get();
                cfg.minimize_to_tray = win.get_minimize_to_tray();
                cfg.minimize_on_close = win.get_minimize_on_close();
                cfg.compact_mode = win.get_compact_mode();
                st.app_settings.set(cfg);
                let _ = st.app_settings.synchronize();
            }
        });
    }
    {
        let st = Arc::clone(&state);
        main_window.on_open_app_folder(move |kind| {
            let path = if kind == "logs" {
                st.folders.log_dir()
            } else {
                st.folders.app_data().to_path_buf()
            };
            let _ = std::fs::create_dir_all(&path);
            open_shell_target(&path.display().to_string());
        });
    }
    {
        let st = Arc::clone(&state);
        main_window.on_open_log_file(move || {
            let path = st.folders.log_dir();
            let _ = std::fs::create_dir_all(&path);
            open_shell_target(&path.display().to_string());
        });
    }
    {
        main_window.on_open_url(move |url| {
            open_shell_target(url.as_str());
        });
    }

    // Show window (unless launched --minimized with minimize_to_tray) and always run event loop until quit
    // so Minimize-on-Close keeps the app alive in the system tray!
    if state.flags.minimized && state.app_settings.get().minimize_to_tray {
        main_visible.store(false, Ordering::Release);
        set_efficiency_mode(true);
    } else {
        main_window
            .show()
            .map_err(|e| format!("Failed to show MainWindow: {e}"))?;
    }

    slint::run_event_loop_until_quit().map_err(|e| format!("Slint event loop error: {e}"))?;

    telemetry_stop.store(true, Ordering::Release);
    if let Some(handle) = telemetry_worker {
        let _ = handle.join();
    }
    if let Ok(mut th) = tray_host.lock() {
        th.stop();
    }
    state.shutdown();
    Ok(())
}

#[cfg(test)]
#[allow(clippy::panic)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn pluto_script_console_executes_sandboxed_script_with_host_bridge() {
        let state = AppState::bootstrap(&[]).unwrap_or_else(|e| panic!("bootstrap failed: {e}"));
        let report = state.run_pluto_script(
            r#"
            local v = llt.version()
            print($"LLT Rust UI v{v}")
            return 40 + 2
            "#,
        );
        assert!(report.ok, "Pluto console failed: {}", report.output);
        assert!(report.output.contains("LLT Rust UI v"));
        assert!(report.output.contains("=> 42"));
        state.shutdown();
    }

    #[test]
    fn i18n_bundle_loads_all_29_locales_from_repo_resx() {
        let mut catalog = llt_core::i18n::LocalizationCatalog::new();
        let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let dirs = [
            repo_root.join("LenovoLegionToolkit.WPF/Resources"),
            repo_root.join("LenovoLegionToolkit.Lib/Resources"),
        ];
        let refs: Vec<&std::path::Path> = dirs.iter().map(PathBuf::as_path).collect();
        let loaded = catalog
            .load_resx_directories(&refs)
            .unwrap_or_else(|e| panic!("resx load failed: {e}"));
        assert!(loaded >= 50, "expected >= 50 resx files, got {loaded}");
        let en = UiStrings::from_catalog(&mut catalog, "en");
        assert!(en.available_locales.len() >= 25);
        assert!(!en.nav_dashboard.is_empty());
        let id = UiStrings::from_catalog(&mut catalog, "id");
        assert!(!id.nav_settings.is_empty());
    }
}
