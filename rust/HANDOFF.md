# Migration Handoff Ledger

## Current Status
- **ALL 5 WAVES + FULL AUDIT BUGFIX + MATERIAL 3 EXPRESSIVE UI OVERHAUL COMPLETE**:
  - Wave 0: Foundation, 21 Settings schemas, 116 `.resx` i18n (29 locales), Logging, EventBus, Named Pipe IPC, `llt.exe` CLI, and static-linked `PlutoLang/Pluto` 0.13.3 sandbox + `.pluto` plugin engine (with per-target/profile static lib cache in `llt-pluto/build.rs`).
  - Wave 1: Core LOQ Hardware (`llt-hw`) — 15 hardware modules (`EnergyDrv`/`IBMPmDrv` IOCTLs, SetupAPI/Battery IOCTLs, native COM WMI, Lenovo WMI facades, `Compatibility`, Power Plans + Overlay + LOQ AC Power Guard, `GodMode` + 64-byte `FanTable`, all 20 CLI features, Win32 `DisplayConfig`, DXGI + D3D11 LOQ dGPU Wake-Pulse, WASAPI Audio, NativeWifi, TaskScheduler, `SmartFnLockController`).
  - Wave 2: Peripherals & Engines (`llt-rgb`, `llt-macro`, `llt-automation`) — 4-Zone RGB HID, Spectrum Per-Key RGB HID, LampArray renderer, live Win32 `WH_KEYBOARD_LL`/`WH_MOUSE_LL` + `SendInput` Macro engine, polymorphic `$type` JSON schema for all 34 C# triggers + 49 steps + `PlutoScriptAutomationStep`, `AutomationProcessor`, and `FullIpcHandler`.
  - Wave 3: Deep Sensors & Telemetry (`llt-sensors`) — dynamic `nvapi64.dll` FFI (`NvAPI_Unload == 0xD22B_DD7E`) + PCF power control, `GpuController`, `GpuOverclockController` (V/F curve + PState 2.0), `AmdSystemStatus` crash-loop guard, `SensorsController` (all 6 `FanTableProfiles` + `FanTestDataProfile` + direct `CapabilityId` fallback), `SensorsGroupController` (precomputed tick deduplication + dGPU sleep guard), and native Win32 ETW `FpsSensorController` (`Microsoft-Windows-DxgKrnl` Event ID 184).
  - Wave 4: Pure-Rust Material 3 Expressive UI (`llt-ui`, `lenovo-legion-toolkit.exe`) — `slint 1.19.1` Material 3 Expressive Dark/Light UI (5-step tonal surface ladder, 24x24 vector SVG icons, pill nav rail, hero telemetry cards, grouped settings containers, real SVG polyline 10-point `FanCurveEditor` with hover RPM tooltip, responsive single-column collapse, Escape + backdrop modal dismiss, standard Numpad 7-8-9/4-5-6/1-2-3/0 layout, fully off-UI-thread telemetry/hydration/hardware workers, frameless draggable `OsdWindow` with `osd.json` color/opacity/position persistence, Win32 Single-Instance Mutex/Event, Win32 `Shell_NotifyIconW` System Tray using embedded resource icon ID 1, Windows Efficiency Mode, embedded UAC `requireAdministrator` + `PerMonitorV2` DPI manifest in Release builds).
  - Wave 5: Diagnostics & Release Packaging (`llt-probe`, `llt-spectrum-tester`, `rust/installer/make_nsis_rust.bat`, `rust/installer/make_installer_rust.nsi`, `rust/PARITY.md`) — optimized Release binaries + all 116 `.resx` localization files packaged in a 6.71 MB zero-.NET NSIS installer.
- **C# reference**: Untouched at repo root (`master` @ `08e3b13a`, `git status` shows only `?? rust/`).

## Post-Audit Verification Gate Results (12 Crates)
- `cargo fmt --all -- --check`: PASS
- `cargo clippy -j 4 --workspace --all-targets -- -D warnings`: PASS (0 warnings, 0 errors; workspace denies `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`)
- `cargo test -j 4 --workspace --lib --bins --tests`: **65/65 PASS**
  - `llt-automation`: 2/2
  - `llt-cli`: 1/1
  - `llt-core`: 6/6
  - `llt-hw`: 16/16
  - `llt-ipc`: 3/3
  - `llt-macro`: 3/3
  - `llt-pluto`: 5/5
  - `llt-probe`: 1/1
  - `llt-rgb`: 5/5
  - `llt-sensors`: 15/15
  - `llt-spectrum-tester`: 1/1
  - `llt-ui`: 7/7
- `cargo build --release -j 4 --workspace`: PASS (`HasRequireAdmin=True`, `HasPerMonitorV2=True`)
  - `lenovo-legion-toolkit.exe`: 19,131,904 bytes (18.25 MB)
  - `llt.exe`: 595,456 bytes (581 KB)
  - `llt-probe.exe`: 687,104 bytes (671 KB)
  - `llt-spectrum-tester.exe`: 497,152 bytes (486 KB)
- `rust\installer\make_nsis_rust.bat`: PASS
  - `LenovoLegionToolkitSetup-v2.38.0.0-loq-rust_Build20261207_NSIS.exe`: 7,038,934 bytes (6.71 MB, zero .NET runtime, includes all 116 `.resx` files across 29 locales)
