# Parity Verification Matrix: C# v2.38.0.0-loq vs Pure Rust + Pluto 0.13.3

Baseline reference: `master` @ `08e3b13a` (`v2.38.0.0-loq`, .NET 9 WPF).
Pure Rust workspace: `d:\bold-archimedes\rust\` (12 crates, zero .NET runtime required).

## 1. Crate-to-Project Coverage

| C# Project / Package | Pure Rust Crate / Binary | Status | Verification |
|---|---|---|---|
| `LenovoLegionToolkit.Lib` (Settings, Flags, Logging, Messaging, i18n) | `llt-core` | Complete | 6/6 tests: all 21 JSON schemas, golden C# roundtrip, atomic write & corrupt backup, `args.txt`, 116 `.resx` across 29 locales |
| `LenovoLegionToolkit.CLI.Lib` | `llt-ipc` | Complete | 3/3 tests: Newtonsoft wire format, `SECURITY_ATTRIBUTES == 24`, live Named Pipe (`LenovoLegionToolkit-IPC-0`) loopback + current-user DACL + UTF-8 chunk split |
| `LenovoLegionToolkit.CLI` (`llt.exe`) | `llt-cli` (`llt.exe`) | Complete | 1/1 test + `--help` smoke: exact CLI grammar, aliases, and exit codes (`0`, `1`, `-1`, `-2`, `-99`) |
| `Lib/Scripting` (Roslyn) + `.NET DLL` Plugins | `llt-pluto` (`PlutoLang/Pluto` 0.13.3) | Complete | 5/5 tests: static MSVC C++20 link, compile-time + runtime sandbox, 64 MB allocator cap, instruction/timeout limit, `llt.*` host API, `.pluto` plugin manifest permission enforcement |
| `Lib/System`, `Lib/Features`, `Lib/Controllers/{GodMode,Power,Display,Battery,SmartFnLock}` | `llt-hw` | Complete | 15/15 tests: `EnergyDrv`/`IBMPmDrv` IOCTLs, `SP_DEVICE_INTERFACE_DETAIL_DATA_W == 8`, `LENOVO_BATTERY_INFORMATION == 84`, `DisplayConfig` ABI structs (`20/24/32/36`), 64-byte `FanTable`, LOQ AC Power Guard, live WMI/Display/DXGI/PowerEnumerate |
| `Lib/Controllers/{RGB,Spectrum,LampArray}` | `llt-rgb` | Complete | 5/5 tests: SetupAPI HID ABI `== 8`, 33-byte 4-Zone report, 960-byte Spectrum effect binary roundtrip & Aurora bitmap, LampArray frame renderer |
| `LenovoLegionToolkit.Lib.Macro` | `llt-macro` | Complete | 3/3 tests: `INPUT == 40` x64 ABI, multi-monitor virtual desktop coordinate normalization, horizontal wheel, rollover-safe recorder + Escape stop |
| `LenovoLegionToolkit.Lib.Automation` | `llt-automation` | Complete | 2/2 tests: golden C# `automation.json` `$type` roundtrip for all 34 triggers & 49 steps + `PlutoScriptAutomationStep`, `$RUN_OUTPUT$`, `IsExclusive`, `RunOnStartup`, `IsDangerousOnStartup`, `FullIpcHandler` (all 12 IPC ops) |
| `Lib/Controllers/Sensors`, `NvAPIWrapper`, `LibreHardwareMonitorLib`, `ZenStates-Core`, `PresentMonFps` | `llt-sensors` | Complete | 15/15 tests: all NVAPI C struct sizes & version words (`264/96/108/12/780/6188/2344/7208/9248/7316/7416/72/264/68/20/24/32/16`), `CoprocInfo` offsets, PCF power control, V/F curve flattening, `PROCESSOR_POWER_INFORMATION == 24`, `MEMORYSTATUSEX == 64`, 6 `FanTableProfiles` + `FanTestDataProfile`, `PowerMonitor`, `DxgKrnl` ETW Event ID 184, 500-frame `FpsCalculator` (Avg / 1% Low / FrameTime), 25-entry blacklist |
| `LenovoLegionToolkit.WPF` (`Lenovo Legion Toolkit.exe`) | `llt-ui` (`lenovo-legion-toolkit.exe` -> installed as `Lenovo Legion Toolkit.exe`) | Complete | 6/6 tests: Slint 1.19.1 Fluent Dark/Light UI (10 pages, 4 modals, interactive 10-point Fan Curve, Spectrum/4-Zone/LampArray editor, Pluto Console + `.pluto` Plugin Manager, transparent `OsdWindow` with `raw-window-handle` HWND click-through), `NOTIFYICONDATAW == 976`, `PROCESS_POWER_THROTTLING_STATE == 12`, Single-Instance Mutex/Event, live 29-locale `.resx` loader |
| `LenovoLegionToolkit.Probe` (`Probe.exe`) | `llt-probe` (`Probe.exe`) | Complete | 1/1 test + live `--non-interactive` hardware scan across all 15 diagnostic sections |
| `LenovoLegionToolkit.SpectrumTester` (`SpectrumTester.exe`) | `llt-spectrum-tester` (`SpectrumTester.exe`) | Complete | 1/1 test + `--help` smoke: 960-byte HID diagnostic commands (`0xD1`, `0xC6`, `0x04`, `0xC7`, `0xC4`, `0xC5`), layout decoder, brightness sweep, white-key scanner |
| `make_nsis.bat` + `make_installer.nsi` | `rust/installer/make_nsis_rust.bat` + `make_installer_rust.nsi` | Complete | Zero-.NET NSIS installer packaging all 4 native Release binaries |

## 2. Known Behavioral Differences & Hardware Test Boundaries
1. **Plugin Format (ADR-003)**: Legacy `.NET DLL` plugins are intentionally replaced by sandboxed `.pluto` plugins (`%LOCALAPPDATA%\LenovoLegionToolkit\Plugins\<id>\plugin.json` + `main.pluto`) with explicit permission manifests (`read_features`, `write_features`, `run_actions`, `notify`).
2. **Pure-Rust Sensor Telemetry (ADR-002)**: Replaces `.NET` LibreHardwareMonitorLib and ZenStates-Core with native Win32/NVAPI/WMI/PDH/Storage IOCTL collectors. Ring-0 kernel MSR metrics (such as per-core CPU voltage on non-WMI boards) require kernel driver access and report `-1` when not exposed via WMI.
3. **Host-Safe Automated Testing**: Destructive or user-disruptive hardware actions (live NVAPI V/F OC writes, `pnputil /restart-device`, HID writes to physical RGB keyboards, global `WH_KEYBOARD_LL`/`WH_MOUSE_LL` hooks, elevated ETW sessions) are verified via ABI layout, codec, and unit tests rather than mutated live during `cargo test`.
