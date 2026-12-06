# [HEAVY EXPERIMENTAL / BUGGED / ARCHIVED] Pure Rust + Slint + Pluto Port

> **WARNING: HEAVY EXPERIMENTAL / BUGGED / ARCHIVED**
>
> This `rust/` prototype is **NOT** ready for daily use and is **no longer actively maintained**.
> Multiple hardware controls, UI interactions, and edge cases remain broken or incomplete compared to the mature .NET 9 WPF version.
>
> **Use the stable C# / .NET 9 WPF edition on `master` instead.**

## What This Archive Contains

An experimental 12-crate pure-Rust rewrite (`slint 1.19.1` GUI + embedded `PlutoLang/Pluto` 0.13.3 scripting + native Win32/WMI/NVAPI/HID/ETW bindings) targeting zero-.NET runtime deployment for Lenovo Legion / LOQ laptops:

- `crates/llt-core` - Settings JSON schemas (21 files), `.resx` localization loader (29 locales), logging, EventBus
- `crates/llt-ipc` & `crates/llt-cli` - Named Pipe IPC (`LenovoLegionToolkit-IPC-0`) and `llt.exe` CLI
- `crates/llt-pluto` - Sandboxed `PlutoLang/Pluto` 0.13.3 VM and `.pluto` plugin host
- `crates/llt-hw` - Lenovo WMI, EnergyDrv/IBMPmDrv IOCTLs, DisplayConfig, DXGI/D3D11, WASAPI, Wi-Fi, Autorun
- `crates/llt-rgb` - 4-Zone RGB HID, Spectrum Per-Key HID, LampArray renderer
- `crates/llt-macro` - Win32 `WH_KEYBOARD_LL`/`WH_MOUSE_LL` + `SendInput` macro engine
- `crates/llt-automation` - Polymorphic `automation.json` engine with `PlutoScriptAutomationStep`
- `crates/llt-sensors` - Dynamic `nvapi64.dll` FFI, GPU/OC/VF curve, WMI/PDH sensors, DxgKrnl ETW FPS
- `crates/llt-ui` - Slint Material 3 Expressive GUI, Win32 System Tray, frameless OSD
- `crates/llt-probe` & `crates/llt-spectrum-tester` - Hardware diagnostic CLI utilities
- `installer/` - Zero-.NET NSIS packaging scripts

## Known Limitations / Why Archived

- Several live hardware controls and UI flows still exhibit bugs or incomplete parity versus the C# WPF codebase on real Lenovo LOQ/Legion hardware.
- Kernel-level AMD Ryzen SMU mailbox writes and live Windows Dynamic Lighting (WinRT LampArray) output are only saved to JSON config rather than applied to hardware.
- Packages page redirects to the Lenovo Support web portal instead of running an in-app package catalog downloader.
- Automation steps marked unimplemented in `llt-automation` return errors rather than executing.
