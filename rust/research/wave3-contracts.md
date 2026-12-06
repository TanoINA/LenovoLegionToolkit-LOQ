# Wave 3 Contracts: Deep Sensors, NVAPI, GPU Control, Hardware Telemetry & ETW FPS

## 1. SensorsController (`SensorsController.cs` + `AbstractSensorsController.cs`)
- Unified concrete controller using 6 `FanTableProfiles` + `FanTestDataProfile` (no legacy V1-V5 subclasses).
- WMI namespace `root\WMI`:
  - `LENOVO_FAN_TABLE_DATA`: `Fan_Id`, `Sensor_ID`, `CurrentFanMaxSpeed`, `DefaultFanMaxSpeed`
  - `LENOVO_FAN_METHOD`: `Fan_GetCurrentSensorTemperature(SensorID)`, `Fan_GetCurrentFanSpeed(FanID)`
  - `LENOVO_FAN_TEST_DATA`: `FanId[]`, `FanMaxSpeed[]`, `FanMinSpeed[]`
  - `LENOVO_OTHER_METHOD`: `GetFeatureValue(IDs)`
  - `LENOVO_GAMEZONE_DATA`: `GetCPUFrequency()` -> `max(val & 0xFFFF, val >> 16)`
- Capability IDs:
  - `CpuCurrentFanSpeed = 0x04030001`
  - `GpuCurrentFanSpeed = 0x04030002`
  - `SystemCurrentFanSpeed = 0x04030004`
  - `ExtraSystemCurrentFanSpeed = 0x04030005`
  - `MotherboardCurrentTemperature = 0x05010000`
  - `CpuCurrentTemperature = 0x05040000`
  - `GpuCurrentTemperature = 0x05050000`
- 6 FanTableProfiles + FanTestDataProfile:
  - 0: CPU(4,1) GPU(5,2) SysFans[(1,4,0x04030004,1),(5,5,0x04030005,2)] Cap/Cap/CurrentTable Mobo=true
  - 1: CPU(1,1) GPU(5,2) SysFans[(4,4,0x04030004,1)] Cap/Cap/CurrentTable Mobo=true
  - 2: CPU(1,1) GPU(5,2) Req[(4,1)] Cap/Cap/CurrentTable Mobo=true
  - 3: CPU(4,1) GPU(5,2) Cap/Cap/CurrentTable Mobo=false
  - 4: CPU(3,0) GPU(4,1) FanMethod/FanMethod/CurrentTable CpuTempSId=3 GpuTempSId=4 Mobo=false
  - 5: CPU(0,0) GPU(0,1) FanMethod/FanMethod/DefaultTable CpuTempSId=3 GpuTempSId=4 Mobo=false
  - Test: CPU(0,1) GPU(0,2) None/Cap/FanTestData Mobo=false
- CPU utilization: `GetSystemTimes` (500ms throttle), `((totalSys - idleDelta) / totalSys) * 100.0`, rounded and clamped `[0, max]`.
- CPU base clock: `CallNtPowerInformation(ProcessorInformation)` (max 32 CPUs, `PROCESSOR_POWER_INFORMATION.MaxMhz`).
- CPU core clock: PDH `"\Processor Information(_Total)\% Processor Performance"` * `baseClock / 100.0`.
- GPU temp fallback: NVAPI temp if `>= 0`, else WMI GPU temp.

## 2. Hardware Sensor Group (`SensorsGroupController` + Providers)
- `HardwareSensorSnapshot`: 32-slot `f32` array indexed by `SensorItem` (default `-1.0`) + `Option<String>` GPU name.
- `HardwareUpdateScope` bitflags: `None=0, Cpu=1, Gpu=2, Memory=4, Fans=8, Storage=16, AllNonStorage=15, All=31`.
- Pure Rust telemetry sources (no .NET LibreHardwareMonitor dependency):
  - CPU: `GetSystemTimes`, `CallNtPowerInformation`, PDH `% Processor Performance`, WMI `MSAcpi_ThermalZoneTemperature` / `LENOVO_OTHER_METHOD` / `LENOVO_FAN_METHOD`, `PowerMonitor` (0..400W spike/stuck 10-retry filter), hybrid P/E-core frequencies & `CpuVoltageMode`/`CpuTemperatureSource`.
  - GPU: Native `nvapi64.dll` (core/mem clocks, core/vram temps, GPU/VideoEngine util, power with `MIN_ACTIVE_GPU_POWER = 10W` filter, dedicated VRAM used/total via NVAPI + DXGI `QueryVideoMemoryInfo`) + iGPU fallback via DXGI/PDH, plus `StripName` regex parity and dGPU sleep/inactive guard (`PoweredOff`/`Inactive`/`ShouldKeepDGPUAsleep`).
  - Memory: Win32 `GlobalMemoryStatusEx` (`MemoryUsed`, `MemoryTotal`, `MemoryUtilization`) + WMI/SMBIOS thermal fallback (`0..150C` validation).
  - Storage: NVMe/SATA storage temperature via `IOCTL_STORAGE_QUERY_PROPERTY` (`StorageDeviceTemperatureProperty = 50`) on fixed non-USB drives (skipping `BusTypeUsb` and removable media, matching `UpdateVisitor`).
  - `PawnIOHelper` detection (`PawnIO` registry + service running + `>= 2.2.0.0`, 10s cache) for UI status parity.

## 3. ETW FPS & Frametime Tracker (`FpsSensorController` / `PresentMonFps`)
- Native Win32 ETW (`advapi32.dll` `StartTraceW` / `EnableTraceEx2` / `OpenTraceW` / `ProcessTrace` / `ControlTraceW` / `CloseTrace`):
  - Session name prefix: `"PresentMon-FpsInspector-"` (cleans up orphaned sessions on start).
  - Provider: `Microsoft-Windows-DxgKrnl` (`802ec45a-1e99-4b83-9920-87c98277ba9d`), Level `TRACE_LEVEL_INFORMATION (4)`, MatchAnyKeyword `0x1`.
  - Event filter: `ProviderId == DxgKrnlGuid && EventDescriptor.Id == 184 (Present_Info) && ProcessId == target_pid`.
- `FpsCalculator`:
  - 500-frame ring buffer of inter-frame deltas in 100ns ticks (`10_000.0` ticks/ms, `10_000_000.0` ticks/s).
  - Average FPS (`count >= 2`): `(count - 1) / (sum_ticks / 1e7)`.
  - 1% Low FPS (`count == 500`): instantaneous FPS per frame (`1e7 / delta_ticks`), sort ascending, arithmetic mean of lowest `max(1, floor(len * 0.01))` (= 5 for 500).
  - Callback gate: emits once `fps > 0 && frame_time_ms > 0 && one_percent_low > 0` (also expose raw partial stats if requested, with exact C# formatted strings `Fps:0`, `LowFps:0`, `FrameTime:0.0`, default `"-1"`).
- Foreground window monitor (1000ms loop): `GetForegroundWindow` + `GetWindowThreadProcessId` + skip PID `0`/`4` + exact 25-entry case-insensitive blacklist.

## 4. NVAPI Dynamic FFI (`nvapi64.dll` via `nvapi_QueryInterface`)
- `make_nvapi_version(size, ver) = (size as u32) | ((ver as u32) << 16)`.
- Verified Function IDs:
  - `Initialize = 0x0150E828`, `Unload = 0xD7C61344`, `EnumPhysicalGPUs = 0xE5AC921F`, `GetSystemType = 0xBAAABFCC`
  - `GetGPUIDfromPhysicalGPU = 0x6533EA3E`, `EnumNvidiaDisplayHandle = 0x9ABDD40D`, `GetPhysicalGPUsFromDisplay = 0x34EF9506`, `GetConnectedDisplayIds = 0x0078DBA2`
  - `GetPCIIdentifiers = 0x2DDFB66E`, `GetFullName = 0xCEEE8E9F`, `GetRamType = 0x57F7CAAC`, `GetMemoryInfo = 0x07F9B368`
  - `GetDynamicPstatesInfoEx = 0x60DED2ED`, `GetAllClockFrequencies = 0xDCB616C3`, `GetThermalSettings = 0xE3640A56`
  - `GetCurrentPstate = 0x927DA4F6`, `GetPstatesInfoEx = 0x843C0256`, `GetPstates20 = 0x6FF81213`, `SetPstates20 = 0x0F4DAE6B`
  - Private: `EnableDynamicPstates = 0xFA579A0F`, `EnableOverclockedPstates = 0xB23B70EE`, `QueryActiveApps = 0x65B1C5F5`, `GetCoprocInfo = 0x019185BE`, `GetGC6DebugInfo = 0x7BF85571`, `SetRatedTdpControl = 0xC9E9BB33`, `GetClockBoostMask = 0x507B4B59`, `GetClockBoostRanges = 0x64B43A6A`, `GetClientClkVFPointsStatus = 0x21537AD4`, `GetClockBoostTable = 0x23F1B133`, `SetClockBoostTable = 0x0733E009`, `GetClockBoostLock = 0xE440B867`, `SetClockBoostLock = 0x39442CFB`
  - PCF: `Mode1Initialize = 0xAD298D3F`, `Mode1Unload = 0xD7C61344`, `GlobalUnload = 0xD22BDD7E`, `GetMasterInfo = 0x1071DBD3`, `ControllerGetControl = 0x93456591`, `ControllerSetControl = 0xB78734AB`, `DynamicBoostGetStatus = 0xC80068A1`, `DynamicBoostSetStatus = 0x1504FC3D`
- Verified ABI Struct Sizes:
  - `PrivateActiveApplicationV2`: 264 B (`0x00020108`), array[128]
  - `CoprocInfoV7`: 96 B (`0x00070060`), `CoprocInfoV8`: 108 B (`0x0008006C`), `raw_power_state` @ `+0x24`
  - `GC6DebugInfoV2`: 12 B (`0x0002000C`)
  - `PrivateRatedTdpControlV1`: 12 B (`0x0001000C`)
  - `PrivateClockBoostLockV2`: 780 B (`0x0002030C`), 32 * 24 B entries
  - `PrivateClockBoostMasksV1`: 6188 B (`0x0001182C`)
  - `PrivateClockBoostRangesV1`: 2344 B (`0x00010928`), 32 * 72 B entries
  - `PrivateClientClkVFPointsStatusV1`: 7208 B (`0x00021C28` / `0x00011C28`), 254 * 28 B points
  - `PrivateClockBoostTableV1`: 9248 B (`0x00022420` / `0x00012420`), 255 * 36 B entries
  - `PerformanceStates20InfoV1`: 7316 B (`0x00011C94`), `V2/V3`: 7416 B (`0x00021CF8` / `0x00031CF8`)
  - `DynamicPerformanceStatesInfoV1`: 72 B (`0x00010048`), `ClockFrequenciesV3`: 264 B (`0x00030108`), `ThermalSettingsV2`: 68 B (`0x00020044`), `DisplayDriverMemoryInfoV1/V2/V3`: 20/24/32 B, `DisplayIdsV2`: 16 B (`0x00030010`)
  - PCF MasterInfo: 12808 B (`0x00033208` at `+0x04`); ControllerControl V1: 3208 B (`0x00010C88`), V2: 5696 B (`0x00021640`).

## 5. GPUController, GPUOverclockController & AMD OC Guard
- `GPUController`: eject guard -> laptop GPU -> CoprocInfo Gc6/GcOff -> P-state -> PnP ID -> `QueryActiveApps` excluding `dwm.exe` & `explorer.exe` -> state (`Unknown|NvidiaGpuNotFound|MonitorConnected|Active|Inactive|PoweredOff`) -> GC6 sleep blocker diagnostics -> wake-up P-state re-apply. Deactivation: `KillApps` (terminate process tree) vs `RestartGPU` (`pnputil /restart-device "{instanceId}"`).
- `GPUOverclockController`: `gpu_oc.json` persistence, `LENOVO_GAMEZONE_DATA.IsSupportGpuOC()` + `NVAPI.IsAvailable()`, fallback ranges `-500..500`, `-3000..3000`, `700..1200`, Path A V/F curve (`clockMultiplier` heuristic + voltage cap/lock curve flattening + `SetClockBoostLock`), Path B legacy `SetPstates20`, crash-loop reset on non-power-state errors.
- `AmdOverclockingController` guard: `system_status.json` (`AbnormalCount >= 3 -> DoNotApply`), `EncodeCoreMarginBitmask` (APU vs chiplet `(((core/8)<<8)|(core%8))<<20`), `AMD_ACPI` downcore (`0x8000`, `0x81FF`, `0x8100`).
