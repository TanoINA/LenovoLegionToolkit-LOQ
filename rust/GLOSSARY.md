# Domain Glossary (Lenovo Legion Toolkit - LOQ)

| Term | Meaning in C# Codebase | Rust Equivalent |
|---|---|---|
| `EnergyDrv` | Lenovo ACPI kernel driver (`\\.\EnergyDrv`) accessed via `DeviceIoControl` for battery conservation, rapid charge, Fn lock, thermal/power flags | `llt_hw::drivers::energy` |
| `GameZone` | Lenovo WMI namespace `root\WMI` class `LENOVO_GAMEZONE_DATA` (thermal/power modes, GPU overclock, hybrid mode, touchpad, Win key) | `llt_hw::wmi::gamezone` |
| `GodMode` | Custom thermal mode with per-preset CPU/GPU power limits (SPL/SPPT/FPPT/cTGP/PPAB), temp targets, and 10-point Fan Table | `llt_hw::controllers::god_mode` |
| `FanTable` | 10-step temperature/RPM curve sent via `LENOVO_FAN_TABLE_DATA` / `LENOVO_FAN_METHOD` | `llt_core::models::FanTable` + `llt_hw::wmi::fan` |
| `dGPU Pulse` | LOQ-specific DXGI wake/monitoring logic that detects discrete NVIDIA/AMD GPU active processes and wakes sleeping dGPU briefly for sensor polling | `llt_hw::gpu::dgpu_monitor` |
| `Spectrum` | Per-key RGB keyboard HID controller (VID `0x048D` ITE) with profiles, effects, and key matrix layouts | `llt_rgb::spectrum` |
| `OSD` | Transparent click-through status overlay window with Z-band escalation (`ZBID_UIACCESS` / topmost) for fullscreen games | `llt_ui::osd` |
| `Automation Pipeline` | Event-driven rules (`Trigger` -> ordered list of `AutomationStep`s) stored in `automation.json` with polymorphic `$type` | `llt_automation` |
| `Macro` | Keyboard/mouse event sequence recorded via low-level Win32 hooks (`WH_KEYBOARD_LL` / `WH_MOUSE_LL`) stored in `macros.json` | `llt_macro` |
| `IPC` | Windows Named Pipe server inside the GUI app serving commands from `llt.exe` (`LenovoLegionToolkit.CLI`) | `llt_ipc` + `llt_cli` |
| `Pluto` | `PlutoLang/Pluto` 0.13.3 (Lua 5.4/5.5 superset in C++) statically embedded and sandboxed for scripting, automation steps, and `.pluto` plugins | `llt_pluto` |
| `Folders.AppData` | `%LOCALAPPDATA%\LenovoLegionToolkit` (overridable via `--app-data` / `LLT_APPDATA` in tests) | `llt_core::folders::AppFolders` |
