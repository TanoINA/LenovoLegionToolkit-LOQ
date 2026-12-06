# Research: Named Pipe IPC & CLI Wire Compatibility

Verified directly from `LenovoLegionToolkit.CLI.Lib/`, `LenovoLegionToolkit.CLI/`, and `LenovoLegionToolkit.WPF/CLI/`.

## Transport & Framing
- Pipe name: `LenovoLegionToolkit-IPC-0` (Win32 path `\\.\pipe\LenovoLegionToolkit-IPC-0`).
- Mode: Windows Named Pipe **Message Mode** (`PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE`).
- Framing: OS message boundary only (no length prefix, no newline delimiter).
- Encoding: UTF-8 without BOM.
- Max message size: `1_048_576` bytes (1 MiB), enforced on both read and write.
- Server ACL: Protected DACL (`SE_DACL_PROTECTED`, inheritance stripped), granting `GENERIC_READ | GENERIC_WRITE` (equivalent to `PipeAccessRights.ReadWrite`) ONLY to the current user SID.
- Server timeouts: 10s read/write transport timeout, infinite timeout during request execution, sequential 1-instance loop (`max_instances = 1`).
- Client connect retries: 4 attempts total (initial + 3 retries), 500ms connect timeout per attempt, 30s response read timeout.

## JSON Schema (Newtonsoft.Json Defaults)
- Compact JSON, PascalCase keys, `null` properties serialized, integer enum values.
- `IpcRequest`: `{"Operation":<0..12|null>,"Name":<string|null>,"Value":<string|null>}`
- `IpcResponse`: `{"Success":<bool>,"Message":<string|null>}`
- `OperationType`:
  - `0 = Unknown`
  - `1 = ListFeatures`
  - `2 = ListFeatureValues`
  - `3 = ListQuickActions`
  - `4 = GetFeatureValue`
  - `5 = SetFeatureValue`
  - `6 = GetSpectrumProfile`
  - `7 = SetSpectrumProfile`
  - `8 = GetSpectrumBrightness`
  - `9 = SetSpectrumBrightness`
  - `10 = GetRGBPreset`
  - `11 = SetRGBPreset`
  - `12 = QuickAction`

## CLI Grammar (`llt.exe`) & Exit Codes
- `quickAction` (`qa`) `[name]` `[-l|--list]`
- `feature` (`f`) `[-l|--list]` | `get` (`g`) `<name>` | `set` (`s`) `<name>` `[value]` `[-l|--list]`
- `spectrum` (`s`) `profile` (`p`) `get|set <profile>` | `brightness` (`b`) `get|set <brightness>`
- `rgb` (`r`) `get` (`g`) | `set` (`s`) `<preset>`
- Exit codes:
  - `0`: success
  - `1`: CLI parse / validation error
  - `-1`: connection failure (`IpcConnectException`)
  - `-2`: IPC/server error (`IpcException`)
  - `-99`: unexpected error

## 20 Registered Feature Names
`always-on-usb`, `battery`, `battery-night-charge`, `flip-to-start`, `fn-lock`, `hdr`, `hybrid-mode`, `instant-boot`, `microphone`, `one-level-white-keyboard-backlight`, `over-drive`, `panel-logo-backlight`, `ports-backlight`, `power-mode`, `refresh-rate`, `resolution`, `speaker`, `touchpad-lock`, `win-key`, `white-keyboard-backlight`.
