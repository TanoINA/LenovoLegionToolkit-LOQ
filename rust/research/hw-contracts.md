# Research: Verified Hardware IOCTL, WMI, Display, Power, & LOQ Contracts

Verified directly from `LenovoLegionToolkit.Lib/` (`v2.38.0.0-loq`, commit `08e3b13a`).

## 1. Kernel Drivers & IOCTLs
- `\\.\EnergyDrv` (`FILE_READ_DATA | FILE_WRITE_DATA`, `FILE_SHARE_READ | FILE_SHARE_WRITE`, `OPEN_EXISTING`):
  - `0x83102138` `IOCTL_ENERGY_BATTERY_INFORMATION` (`u32` index `0..2` -> 84-byte `LENOVO_BATTERY_INFORMATION`, `Temperature` at offset 14)
  - `0x831020E8` `IOCTL_ENERGY_SETTINGS` (shared query `0x2`: AlwaysOnUSB, FnLock bit 10, OneLevelWhiteKB bit 4/5)
  - `0x831020F8` `IOCTL_ENERGY_BATTERY_CHARGE_MODE` (query `0xFF`: `0x20` Conservation, `0x04` RapidCharge, else Normal; writes `[0x08,0x03]`, `[0x05,0x08]`, `[0x05,0x07]`)
  - `0x83102150` `IOCTL_ENERGY_BATTERY_NIGHT_CHARGE` (query `0x11`: bit 0 valid, bit 4 On; writes `0x80000012` / `0x12`)
  - `0x83102144` `IOCTL_ENERGY_KEYBOARD` (WhiteKB driver: cap `0x1`, read `guard|0x2`, write `guard|(level<<16)|0x3`)
  - `0x8310213C` `IOCTL_ENERGY_SMART_POWER` (DYTC / ITS mode)
  - `0x831020D8` `IOCTL_KEY_WAIT_HANDLE`, `0x831020CC` `IOCTL_KEY_VALUE`
- `\\.\IBMPmDrv` (`FILE_READ_DATA`):
  - `0x0022261C`, `0x0022262C`, `0x00222630`, `0x00222634`, `0x00222638` (Charge Threshold)

## 2. ABI Struct Size Invariants (Tested in `llt-hw`)
- `SP_DEVICE_INTERFACE_DETAIL_DATA_W` (x64): **8 bytes** (never manual offset!)
- `LENOVO_BATTERY_INFORMATION`: **84 bytes**, `temperature` at **offset 14**
- `DISPLAYCONFIG_DEVICE_INFO_HEADER`: **20 bytes**
- `DisplayConfigGetAdvancedColorInfo` (`Type=9`): **32 bytes**
- `DisplayConfigGetAdvancedColorInfo2` (`Type=15`): **36 bytes**
- `DisplayConfigSetBoolState` (`Type=10/16/17`): **24 bytes**
- `DisplayConfigGetSourceDpiScale` (`Type=-3`): **32 bytes**
- `DisplayConfigSetSourceDpiScale` (`Type=-4`): **24 bytes**
- `FanTable::to_bytes()`: **64 bytes** little-endian (`FSTM@0`, `FSID@1`, `FSTL@2..6`, `FSS0..FSS9@6..26`, zero-padded `26..64`)

## 3. Power Modes, Overlay GUIDs, & LOQ Quirks
- `LENOVO_GAMEZONE_DATA.GetSmartFanMode` / `SetSmartFanMode` uses wire offset `+1`: `Quiet=1`, `Balance=2`, `Performance=3`, `Extreme=224`, `GodMode=255`.
- `GodMode` capability mask: `CAPABILITY_ID_MASK = 0xFFFF_00FF` before `LENOVO_OTHER_METHOD.GetFeatureValue/SetFeatureValue` (except `CPUOverclockingEnable = 0x0108FF00` sent unmasked).
- Windows Power Plan Balanced base GUID: `381b4222-f694-41f0-9685-ff5bb260df2e`.
- Windows Power Mode overlays (`powrprof.dll!PowerSetActiveOverlayScheme`):
  - `BestPowerEfficiency`: `961cc777-2547-4f9d-8174-7d86181b8a7a`
  - `Balanced`: `00000000-0000-0000-0000-000000000000`
  - `BestPerformance`: `ded574b5-45a0-4f42-8737-46345c09c238`
- **LOQ AC Power Guard**: On `LegionSeries::Loq` when AC is connected, `WindowsPowerMode::BestPowerEfficiency` is coerced to `WindowsPowerMode::Balanced` because EC firmware rejects the efficiency overlay on AC.
- **LOQ dGPU Wake-Pulse**: `CreateDXGIFactory2` -> `IDXGIFactory6::EnumAdapters1` matching NVIDIA `0x10DE` -> `D3D11CreateDevice(D3D_DRIVER_TYPE_UNKNOWN, BGRA_SUPPORT, SDK_VERSION=7)` held for 3s on AC/Resume so firmware re-evaluates AC power budgets.
- **FnLock Polarity**: `LegionSeries <= LegionLegacy || LegionSeries == Loq` uses direct polarity; non-gaming series (IdeaPad/Yoga/ThinkBook/Motorola) invert bit 10 on read & write.
