// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at http://mozilla.org/MPL/2.0/.
// Copyright (C) RAMSPDToolkit and Contributors.
// Partial Copyright (C) Michael Möller <mmoeller@openhardwaremonitor.org> and Contributors.
// All Rights Reserved.

using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;
using LenovoLegionToolkit.Lib.Controllers.Sensors.Providers;
using LenovoLegionToolkit.Lib.Features.Hybrid;
using LenovoLegionToolkit.Lib.Settings;
using LenovoLegionToolkit.Lib.System;
using LenovoLegionToolkit.Lib.Utils;
using LibreHardwareMonitor.Hardware;

namespace LenovoLegionToolkit.Lib.Controllers.Sensors;

public class SensorsGroupController : IDisposable
{
    #region Constants

    private const string UNKNOWN_NAME = "UNKNOWN";
    private const string HARDWARE_ID_NVIDIA_GPU = "NvidiaGPU";

    private const string REGEX_STRIP_AMD = @"\s+(?:with|w/)\s+(?:Radeon|Vega)\b.*$";
    private const string REGEX_STRIP_INTEL = @"\s*\d+(?:th|st|nd|rd)?\s+Gen\b";
    private const string REGEX_STRIP_NVIDIA = @"(?i)\b(?:Nvidia\s+)?(GeForce\s+(?:RTX|GTX)\s+\d{3,4}(?:\s+(Ti|SUPER|Ti\s+SUPER|M))?)\b(?:\s+Laptop\s+GPU)?(?!\S)";
    private const string REGEX_CLEAN_SPACES = @"\s+";

    #endregion

    private bool _initialized;
    public LibreHardwareMonitorInitialState InitialState { get; private set; }
    public bool IsHybrid => _cpuProvider.IsHybrid;

    private readonly SemaphoreSlim _initSemaphore = new(1, 1);
    private readonly List<IHardware> _hardware = [];

    private Computer? _computer;

    private readonly HardwareSensorSettings _settings;
    private readonly CpuSensorProvider _cpuProvider;
    private readonly GpuSensorProvider _gpuProvider;
    private readonly MemorySensorProvider _memoryProvider;
    private readonly StorageSensorProvider _storageProvider;
    private readonly List<ISensorProvider> _allProviders = [];

    private volatile bool _isResetting;
    private bool _dgpuHardwareSkipped;

    public float GetCpuFrequency(HardwareSensorSnapshot snapshot)
    {
        var showAverageFrequency = _settings.Store.ShowCpuAverageFrequency;
        if (IsHybrid)
        {
            return snapshot[showAverageFrequency ? SensorItem.CpuPAverageFrequency : SensorItem.CpuPMaxFrequency];
        }

        return snapshot[showAverageFrequency ? SensorItem.CpuAverageFrequency : SensorItem.CpuMaxFrequency];
    }

    public int AvailableVoltageCoreCount => _cpuProvider.AvailableCoreCount;

    private volatile bool _isDgpuConnected = true;
    public bool IsDgpuConnected
    {
        get => _isDgpuConnected;
        set => _isDgpuConnected = value;
    }

    private string _cachedCpuName = string.Empty;
    private (IHardware? Hardware, string? Name) _cachedGpuName;

    private readonly Lock _hardwareLock = new();
    public HardwareSensorSnapshot Snapshot { get; private set; } = new();
    private volatile bool _hardwareInitialized;

    private long _lastUpdateTick;
    private const int MIN_UPDATE_INTERVAL_MS = 100;

    private readonly Dictionary<object, SensorSubscription> _subscribers = [];
    private readonly object _producerSync = new();
    private CancellationTokenSource? _producerCts;
    private Task? _producerTask;
    public event Action<HardwareSensorSnapshot>? SensorsUpdated;

    private readonly GPUController _gpuController = IoCContainer.Resolve<GPUController>();
    private readonly HybridModeFeature _hybridModeFeature = IoCContainer.Resolve<HybridModeFeature>();

    private readonly struct SensorSubscription(TimeSpan interval, HardwareUpdateScope scope)
    {
        public TimeSpan Interval { get; } = interval;
        public HardwareUpdateScope Scope { get; } = scope;
    }

    private static readonly IDisposable NoOpDisposable = new LambdaDisposable(() => { });

    private bool IsDgpuEjectInProgress() => _hybridModeFeature.ShouldKeepDGPUAsleep();

    public SensorsGroupController(HardwareSensorSettings settings)
    {
        _settings = settings;
        _cpuProvider = IoCContainer.Resolve<CpuSensorProvider>();
        _gpuProvider = IoCContainer.Resolve<GpuSensorProvider>();
        _memoryProvider = IoCContainer.Resolve<MemorySensorProvider>();
        _storageProvider = IoCContainer.Resolve<StorageSensorProvider>();

        _allProviders.Add(_cpuProvider);
        _allProviders.Add(_gpuProvider);
        _allProviders.Add(_memoryProvider);
        _allProviders.Add(_storageProvider);

        _cpuProvider.SensorResetNeeded += OnSensorResetNeeded;
    }

    private void OnSensorResetNeeded()
    {
        Task.Run(ResetSensors);
    }

    #region Subscription

    public IDisposable Subscribe(TimeSpan interval, IEnumerable<SensorItem> items)
    {
        if (items is null)
            return NoOpDisposable;
        var scope = ComputeScopeFromSensorItems(items);
        if (scope == HardwareUpdateScope.None)
            return NoOpDisposable;
        return Subscribe(interval, scope);
    }

    public IDisposable Subscribe(TimeSpan interval, IEnumerable<OsdItem> items)
    {
        if (items is null)
            return NoOpDisposable;
        var scope = ComputeScopeFromOsdItems(items);
        if (scope == HardwareUpdateScope.None)
            return NoOpDisposable;
        return Subscribe(interval, scope);
    }

    public IDisposable Subscribe(TimeSpan interval, HardwareUpdateScope scope)
    {
        var key = new object();
        Start(key, interval, scope);
        return new LambdaDisposable(() => Stop(key));
    }

    private HardwareUpdateScope ComputeScopeFromSensorItems(IEnumerable<SensorItem> items)
    {
        var set = items as HashSet<SensorItem> ?? new HashSet<SensorItem>(items);
        var checkAvailability = _hardwareInitialized;
        return _allProviders
            .Where(p => (!checkAvailability || p.IsAvailable) && set.Overlaps(p.ProvidedSensorItems))
            .Select(p => p.Scope)
            .Aggregate(HardwareUpdateScope.None, (a, b) => a | b);
    }

    private HardwareUpdateScope ComputeScopeFromOsdItems(IEnumerable<OsdItem> items)
    {
        var set = items as HashSet<OsdItem> ?? new HashSet<OsdItem>(items);
        var checkAvailability = _hardwareInitialized;
        return _allProviders
            .Where(p => (!checkAvailability || p.IsAvailable) && set.Overlaps(p.ProvidedOsdItems))
            .Select(p => p.Scope)
            .Aggregate(HardwareUpdateScope.None, (a, b) => a | b);
    }

    #endregion

    #region Initialization

    public async Task<LibreHardwareMonitorInitialState> IsSupportedAsync()
    {
        LibreHardwareMonitorInitialState result = await InitializeAsync().ConfigureAwait(false);
        try
        {
            bool haveHardware;
            lock (_hardwareLock) { haveHardware = _hardware.Count != 0; }
            if (haveHardware && result is LibreHardwareMonitorInitialState.Initialized or LibreHardwareMonitorInitialState.Success) return result;
        }
        catch (Exception ex)
        {
            Log.Instance.Trace($"Sensor group check failed: {ex}");
            return result;
        }

        return LibreHardwareMonitorInitialState.Fail;
    }

    private void PopulateHardware(bool updateSensors, bool skipDgpu)
    {
        if (_computer is null)
        {
            return;
        }

        foreach (var h in _computer.Hardware)
        {
            try
            {
                if (h.HardwareType == HardwareType.GpuNvidia && skipDgpu)
                {
                    _dgpuHardwareSkipped = true;
                    _hardware.Add(h);
                    continue;
                }

                if (updateSensors)
                {
                    h.Update();
                }

                _hardware.Add(h);
            }
            catch { /* Ignore */ }
        }
    }

    private void GetHardware(bool skipDgpu)
    {
        lock (_hardwareLock)
        {
            if (_hardwareInitialized)
            {
                return;
            }

            if (PawnIOHelper.GetPawnIOState() != PawnIOState.Installed)
            {
                return;
            }

            try
            {
                _computer = new Computer
                {
                    IsCpuEnabled = true,
                    IsGpuEnabled = true,
                    IsMemoryEnabled = true,
                    IsMotherboardEnabled = false,
                    IsControllerEnabled = false,
                    IsNetworkEnabled = false,
                    IsStorageEnabled = true
                };

                _computer.Open();

                if (!skipDgpu)
                {
                    _computer.Accept(new UpdateVisitor());
                }

                PopulateHardware(updateSensors: skipDgpu, skipDgpu: skipDgpu);
                DiscoverHardware();

                // Only mark initialized after a fully successful init. Setting this in
                // `finally` meant a failed Open() permanently skipped all future init
                // attempts until app restart.
                _hardwareInitialized = true;
            }
            catch (Exception ex)
            {
                Log.Instance.Trace($"GetHardware failed: {ex}");
                _computer?.Close();
                _computer = null;
                _hardware.Clear();
                throw;
            }
        }
    }

    private async Task<bool> ShouldSkipDgpuUpdateOnInitAsync()
    {
        if (IsDgpuEjectInProgress())
            return true;

        var gpuState = await _gpuController.GetLastKnownStateAsync().ConfigureAwait(false);
        if (IsGpuInActive(gpuState))
            return true;

        if (gpuState == GPUState.Unknown)
        {
            try
            {
                if (await _hybridModeFeature.IsSupportedAsync().ConfigureAwait(false))
                {
                    var hybridState = await _hybridModeFeature.GetStateAsync().ConfigureAwait(false);
                    if (hybridState is HybridModeState.OnIGPUOnly or HybridModeState.UMA)
                        return true;
                }
            }
            catch { /* Ignore */ }
        }

        return false;
    }

    private void DiscoverHardware()
    {
        _cachedGpuName = default;

        foreach (var provider in _allProviders)
        {
            provider.Discover(_hardware);
        }

        LogGpuFallback();
    }

    private async Task<LibreHardwareMonitorInitialState> InitializeAsync()
    {
        if (_initialized) { InitialState = LibreHardwareMonitorInitialState.Initialized; return InitialState; }
        await _initSemaphore.WaitAsync().ConfigureAwait(false);
        try
        {
            if (_initialized) { InitialState = LibreHardwareMonitorInitialState.Initialized; return InitialState; }
            var skipDgpu = await ShouldSkipDgpuUpdateOnInitAsync().ConfigureAwait(false);
            await Task.Run(() => GetHardware(skipDgpu)).ConfigureAwait(false);
            _initialized = _hardware.Count != 0;
            InitialState = _initialized ? LibreHardwareMonitorInitialState.Success : LibreHardwareMonitorInitialState.Fail;
            return InitialState;
        }
        catch (DllNotFoundException ex) { HandleInitException("DLL Not Found", ex); InitialState = LibreHardwareMonitorInitialState.PawnIONotInstalled; return InitialState; }
        catch (Exception ex)
        {
            Log.Instance.ErrorReport("Hardware sensor initialization failed", ex);
            HandleInitException("Hardware initialization failed", ex);
            throw;
        }
        finally { _initSemaphore.Release(); }
    }

    private void HandleInitException(string reason, Exception ex)
    {
        // Initialization can fail transiently during driver/power transitions. Keep the
        // user's preference intact so a later retry can recover without manual re-arming.
        InitialState = LibreHardwareMonitorInitialState.Fail;
        Log.Instance.Trace($"Hardware sensor initialization failed. [reason={reason}]", ex);
    }

    #endregion

    #region Name Getters

    public Task<string> GetCpuNameAsync()
    {
        lock (_hardwareLock)
        {
            if (_isResetting || !IsLibreHardwareMonitorInitialized() || !_cpuProvider.IsAvailable)
                return Task.FromResult(UNKNOWN_NAME);

            if (!string.IsNullOrEmpty(_cachedCpuName))
                return Task.FromResult(_cachedCpuName);

            var cpu = _hardware.FirstOrDefault(h => h.HardwareType == HardwareType.Cpu);
            var name = cpu is not null ? StripName(cpu.Name) : UNKNOWN_NAME;

            if (name != UNKNOWN_NAME)
            {
                _cachedCpuName = name;
            }

            return Task.FromResult(name);
        }
    }

    private string? GetGpuName(IHardware? gpu)
    {
        if (gpu is null)
            return null;

        if (ReferenceEquals(gpu, _cachedGpuName.Hardware))
            return _cachedGpuName.Name;

        var name = StripName(gpu.Name);
        if (!string.IsNullOrEmpty(name) && name != UNKNOWN_NAME)
        {
            _cachedGpuName = (gpu, name);
        }

        return name;
    }

    #endregion

    #region GPU Selection

    private readonly record struct GpuSelection(IHardware? Hardware, bool IsIgpu, bool IsFallback);

    private GpuSelection ResolveGpuSelection(bool preferIgpu)
    {
        var iGpu = _gpuProvider.IgpuHardware;
        var dGpu = _gpuProvider.DgpuHardware;
        var dGpuAvailable = dGpu is not null && _isDgpuConnected;

        if (preferIgpu)
        {
            return iGpu is not null
                ? new GpuSelection(iGpu, IsIgpu: true, IsFallback: false)
                : new GpuSelection(dGpuAvailable ? dGpu : null, IsIgpu: false, IsFallback: true);
        }

        return dGpuAvailable
            ? new GpuSelection(dGpu, IsIgpu: false, IsFallback: false)
            : new GpuSelection(iGpu, IsIgpu: true, IsFallback: true);
    }

    private void LogGpuFallback()
    {
        var preferIgpu = _settings.Store.SelectedGpuIsIgpu;
        var selection = ResolveGpuSelection(preferIgpu);
        if (!selection.IsFallback)
        {
            return;
        }

        Log.Instance.Trace($"Selected GPU is unavailable — falling back. [selected={(preferIgpu ? "iGPU" : "dGPU")}, used={(selection.IsIgpu ? "iGPU" : "dGPU")}, hardware={selection.Hardware?.Name ?? "<null>"}]");
    }

    #endregion

    #region Hardware Refresh

    public void NeedRefreshHardware(string hardwareId)
    {
        if (!IsLibreHardwareMonitorInitialized() || _computer == null || hardwareId != HARDWARE_ID_NVIDIA_GPU) return;
        lock (_hardwareLock)
        {
            ResetSensors();

            try
            {
                NVAPI.Initialize();
            }
            catch { }
        }
    }

    #endregion

    #region Update

    private Task? _activeUpdateTask;
    private HardwareUpdateScope _activeUpdateScope;
    private readonly Lock _updateTaskLock = new();

    public async Task UpdateAsync(bool force = false, HardwareUpdateScope scope = HardwareUpdateScope.All)
    {
        if (_isResetting || !IsLibreHardwareMonitorInitialized() || scope == HardwareUpdateScope.None) return;

        var remainingScope = scope;
        while (remainingScope != HardwareUpdateScope.None)
        {
            var now = Environment.TickCount64;
            if (!force && remainingScope == scope && now - _lastUpdateTick < MIN_UPDATE_INTERVAL_MS) return;

            Task updateTask;
            HardwareUpdateScope inFlightScope;
            lock (_updateTaskLock)
            {
                if (_activeUpdateTask == null)
                {
                    _activeUpdateScope = remainingScope;
                    _activeUpdateTask = Task.Run(() => PerformUpdateInternal(remainingScope));
                }
                updateTask = _activeUpdateTask;
                inFlightScope = _activeUpdateScope;
            }

            await updateTask.ConfigureAwait(false);
            remainingScope &= ~inFlightScope;
            force = true;
        }
    }

    private async Task PerformUpdateInternal(HardwareUpdateScope scope)
    {
        try
        {
            var now = Environment.TickCount64;
            _lastUpdateTick = now;

            if (scope == HardwareUpdateScope.None)
                return;

            var gpuState = await _gpuController.GetLastKnownStateAsync().ConfigureAwait(false);
            var dgpuEjectInProgress = IsDgpuEjectInProgress();
            bool gpuInactive = IsGpuInActive(gpuState) || dgpuEjectInProgress;

            await Task.Run(() =>
            {
                lock (_hardwareLock)
                {
                    if (_isResetting || _computer == null || !_hardwareInitialized) return;
                    try
                    {
                        foreach (var h in _hardware)
                        {
                            if (h == null) continue;
                            if (!ShouldUpdateHardware(h, scope, gpuInactive)) continue;
                            try
                            {
                                h.Update();
                            }
                            catch (Exception ex)
                            {
                                Log.Instance.Trace($"Failed to update hardware {h.Name}: {ex.Message}. It will be retried on the next update.", ex);
                            }
                        }

                        if (!gpuInactive && _dgpuHardwareSkipped)
                        {
                            DiscoverHardware();
                            _dgpuHardwareSkipped = false;
                        }

                        var settings = _settings.Store;
                        if (_cpuProvider.IsAvailable && Includes(scope, HardwareUpdateScope.Cpu))
                        {
                            _cpuProvider.Read(settings);
                        }

                        string? gpuName = null;
                        IReadOnlyDictionary<SensorItem, float> gpuValues = new Dictionary<SensorItem, float>();

                        if (_gpuProvider.IsAvailable && Includes(scope, HardwareUpdateScope.Gpu))
                        {
                            var selection = ResolveGpuSelection(settings.SelectedGpuIsIgpu);
                            gpuName = GetGpuName(selection.Hardware);

                            if (selection.Hardware is null)
                            {
                                gpuValues = GpuSensorProvider.ReadInactive();
                            }
                            else if (selection.IsIgpu)
                            {
                                gpuValues = _gpuProvider.ReadIgpu();
                            }
                            else if (gpuInactive)
                            {
                                gpuValues = GpuSensorProvider.ReadInactive();
                            }
                            else
                            {
                                gpuValues = _gpuProvider.ReadDgpu();
                            }
                        }

                        if (_memoryProvider.IsAvailable && Includes(scope, HardwareUpdateScope.Memory))
                            _memoryProvider.Read();

                        if (Includes(scope, HardwareUpdateScope.Storage))
                            _storageProvider.Read();

                        var snap = new HardwareSensorSnapshot { GpuName = gpuName };
                        snap = snap.WithValues(_cpuProvider.Values);
                        snap = snap.WithValues(gpuValues);
                        snap = snap.WithValues(_memoryProvider.Values);
                        snap = snap.WithValues(_storageProvider.Values);
                        Snapshot = snap;
                    }
                    catch (Exception ex)
                    {
                        Log.Instance.Trace($"Sensor update failed.", ex);
                        if (ex is IndexOutOfRangeException) Task.Run(ResetSensors);
                        return;
                    }
                }
                SensorsUpdated?.Invoke(Snapshot);
            }).ConfigureAwait(false);
        }
        finally
        {
            lock (_updateTaskLock)
            {
                _activeUpdateTask = null;
                _activeUpdateScope = HardwareUpdateScope.None;
            }
        }
    }

    private void ResetSensors()
    {
        _isResetting = true;
        try
        {
            lock (_hardwareLock)
            {
                _computer?.Close(); _hardware.Clear();

                try
                {
                    _computer?.Open();
                    _computer?.Reset();
                }
                catch (Exception ex)
                {
                    // If reopen/reset fails the hardware list is now empty but
                    // _hardwareInitialized is still true, which would permanently
                    // prevent recovery. Tear down and flip the flag so the next
                    // GetHardware() call retries from scratch.
                    Log.Instance.Trace($"ResetHardware failed during Open/Reset: {ex}");
                    _computer = null;
                    _hardwareInitialized = false;
                    _initialized = false;
                    InitialState = LibreHardwareMonitorInitialState.Fail;
                    return;
                }

                if (_computer == null)
                {
                    return;
                }

                var skipDgpu = IsDgpuEjectInProgress() || IsGpuInActive(_gpuController.LastKnownState);
                if (!skipDgpu)
                {
                    _computer.Accept(new UpdateVisitor());
                }

                PopulateHardware(updateSensors: skipDgpu, skipDgpu: skipDgpu);
                DiscoverHardware();
            }
        }
        finally { _isResetting = false; }
    }

    #endregion

    #region Name Helpers

    private static string StripName(string name)
    {
        if (string.IsNullOrEmpty(name)) return UNKNOWN_NAME;
        var cleaned = name.Trim();
        if (cleaned.Contains("AMD", StringComparison.OrdinalIgnoreCase)) cleaned = Regex.Replace(cleaned, REGEX_STRIP_AMD, "", RegexOptions.IgnoreCase);
        else if (cleaned.Contains("Intel", StringComparison.OrdinalIgnoreCase)) cleaned = Regex.Replace(cleaned, REGEX_STRIP_INTEL, "", RegexOptions.IgnoreCase);
        else if (cleaned.Contains("Nvidia", StringComparison.OrdinalIgnoreCase) || cleaned.Contains("GeForce", StringComparison.OrdinalIgnoreCase))
        {
            var m = Regex.Match(cleaned, REGEX_STRIP_NVIDIA);
            if (m.Success) cleaned = m.Groups[1].Value;
        }
        return Regex.Replace(cleaned, REGEX_CLEAN_SPACES, " ").Trim();
    }

    #endregion

    #region Helpers

    public bool IsGpuInActive(GPUState state) => state is GPUState.Inactive or GPUState.PoweredOff or GPUState.NvidiaGpuNotFound;
    public bool IsLibreHardwareMonitorInitialized() => InitialState is LibreHardwareMonitorInitialState.Initialized or LibreHardwareMonitorInitialState.Success;

    #endregion

    #region Producer Loop

    public void Start(object subscriber, TimeSpan interval) => Start(subscriber, interval, HardwareUpdateScope.All);

    public void Start(object subscriber, TimeSpan interval, HardwareUpdateScope scope)
    {
        lock (_subscribers)
        {
            _subscribers[subscriber] = new SensorSubscription(interval, scope);
        }
        UpdateProducerLoop();
    }

    public void Stop(object subscriber)
    {
        lock (_subscribers)
        {
            if (!_subscribers.Remove(subscriber))
                return;
        }
        UpdateProducerLoop();
    }

    private void UpdateProducerLoop()
    {
        lock (_producerSync)
        {
            int subscriberCount;
            lock (_subscribers)
                subscriberCount = _subscribers.Count;

            if (subscriberCount == 0)
            {
                StopProducerLoop();
                return;
            }

            StopProducerLoop();

            _producerCts = new CancellationTokenSource();
            var token = _producerCts.Token;
            _producerTask = Task.Run(() => ProducerLoop(token), token);
        }
    }

    private void StopProducerLoop()
    {
        var cts = _producerCts;
        var task = _producerTask;
        _producerCts = null;
        _producerTask = null;

        try { cts?.Cancel(); } catch (ObjectDisposedException) { }
        if (task is not null)
        {
            _ = ObserveProducerTaskAsync(task, cts);
        }
        else
        {
            cts?.Dispose();
        }
    }

    private static async Task ObserveProducerTaskAsync(Task task, CancellationTokenSource? cts)
    {
        try
        {
            await task.ConfigureAwait(false);
        }
        catch (OperationCanceledException) { }
        catch (Exception ex)
        {
            Log.Instance.Trace($"Sensor producer loop failed during shutdown.", ex);
        }
        finally
        {
            cts?.Dispose();
        }
    }

    private async Task ProducerLoop(CancellationToken token)
    {
        while (!token.IsCancellationRequested)
        {
            TimeSpan minInterval;
            HardwareUpdateScope scope;
            lock (_subscribers)
            {
                if (_subscribers.Count == 0) return;
                minInterval = _subscribers.Values.Min(s => s.Interval);
                scope = _subscribers.Values.Aggregate(HardwareUpdateScope.None, (current, s) => current | s.Scope);
            }

            try
            {
                if (!IsLibreHardwareMonitorInitialized())
                {
                    var state = await IsSupportedAsync().ConfigureAwait(false);
                    if (state is not (LibreHardwareMonitorInitialState.Initialized or LibreHardwareMonitorInitialState.Success))
                    {
                        await Task.Delay(TimeSpan.FromSeconds(5), token).ConfigureAwait(false);
                        continue;
                    }
                }

                await UpdateAsync(true, scope).ConfigureAwait(false);

                await Task.Delay(minInterval, token).ConfigureAwait(false);
            }
            catch (OperationCanceledException)
            {
                break;
            }
            catch (Exception ex)
            {
                Log.Instance.Trace($"ProducerLoop error: {ex}");
                await Task.Delay(1000, token).ConfigureAwait(false);
            }
        }
    }

    #endregion

    #region Static Helpers

    private static bool ShouldUpdateHardware(IHardware hardware, HardwareUpdateScope scope, bool gpuInactive)
    {
        if (gpuInactive && hardware.HardwareType == HardwareType.GpuNvidia)
            return false;

        return hardware.HardwareType switch
        {
            HardwareType.Cpu => Includes(scope, HardwareUpdateScope.Cpu),
            HardwareType.GpuAmd or HardwareType.GpuIntel or HardwareType.GpuNvidia => Includes(scope, HardwareUpdateScope.Gpu),
            HardwareType.Memory => Includes(scope, HardwareUpdateScope.Memory),
            HardwareType.Storage => Includes(scope, HardwareUpdateScope.Storage),
            _ => false
        };
    }

    private static bool Includes(HardwareUpdateScope scope, HardwareUpdateScope flag) => (scope & flag) != 0;

    #endregion

    public void Dispose()
    {
        lock (_producerSync)
            StopProducerLoop();
        _cpuProvider.SensorResetNeeded -= OnSensorResetNeeded;
        lock (_hardwareLock) { _computer?.Close(); _computer = null; _hardwareInitialized = false; _initialized = false; InitialState = LibreHardwareMonitorInitialState.Fail; }
        _initSemaphore.Dispose();
        GC.SuppressFinalize(this);
    }
}
