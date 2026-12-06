# Research: Wave 2 Contracts — RGB/Spectrum HID, Macro, & Automation

Verified directly from `LenovoLegionToolkit.Lib/`, `LenovoLegionToolkit.Lib.Macro/`, and `LenovoLegionToolkit.Lib.Automation/`.

## 1. RGB & Spectrum HID (`llt-rgb`)
- 4-Zone RGB (`VID 0x048D`, `PID & 0xFF00 == 0xC900`, `FeatureReportByteLength == 0x21` / 33 bytes):
  - `LENOVO_RGB_KEYBOARD_STATE` (`Pack = 1`, 33 bytes): `[0xCC, 0x16, Effect, Speed, Brightness, Z1(3), Z2(3), Z3(3), Z4(3), 0x00, WaveLTR, WaveRTL, Unused(13)]`.
  - Write-only via `HidD_SetFeature`; WMI `LENOVO_GAMEZONE_DATA.SetLightControlOwner(1|0)`.
- Spectrum Per-Key RGB (`VID 0x048D`, `FeatureReportByteLength == 0x03C0` / 960 bytes):
  - Header `[0x07, Op, 0xC0, 0x03]` (except `EffectChange` `0xCB` which writes `(payload_end - 4) as u16` LE at bytes `2..4`).
  - Opcodes: `Compatibility=0xD1`, `KeyCount=0xC4`, `KeyPage=0xC5`, `ProfileChange=0xC8`, `ProfileDefault=0xC9`, `Profile=0xCA`, `EffectChange=0xCB`, `Effect=0xCC`, `GetBrightness=0xCD`, `Brightness=0xCE`, `AuroraStartStop=0xD0`, `AuroraSendBitmap=0xA1`, `GetLogoStatus=0xA5`, `LogoStatus=0xA6`.
- LampArray: 12 `LampEffectType` software/WinRT Dynamic Lighting effects (`lamp_array.json`), mutually exclusive with 4-zone/Spectrum when `--enable-lamp-array` is active.

## 2. Macro Engine (`llt-macro`)
- `macro.json`: dictionary key `"Source,Key"` (no space, e.g. `"Keyboard,96"`), `Point` `"X, Y"`, `Delay` .NET `TimeSpan` `"hh:mm:ss[.fffffff]"`.
- Enums: `MacroSource = { Unknown, Keyboard, Mouse }`, `MacroDirection = { Unknown, Down, Up, Wheel, HorizontalWheel, Move }`.
- Allowed hotkeys: `VK_NUMPAD0..=VK_NUMPAD9` (`0x60..=0x69`).
- `SendInput` sets `dwExtraInfo = 1337` (`MAGIC_EXTRA_INFO`), normalizes `Move` across virtual desktop via `MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK` (`65535.0 * (p - origin) / (extent - 1) + 0.5`), and releases held `Down` inputs in LIFO order on finish or cancellation.
- ABI invariant tested: `size_of::<INPUT>() == 40` on x64 Windows.

## 3. Automation Engine (`llt-automation`)
- `automation.json` uses Newtonsoft `TypeNameHandling.Auto` with `$type`:
  - **34 Triggers** under `"LenovoLegionToolkit.Lib.Automation.Pipeline.Triggers.<Class>, LenovoLegionToolkit.Lib.Automation"`.
  - **49 Steps** under `"LenovoLegionToolkit.Lib.Automation.Steps.<Class>, LenovoLegionToolkit.Lib.Automation"` PLUS native **`PlutoScriptAutomationStep`**.
- Execution semantics:
  - Pipelines evaluated in list order; `IsExclusive` (default `true`) stops subsequent pipelines once matched (even if a step errors).
  - Quick Actions (`Trigger == null`) never fire from events and execute via `RunNow` bypassing `IsEnabled`.
  - `QuickActionAutomationStep` recursively expands referenced Quick Action steps.
  - `RunOnStartup` skips steps where `is_dangerous_on_startup() == true` (`AirplaneMode`, `CloseApp`, `DeactivateGPU`, `HybridMode`, `TurnOffMonitors`, `WiFi`).
  - `AutomationContext.last_run_output` carries output from `RunAutomationStep`, `CycleGodModePresetAutomationStep`, and `PlutoScriptAutomationStep` into `$RUN_OUTPUT$` placeholders in `NotificationAutomationStep`.
