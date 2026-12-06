# Architecture Decision Records (ADRs)

All decisions below were explicitly reviewed and approved by the repository owner prior to writing Rust code.

---

## ADR-001: Pure-Rust UI Framework — Slint
- **Status**: Accepted
- **Context**: The existing WPF app has 115 XAML views and ~42K lines of UI C# code, including a Windows 11 Fluent look, custom vector graphs (Fan Curve), interactive RGB keyboard map (Spectrum), multi-window click-through OSD with Z-band escalation, and System Tray integration. The repository is licensed under GNU GPL v3.
- **Decision**: Use **Slint** (`slint` crate with built-in Fluent style, GPLv3-compatible with this repository) combined with `windows` Win32 window handle hooks (`HWND`) for tray icon, click-through `WS_EX_TRANSPARENT | WS_EX_LAYERED` OSD, and Z-band / topmost management.
- **Consequences**: Declarative `.slint` files map cleanly from XAML; single native binary with no .NET or WebView2 runtime; custom canvas rendering supported for Fan Curve and Spectrum keyboard map.

## ADR-002: Pure-Rust Hardware Layer (Staged 2-Wave Replacement of 5 C# Libraries)
- **Status**: Accepted
- **Context**: The C# app depends on 5 custom .NET hardware packages (`LLT.LibreHardwareMonitorLib`, `LLT.NvAPIWrapper.Net`, `LLT.WindowsDisplayAPI`, `LLT.PresentMonFps`, `LLT.ZenStates-Core`) plus WMI, Win32 IOCTLs, HID/SetupAPI, WASAPI, NativeWifi, TaskScheduler, and WinRT LampArray.
- **Decision**: Reimplement 100% in Rust in two hardware waves rather than wrapping .NET DLLs:
  - **Wave 1 (`llt-hw`)**: Core LOQ hardware (WMI Lenovo classes, `EnergyDrv` IOCTL, Battery SetupAPI/IOCTL, Power/Thermal/GodMode, Win32 `QueryDisplayConfig`/`SetDisplayConfig`, DXGI dGPU pulse, WASAPI audio, NativeWifi, TaskScheduler).
  - **Wave 2 (`llt-rgb`, `llt-macro`, `llt-automation`)**: Peripherals and engines.
  - **Wave 3 (`llt-sensors`)**: Deep telemetry (`nvapi64.dll` dynamic FFI, CPU/GPU/Fan/VRM hardware sensors replacing LHM/ZenStates, ETW FPS telemetry replacing PresentMon).
- **Consequences**: Zero CLR/.NET runtime dependency at runtime; full control over Win32 ABI safety and concurrency.

## ADR-003: Scripting & Plugin Engine — Static-Linked PlutoLang/Pluto
- **Status**: Accepted
- **Context**: C# `ScriptEngine.cs` uses Roslyn C# compilation (debug-only) and external plugins are `.NET` DLLs. Rust binaries do not load `.NET` assemblies.
- **Decision**: Vendor pinned `PlutoLang/Pluto` `0.13.3` C++ source under `rust/vendor/pluto/` and statically link it via MSVC C++20 in `llt-pluto/build.rs`, wrapped behind a C++ exception-safe `extern "C"` bridge (`pluto_bridge.cpp`). Use Pluto across three surfaces:
  1. Interactive Script Runner / REPL (replacing `ScriptEngine.cs`)
  2. Native Automation Step (`PlutoScriptAutomationStep`)
  3. Sandboxed `.pluto` Plugin System (`%LOCALAPPDATA%\LenovoLegionToolkit\plugins\<id>\plugin.json` + `main.pluto`), replacing `.NET DLL` plugins.
- **Security**: Compile-time `PLUTO_NO_FILESYSTEM`, `PLUTO_NO_OS_EXECUTE`, `PLUTO_NO_BINARIES`, `PLUTO_DISABLE_HTTP_COMPLETELY`, `PLUTO_DISABLE_COMPILED`, `PLUTO_MEMORY_LIMIT`, plus runtime library whitelist (`io`/`debug`/`package`/`http`/`socket`/`ffi` excluded) and instruction/timeout guard.

## ADR-004: 100% On-Disk JSON Settings & Named Pipe CLI Compatibility
- **Status**: Accepted
- **Context**: Existing Lenovo Legion Toolkit (LOQ Edition) `v2.38.0.0-loq` users have saved settings, GodMode profiles, Automation pipelines, Macros, Fan Curves, and Spectrum RGB profiles in `%LOCALAPPDATA%\LenovoLegionToolkit\*.json`, and scripts calling `llt.exe` over Named Pipe IPC.
- **Decision**: Preserve exact filenames, `%LOCALAPPDATA%\LenovoLegionToolkit\` directory layout, Newtonsoft.Json field casing/enum representation/`$type` discriminators where present, atomic write/backup semantics, and exact Named Pipe name + framing + request/response schema. Verify with golden fixture tests copied directly from C# serialization rules.

## ADR-005: Target Platform, Localization, & Packaging
- **Status**: Accepted
- **Context**: Lenovo ACPI/WMI/EC drivers and Win32 Display/HID/WASAPI APIs are Windows-specific. The WPF app ships 25+ Crowdin `.resx` translations and an NSIS installer.
- **Decision**: Target Windows 10/11 x64 (`x86_64-pc-windows-msvc`). Automatically convert all `.resx` localization tables into Rust i18n bundles so zero translation keys are lost. Produce an NSIS installer matching existing distribution conventions with zero .NET runtime requirement.

## ADR-006: Isolated Workspace & Wave-by-Wave Verification
- **Status**: Accepted
- **Context**: The codebase is ~102K lines across 9 C# projects. Attempting an unverified single-shot rewrite risks silent ABI, serialization, and hardware bugs.
- **Decision**: Build inside `rust/` as a Cargo workspace (`llt-core`, `llt-ipc`, `llt-cli`, `llt-pluto`, `llt-hw`, `llt-rgb`, `llt-macro`, `llt-automation`, `llt-sensors`, `llt-ui`), keeping the original C# solution intact as reference. Execute in Waves 0 through 5 with full `fmt` + `clippy -D warnings` + `test` gates and user checkpoint at the end of each wave.
