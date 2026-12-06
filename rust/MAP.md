# Whole-App Rust Migration Map — Lenovo Legion Toolkit (LOQ Edition)

Baseline C# reference: `master` @ `08e3b13a` (`v2.38.0.0-loq`, ~102K LOC across 714 `.cs` + 115 `.xaml` files).
Original C# projects stay untouched at repo root until Wave 5 cutover.

## Crate Architecture (`rust/Cargo.toml`)

| Rust Crate | C# Source Equivalent(s) | Wave | Status |
|---|---|---|---|
| `llt-core` | `Lib/Settings/*`, `Lib/Utils/{Folders,Log,Flags}`, `Lib/Messaging/*`, `WPF/Resources/*.resx` | Wave 0 | Done |
| `llt-ipc` | `CLI.Lib/*`, `WPF/CLI/IpcServer.cs` (wire protocol + ACL server + client) | Wave 0 | Done |
| `llt-cli` (`llt.exe`) | `CLI/Program.cs`, `CLI/IpcClient.cs` | Wave 0 | Done |
| `llt-pluto` | `Lib/Scripting/*` + `.pluto` plugins (replaces Roslyn & .NET DLL plugins) | Wave 0 | Done |
| `llt-hw` | `Lib/System/*`, `Lib/Features/*`, `Lib/Controllers/{GodMode,SmartFnLock,Display,GPU,Power,Battery}*`, `WindowsDisplayAPI`, `ManagedNativeWifi`, `NAudio.Wasapi`, `TaskScheduler` | Wave 1 | Done |
| `llt-rgb` | `Lib/Controllers/{RGBKeyboardBacklight,SpectrumKeyboardBacklight}*`, `LampArray` | Wave 2 | Done |
| `llt-macro` | `Lib.Macro/*` | Wave 2 | Done |
| `llt-automation` | `Lib.Automation/*` + `PlutoScriptAutomationStep` | Wave 2 | Done |
| `llt-sensors` | `Lib/Controllers/Sensors/*`, `NvAPIWrapper`, `LibreHardwareMonitorLib`, `ZenStates-Core`, `PresentMonFps` | Wave 3 | Done |
| `llt-ui` (`lenovo-legion-toolkit.exe`) | `WPF/*` (115 XAML views, Slint Fluent UI, Fan Curve, Spectrum editor, Tray, OSD Z-band) | Wave 4 | Done |
| `llt-probe` / `llt-spectrum-tester` | `Probe/*`, `SpectrumTester/*`, NSIS installer (`make_nsis.bat`) | Wave 5 | Done |

## Wave Schedule & Gate Criteria

### Wave 0 — Foundation, Settings, IPC/CLI, & Pluto Sandbox
- `rust/DECISIONS.md`, `rust/MAP.md`, `rust/GLOSSARY.md`, `rust/RULES.md`, `rust/research/*`
- `llt-core`: 100% Newtonsoft-compatible JSON settings (`%LOCALAPPDATA%\LenovoLegionToolkit\*.json`) with atomic write + backup recovery, rolling file logger, `AppFlags`, `.resx` -> JSON i18n converter + runtime loader, typed broadcast `EventBus`.
- `llt-ipc` & `llt-cli`: 100% wire-compatible Windows Named Pipe (`LenovoLegionToolkit-IPC-0`, Message mode, UTF-8 no BOM, 1 MiB cap, current-user DACL) + `llt.exe` CLI grammar & exit codes.
- `llt-pluto`: Static-linked `PlutoLang/Pluto` `0.13.3` via MSVC C++20 `build.rs`, exception-safe `extern "C"` bridge, compile-time + runtime sandbox, `llt.*` host API, `.pluto` plugin manifest/loader.
- **Gate**: `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (golden JSON, live Windows Named Pipe loopback + ACL + 1 MiB boundary + UTF-8 chunk split, Pluto syntax + sandbox escape + timeout + memory cap + plugin lifecycle).

### Wave 1 — Core LOQ Hardware (`llt-hw`)
- Win32 IOCTL driver wrapper (`\\.\EnergyDrv`), SetupAPI/Battery IOCTL (with ABI `size_of` unit tests per `AGENTS.md`), WMI (`LENOVO_GAMEZONE_DATA`, `LENOVO_FAN_METHOD`, `LENOVO_OTHER_METHOD`, `LENOVO_CAPABILITY_DATA_01`), PowerMode/GodMode/FanTable, Win32 `QueryDisplayConfig`/`SetDisplayConfig`, DXGI dGPU Pulse monitor, WASAPI Audio, NativeWifi, TaskScheduler.

### Wave 2 — Peripherals & Engines (`llt-rgb`, `llt-macro`, `llt-automation`)
- 4-Zone RGB, White KB, Spectrum HID per-key RGB, WinRT LampArray.
- Macro recorder & player (`WH_KEYBOARD_LL`/`WH_MOUSE_LL`).
- Full Automation engine (all triggers, all steps, polymorphic `$type` JSON roundtrip, plus `PlutoScriptAutomationStep`).

### Wave 3 — Deep Telemetry & Sensors (`llt-sensors`)
- `nvapi64.dll` dynamic FFI (GPU clock/temp/power/P-state/OC).
- Pure-Rust CPU/GPU/Fan/VRM sensor readers replacing `LibreHardwareMonitorLib` and `ZenStates-Core`.
- ETW-based FPS telemetry replacing `PresentMonFps`.

### Wave 4 — Full Rust UI (`llt-ui`, Slint Fluent)
- All pages & dialogs: Dashboard, Power/GodMode + interactive Fan Curve canvas, Keyboard/Spectrum visual editor, Battery, Display, Automation, Macro, Pluto Script Runner & Plugin Manager, Packages, Settings, About.
- Win32 System Tray icon, transparent click-through OSD overlay + Z-band escalation, 25+ languages from converted `.resx`.

### Wave 5 — Parity Verification, Diagnostics, & NSIS Packaging
- `llt-probe` and `llt-spectrum-tester` binaries.
- End-to-end parity verification against C# `v2.38.0.0-loq`.
- NSIS installer packaging (`make_nsis.bat` equivalent for Rust release binaries, zero .NET runtime).
