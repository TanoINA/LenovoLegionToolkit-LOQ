# Research: C# Settings, Flags, Logging, Messaging, & Localization Parity

Verified directly from `d:\bold-archimedes` C# reference (`v2.38.0.0-loq`, commit `08e3b13a`).

## Settings Serialization (`AbstractSettings<T>`)
- Folder: `%LOCALAPPDATA%\LenovoLegionToolkit\` (overrideable via `LLT_APPDATA` in Rust tests).
- Format: Indented 2-space UTF-8 JSON without BOM, PascalCase property names, `StringEnumConverter` (PascalCase enum names), `null` fields included.
- Atomic writes: `<file>.<uuid_n>.tmp` -> rename overwrite.
- Corrupt file backup: `<stem>_backup_<yyyyMMddHHmmss><ext>` on parse or read failure, then fall back to default.
- Total settings stores: **21** JSON files across `Lib` (17), `Lib.Automation` (1), `Lib.Macro` (1), `WPF` (2):
  `amd_oc.json`, `settings.json`, `balancemode.json`, `godmode.json`, `gpu_oc.json`, `hardware_sensors.json`, `integrations.json`, `itsmode_settings.json`, `lamp_array.json`, `notification_settings.json`, `osd.json`, `package_downloader.json`, `rgb_keyboard.json`, `special_key.json`, `spectrum_keyboard.json`, `sunrise_sunset.json`, `update_settings.json`, `automation.json`, `macro.json`, `dashboard.json`, `sensor_dashboard.json`.
- Key schema quirks preserved verbatim:
  - `ApplicationSettings.BackGroundImageFilePath` (capital `G`)
  - `TimeOfDay.TotalSeconds` serialized alongside `Hour`, `Minute`, `Second`
  - `SpecialKeySettings.HiddenKeys` default set of 17 exact key codes
  - `MacroSettings.Sequences` dictionary key `"Source,Key"`, `MacroEvent.Point` `"X, Y"`, `MacroEvent.Delay` `"hh:mm:ss[.fffffff]"`
  - `AutomationSettings.Pipelines` preserves Newtonsoft `TypeNameHandling.Auto` `"$type"` discriminators on `Trigger` and `Steps`

## AppFlags (`args.txt`)
- 18 exact tokens (`--trace`, `--minimized`, `--skip-compat-check`, `--debug`, `--disable-tray-tooltip`, `--allow-all-power-modes-on-battery`, `--force-disable-rgbkb`, `--force-disable-spectrumkb`, `--force-disable-lenovolighting`, `--enable-lamp-array`, `--experimental-gpu-working-mode`, `--experimental-its-mode`, `--proxy-url=<url>`, `--proxy-username=<user>`, `--proxy-password=<pass>`, `--proxy-allow-all-certs`, `--disable-update-checker`, `--disable-conflicting-software-warning`).
- Load order: `startup_args` concatenated before `args.txt` (startup overrides string flags).

## Localization (`.resx`)
- 116 localization `.resx` files (29 locales x 4 projects: `WPF`, `Lib`, `Lib.Automation`, `Lib.Macro`) + 1 asset `.resx`.
- `llt_core::i18n::LocalizationCatalog` parses Microsoft ResX 2.0 XML via `quick-xml`, merges all 4 project catalogs, and resolves with `active_locale -> base_language -> en -> key` fallback.
- Active locale persists in `%LOCALAPPDATA%\LenovoLegionToolkit\lang`.

## Messaging (`MessagingCenter`)
- All 13 `IMessage` types mapped to `llt_core::messaging::AppMessage` over `tokio::sync::broadcast::Sender<AppMessage>` (`EventBus`).
