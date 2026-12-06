# Wave 4 Contracts: Full Rust UI (`llt-ui`, Slint Fluent + Win32 Shell)

## 1. Main Window & Single Instance
- Default `1250x780` (min `650x600`), Compact `900x620` (min `550x480`).
- Titlebar badges: Log indicator, Device Info (model name), Theme toggle (System/Light/Dark).
- Main Nav order: Dashboard, Keyboard Backlight, LampArray (Gen 10+), Battery, Automation, Macro, Packages, Pluto Scripts & Plugins (replaces Roslyn `ScriptWindow` + `.NET` `ExtensionManager`).
- Footer Nav order: Settings, Donate, About.
- Shortcuts: `Ctrl+Tab` / `Ctrl+Shift+Tab`, `Ctrl+1..N`.
- Single-instance Mutex: `LenovoLegionToolkit_Mutex_6efcc882-924c-4cbc-8fec-f45c25696f98`.
- Single-instance Event: `LenovoLegionToolkit_Event_6efcc882-924c-4cbc-8fec-f45c25696f98`.
- Efficiency mode when hidden/minimized: `IDLE_PRIORITY_CLASS` + `ProcessPowerThrottling`.

## 2. Win32 Tray & OSD Overlay
- System Tray: `Shell_NotifyIconW` (`NIM_ADD`, `uVersion = 4`, `WM_USER + 1069`, re-add on `TaskbarCreated`). Left-click restores MainWindow; right-click shows Quick Actions -> Nav Pages -> Open -> Close.
- OSD Overlay: Style 0 = Panel (vertical), Style 1 = Bar (horizontal). Win32 `WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED` + `WS_EX_TRANSPARENT` when locked. `SetWindowPos(HWND_TOPMOST, ..., SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE)`.
- Thresholds: Temp 75/90C, Usage 70/90%, FPS critical < 30, LowFPS delta >= 30.

## 3. Secondary Dialogs
- GodMode Settings: presets, CPU/GPU power sliders, 10-point monotonic `FanCurveEditor` (`pt[i] >= pt[i-1]`, `pt[i] <= pt[i+1]`, `pt[i] >= min_curve[i]`), Fan Full Speed toggle, AMD PBO/OC.
- GPU Overclocking: Core/Memory MHz delta sliders, Voltage Cap/Lock mV sliders.
- AMD Overclocking (5x click BIOS card in Device Info): Settings, Curve Optimizer, Curve Shaper 5x3, Advanced FMax/X3D/Power limits.
- Pluto Script Console & `.pluto` Plugin Manager: replaces Roslyn `ScriptWindow` and `.NET DLL` plugins with sandboxed `PlutoLang 0.13.3` execution (`Ctrl+Enter` Run) and manifest permission viewer.
