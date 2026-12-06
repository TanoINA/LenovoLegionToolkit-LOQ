pub mod flags;
pub mod folders;
pub mod i18n;
pub mod logging;
pub mod messaging;
pub mod settings;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("path resolution error: {0}")]
    PathResolution(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("XML parse error: {0}")]
    Xml(String),
}

#[cfg(test)]
#[allow(clippy::panic)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::flags::AppFlags;
    use crate::folders::AppFolders;
    use crate::i18n::LocalizationCatalog;
    use crate::logging::LltLogger;
    use crate::messaging::{AppMessage, EventBus};
    use crate::settings::*;

    fn temp_folders(tag: &str) -> (AppFolders, PathBuf) {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("llt_core_test_{tag}_{nanos}"));
        let folders =
            AppFolders::with_app_data(&dir).unwrap_or_else(|e| panic!("temp folders failed: {e}"));
        (folders, dir)
    }

    #[test]
    fn golden_csharp_settings_json_roundtrip() {
        // Exact JSON emitted by C# v2.38.0.0-loq ApplicationSettings
        let csharp_json = r#"{
  "Theme": "Dark",
  "AccentColor": { "R": 255, "G": 33, "B": 42 },
  "AccentColorSource": "Custom",
  "PowerModeMappingMode": "WindowsPowerMode",
  "PowerPlans": {
    "Balance": "381b4222-f694-41f0-9685-ff5bb260df2e"
  },
  "PowerModes": {
    "Quiet": "BestPowerEfficiency",
    "Performance": "BestPerformance"
  },
  "MinimizeToTray": true,
  "TemperatureUnit": "C",
  "SmartFnLockFlags": "Ctrl, Alt",
  "BackGroundImageFilePath": "C:\\wallpapers\\loq.png",
  "Opacity": 0.45,
  "BackgroundImageStretch": "Crop",
  "BackdropType": "Mica",
  "KeepDgpuAwake": true,
  "LockedPStateId": 0,
  "PStatePinMode": "Max",
  "PowerButtonLedBrightness": 4
}"#;

        let parsed: ApplicationSettingsStore = serde_json::from_str(csharp_json)
            .unwrap_or_else(|e| panic!("failed to parse C# settings.json: {e}"));
        assert_eq!(parsed.theme, Theme::Dark);
        assert_eq!(
            parsed.accent_color,
            Some(RGBColor {
                r: 255,
                g: 33,
                b: 42
            })
        );
        assert_eq!(parsed.background_image_file_path, r"C:\wallpapers\loq.png");
        assert!(parsed.keep_dgpu_awake);
        assert_eq!(parsed.locked_pstate_id, 0);
        assert_eq!(
            parsed.power_modes.get(&PowerModeState::Performance),
            Some(&WindowsPowerMode::BestPerformance)
        );

        // Verify re-serialized output retains exact C# property casing (`BackGroundImageFilePath`)
        let reencoded = serde_json::to_string_pretty(&parsed)
            .unwrap_or_else(|e| panic!("re-encode failed: {e}"));
        assert!(reencoded.contains("\"BackGroundImageFilePath\""));
        assert!(reencoded.contains("\"Theme\": \"Dark\""));
    }

    #[test]
    fn corrupt_settings_file_is_backed_up_and_recovers_to_default() {
        let (folders, dir) = temp_folders("backup");
        let store: SettingsStore<IntegrationsSettingsStore> =
            SettingsStore::new(&folders, FILE_INTEGRATIONS);
        fs::write(store.path(), "{not valid json!!!")
            .unwrap_or_else(|e| panic!("write corrupt json failed: {e}"));

        let loaded = store.get();
        assert!(!loaded.cli);
        assert!(!loaded.hwinfo);

        let backups: Vec<_> = fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("read_dir failed: {e}"))
            .filter_map(|e| e.ok().map(|x| x.file_name().to_string_lossy().into_owned()))
            .filter(|name| name.starts_with("integrations_backup_") && name.ends_with(".json"))
            .collect();
        assert_eq!(backups.len(), 1, "expected 1 backup file, got {backups:?}");

        // Atomic update + persist + reload
        store
            .update(|s| s.cli = true)
            .unwrap_or_else(|e| panic!("update failed: {e}"));
        store.reset();
        assert!(store.get().cli);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn app_flags_load_and_save_args_txt_parity() {
        let (folders, dir) = temp_folders("flags");
        fs::write(
            folders.file_in_app_data("args.txt"),
            "--trace\r\n--minimized\r\n--proxy-url=http://127.0.0.1:8080\r\n",
        )
        .unwrap_or_else(|e| panic!("write args.txt failed: {e}"));

        let startup = vec![
            "--debug".to_string(),
            "--proxy-url=https://override.local:8443".to_string(),
        ];
        let flags = AppFlags::load(&startup, &folders);
        assert!(flags.is_trace_enabled);
        assert!(flags.minimized);
        assert!(flags.debug);
        assert_eq!(
            flags.proxy_url.as_deref(),
            Some("https://override.local:8443")
        );

        flags
            .save(&folders)
            .unwrap_or_else(|e| panic!("save flags failed: {e}"));
        let reloaded = AppFlags::load(&[], &folders);
        assert_eq!(reloaded, flags);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resx_loader_parses_all_116_localization_files_from_repo() {
        let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let dirs = [
            repo_root.join("LenovoLegionToolkit.WPF/Resources"),
            repo_root.join("LenovoLegionToolkit.Lib/Resources"),
            repo_root.join("LenovoLegionToolkit.Lib.Automation/Resources"),
            repo_root.join("LenovoLegionToolkit.Lib.Macro/Resources"),
        ];
        let dir_refs: Vec<&std::path::Path> = dirs.iter().map(PathBuf::as_path).collect();

        let mut catalog = LocalizationCatalog::new();
        let count = catalog
            .load_resx_directories(&dir_refs)
            .unwrap_or_else(|e| panic!("load_resx_directories failed: {e}"));
        assert_eq!(count, 116, "expected 4 x 29 = 116 localization .resx files");
        assert_eq!(catalog.available_locales().len(), 29);
        assert_eq!(catalog.get("AboutPage_AppName"), "Lenovo Legion Toolkit");

        // Fallback to English when a key is missing in a locale
        catalog.set_active_locale("id");
        assert_ne!(catalog.get("AboutPage_AppName"), "");
        assert_eq!(catalog.get("NonExistent_Key_XYZ"), "NonExistent_Key_XYZ");
    }

    #[test]
    fn logger_and_event_bus_work() {
        let (folders, dir) = temp_folders("log_bus");
        let logger = LltLogger::new(&folders, true);
        logger.trace(file!(), line!(), "test_fn", "hello trace");
        assert!(logger.log_path().exists());

        let err_path = logger
            .error_report("Crash", "sample details")
            .unwrap_or_else(|e| panic!("error_report failed: {e}"));
        assert!(err_path.exists());

        let bus = EventBus::default();
        let mut rx = bus.subscribe();
        let delivered = bus.publish(AppMessage::ShowApp);
        assert_eq!(delivered, 1);
        assert_eq!(rx.try_recv().ok(), Some(AppMessage::ShowApp));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn all_21_settings_defaults_serialize_and_deserialize() {
        macro_rules! check_default_roundtrip {
            ($ty:ty) => {{
                let val = <$ty>::default();
                let json = serde_json::to_string_pretty(&val)
                    .unwrap_or_else(|e| panic!("serialize {} failed: {e}", stringify!($ty)));
                let back: $ty = serde_json::from_str(&json)
                    .unwrap_or_else(|e| panic!("deserialize {} failed: {e}", stringify!($ty)));
                assert_eq!(val, back, "roundtrip mismatch for {}", stringify!($ty));
            }};
        }

        check_default_roundtrip!(AmdOverclockingSettingsStore);
        check_default_roundtrip!(ApplicationSettingsStore);
        check_default_roundtrip!(BalanceModeSettingsStore);
        check_default_roundtrip!(GodModeSettingsStore);
        check_default_roundtrip!(GPUOverclockSettingsStore);
        check_default_roundtrip!(HardwareSensorSettingsStore);
        check_default_roundtrip!(IntegrationsSettingsStore);
        check_default_roundtrip!(ITSModeSettingsStore);
        check_default_roundtrip!(LampArraySettingsStore);
        check_default_roundtrip!(NotificationSettingsStore);
        check_default_roundtrip!(OsdSettingsStore);
        check_default_roundtrip!(PackageDownloaderSettingsStore);
        check_default_roundtrip!(RGBKeyboardSettingsStore);
        check_default_roundtrip!(SpecialKeySettingsStore);
        check_default_roundtrip!(SpectrumKeyboardSettingsStore);
        check_default_roundtrip!(SunriseSunsetSettingsStore);
        check_default_roundtrip!(UpdateSettingsStore);
        check_default_roundtrip!(MacroSettingsStore);
        check_default_roundtrip!(DashboardSettingsStore);
        check_default_roundtrip!(SensorsControlSettingsStore);

        // AutomationSettingsStore generates fresh UUIDs per Default::default(), so verify parsed equality.
        let auto = AutomationSettingsStore::default();
        assert_eq!(auto.pipelines.len(), 3);
        let auto_json = serde_json::to_string_pretty(&auto)
            .unwrap_or_else(|e| panic!("serialize automation failed: {e}"));
        let auto_back: AutomationSettingsStore = serde_json::from_str(&auto_json)
            .unwrap_or_else(|e| panic!("deserialize automation failed: {e}"));
        assert_eq!(auto, auto_back);
    }
}
