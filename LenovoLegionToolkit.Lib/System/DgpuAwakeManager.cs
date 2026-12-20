using System;
using System.Threading;
using System.Threading.Tasks;
using Windows.Win32;
using Windows.Win32.Graphics.Dxgi;
using Windows.Win32.Graphics.Direct3D11;
using Windows.Win32.System.Power;
using Windows.Win32.UI.WindowsAndMessaging;
using System.Runtime.InteropServices;
using LenovoLegionToolkit.Lib.Features.Hybrid;
using LenovoLegionToolkit.Lib.Listeners;
using LenovoLegionToolkit.Lib.Settings;
using LenovoLegionToolkit.Lib.Utils;

namespace LenovoLegionToolkit.Lib.System;

public sealed class DgpuAwakeManager : IAsyncDisposable, IDisposable
{
    private const uint NVIDIA_VENDOR_ID = 0x10DE;

    private readonly ApplicationSettings _settings;
    private readonly PowerStateListener _powerStateListener;
    private readonly SemaphoreSlim _lock = new(1, 1);

    private ID3D11Device? _d3dDevice;
    private ID3D11DeviceContext? _d3dContext;
    private int _disposed;
    private bool _isDisposed => Volatile.Read(ref _disposed) != 0;
    private bool _isActive;
    private int _isPulsing;
    private CancellationTokenSource? _pulseCts;
    private Task? _initializationTask;
    private Task? _pulseTask;
    private long _adapterEventVersion;
    private static readonly TimeSpan AdapterChangeDebounce = TimeSpan.FromMilliseconds(500);

    public void CancelPulse()
    {
        try
        {
            _pulseCts?.Cancel();
        }
        catch { }
    }

    public DgpuAwakeManager(ApplicationSettings settings, PowerStateListener powerStateListener)
    {
        _settings = settings;
        _powerStateListener = powerStateListener;

        _powerStateListener.Changed += PowerStateListener_Changed;

        _initializationTask = Task.Run(async () =>
        {
            try
            {
                await UpdateStateAsync().ConfigureAwait(false);
            }
            catch (Exception ex)
            {
                Log.Instance.Trace($"Failed to initialize dGPU awake manager state.", ex);
            }
        });
    }

    private async void PowerStateListener_Changed(object? sender, PowerStateListener.ChangedEventArgs e)
    {
        // async void event handler: any unhandled exception propagates to the
        // SynchronizationContext and can crash the process. Wrap defensively.
        try
        {
            if (_isDisposed)
                return;

            if (e.PowerStateEvent == PowerStateEvent.Suspend)
            {
                Log.Instance.Trace($"System suspending: tearing down dGPU awake manager.");
                CancelPulse();
                await StopInternalAsync().ConfigureAwait(false);
            }
            else if (e.PowerStateEvent == PowerStateEvent.Resume)
            {
                Log.Instance.Trace($"System resumed: restoring dGPU awake manager.");
                await UpdateStateAsync().ConfigureAwait(false);
            }
            else if (e.PowerAdapterStateChanged)
            {
                // Trailing-edge debounce so rapid AC spikes settle while the latest state is never dropped.
                var version = Interlocked.Increment(ref _adapterEventVersion);
                await Task.Delay(AdapterChangeDebounce).ConfigureAwait(false);
                if (_isDisposed || version != Volatile.Read(ref _adapterEventVersion))
                {
                    Log.Instance.Trace($"Power adapter state change superseded by newer event.");
                    return;
                }

                Log.Instance.Trace($"Power adapter state changed: updating dGPU awake manager.");
                var acStatus = await Power.IsPowerAdapterConnectedAsync().ConfigureAwait(false);
                if (acStatus != PowerAdapterStatus.Connected)
                {
                    CancelPulse();
                }
                await UpdateStateAsync().ConfigureAwait(false);
            }
        }
        catch (Exception ex)
        {
            // Most likely an ObjectDisposedException if the manager is being torn down
            // concurrently (race between this handler and DisposeAsync/Dispose). Log and
            // swallow: the suspend/resume/AC event is transient and will be re-evaluated
            // on the next state change or on the next UpdateStateAsync call.
            Log.Instance.Trace($"dGPU awake manager power-state handler failed.", ex);
        }
    }

    public static bool ShouldKeepAwake(bool keepDgpuAwakeSetting, HybridModeState hybridState, PowerAdapterStatus acStatus)
    {
        if (!keepDgpuAwakeSetting)
            return false;

        if (hybridState is HybridModeState.OnIGPUOnly or HybridModeState.UMA)
            return false;

        if (hybridState == HybridModeState.OnAuto && acStatus != PowerAdapterStatus.Connected)
            return false;

        return true;
    }

    public async Task UpdateStateAsync()
    {
        if (_isDisposed) return;

        var keepAwake = _settings.Store.KeepDgpuAwake;

        if (keepAwake)
        {
            var hybridModeFeature = IoCContainer.Resolve<HybridModeFeature>();
            var state = await hybridModeFeature.GetStateAsync().ConfigureAwait(false);
            var acStatus = state == HybridModeState.OnAuto
                ? await Power.IsPowerAdapterConnectedAsync().ConfigureAwait(false)
                : PowerAdapterStatus.Connected;

            keepAwake = ShouldKeepAwake(keepAwake, state, acStatus);
        }

        if (keepAwake)
        {
            await StartInternalAsync().ConfigureAwait(false);
        }
        else
        {
            await StopInternalAsync().ConfigureAwait(false);
        }
    }

    public async Task PulseDgpuAsync(TimeSpan duration)
    {
        if (_isDisposed) return;
        if (_isActive) return;
        if (Interlocked.CompareExchange(ref _isPulsing, 1, 0) != 0) return;

        var cts = new CancellationTokenSource();
        _pulseCts = cts;

        if (_isDisposed)
        {
            _pulseCts = null;
            cts.Dispose();
            Interlocked.Exchange(ref _isPulsing, 0);
            return;
        }

        try
        {
            var pulseTask = Task.Run(async () =>
            {
                Log.Instance.Trace($"Pulsing dGPU awake for {duration.TotalSeconds}s...");
                ID3D11Device? device = null;
                ID3D11DeviceContext? context = null;
                try
                {
                    if (cts.IsCancellationRequested) return;

                    PInvoke.CreateDXGIFactory2(0, typeof(IDXGIFactory6).GUID, out object factoryObj);
                    if (factoryObj is not IDXGIFactory6 factory)
                    {
                        Log.Instance.Trace($"Failed to create IDXGIFactory6.");
                        return;
                    }

                    IDXGIAdapter1? dgpuAdapter = FindNvidiaAdapter(factory);
                    if (dgpuAdapter is null)
                    {
                        Marshal.ReleaseComObject(factory);
                        return;
                    }

                    try
                    {
                        unsafe
                        {
                            var result = PInvoke.D3D11CreateDevice(
                                dgpuAdapter,
                                Windows.Win32.Graphics.Direct3D.D3D_DRIVER_TYPE.D3D_DRIVER_TYPE_UNKNOWN,
                                Windows.Win32.Foundation.HMODULE.Null,
                                Windows.Win32.Graphics.Direct3D11.D3D11_CREATE_DEVICE_FLAG.D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                                null,
                                0,
                                7u,
                                out device,
                                null,
                                out context);
                            if (result.Failed)
                            {
                                Log.Instance.Trace($"Failed to create D3D11 device for dGPU pulse. [hresult={result}]");
                                return;
                            }
                        }
                    }
                    finally
                    {
                        Marshal.ReleaseComObject(dgpuAdapter);
                        Marshal.ReleaseComObject(factory);
                    }

                    await Task.Delay(duration, cts.Token).ConfigureAwait(false);
                }
                catch (OperationCanceledException)
                {
                    Log.Instance.Trace($"dGPU pulse awake cancelled.");
                }
                catch (Exception ex)
                {
                    Log.Instance.Trace($"Failed during dGPU pulse awake.", ex);
                }
                finally
                {
                    if (context != null)
                    {
                        Marshal.ReleaseComObject(context);
                    }
                    if (device != null)
                    {
                        Marshal.ReleaseComObject(device);
                    }
                    Log.Instance.Trace($"dGPU pulse awake completed.");
                }
            }, cts.Token);
            _pulseTask = pulseTask;
            await pulseTask.ConfigureAwait(false);
        }
        catch (OperationCanceledException) { }
        finally
        {
            _pulseCts = null;
            cts.Dispose();
            Interlocked.Exchange(ref _isPulsing, 0);
        }
    }

    private bool IsDeviceUsable()
    {
        if (_d3dDevice is null)
            return false;

        try
        {
            _d3dDevice.GetDeviceRemovedReason();
            return true;
        }
        catch
        {
            return false;
        }
    }

    private async Task StartInternalAsync()
    {
        CancelPulse();
        await _lock.WaitAsync().ConfigureAwait(false);
        try
        {
            // Re-check after acquiring the lock: UpdateStateAsync's initial _isDisposed
            // check is subject to a TOCTOU race with DisposeAsync/Dispose, which could
            // dispose the lock (and dGPU state) between the check and this point.
            if (_isDisposed) return;
            if (_isActive && IsDeviceUsable()) return;

            DisposeD3D11Device();

            Log.Instance.Trace($"Attempting to keep dGPU awake...");
            CreateD3D11Device();
            _isActive = true;
            Log.Instance.Trace($"dGPU awake manager started.");

            if (Controllers.GPUController.IsPStateSelectionActive(_settings.Store.LockedPStateId))
            {
                _ = IoCContainer.Resolve<Controllers.GPUController>().ApplyPStateAsync(_settings.Store.LockedPStateId);
            }
        }
        catch (Exception ex)
        {
            Log.Instance.Trace($"Failed to initialize D3D11 dummy device for dGPU awake: {ex.Message}");
            DisposeD3D11Device();
            _isActive = false;
        }
        finally
        {
            _lock.Release();
        }
    }

    private async Task StopInternalAsync()
    {
        await _lock.WaitAsync().ConfigureAwait(false);
        try
        {
            // Re-check activity after acquiring the lock. Disposal sets _isDisposed
            // before calling this method, so that flag must not suppress cleanup.
            if (!_isActive) return;

            DisposeD3D11Device();
            _isActive = false;
            Log.Instance.Trace($"dGPU awake manager stopped.");
        }
        finally
        {
            _lock.Release();
        }
    }

    private static IDXGIAdapter1? FindNvidiaAdapter(IDXGIFactory6 factory)
    {
        for (uint i = 0; ; i++)
        {
            if (factory.EnumAdapters1(i, out var adapter).Failed)
                return null;

            if (adapter.GetDesc1().VendorId == NVIDIA_VENDOR_ID)
                return adapter;

            Marshal.ReleaseComObject(adapter);
        }
    }

    private unsafe void CreateD3D11Device()
    {
        PInvoke.CreateDXGIFactory2(0, typeof(IDXGIFactory6).GUID, out object factoryObj);
        if (factoryObj is not IDXGIFactory6 factory)
        {
            Log.Instance.Trace($"Failed to create IDXGIFactory6.");
            throw new Exception("Failed to create IDXGIFactory6.");
        }

        IDXGIAdapter1? dgpuAdapter = FindNvidiaAdapter(factory);
        if (dgpuAdapter is null)
        {
            Marshal.ReleaseComObject(factory);
            Log.Instance.Trace($"Failed to find NVIDIA adapter.");
            throw new Exception("No suitable hardware adapter found.");
        }

        try
        {
            var result = PInvoke.D3D11CreateDevice(
                dgpuAdapter, 
                Windows.Win32.Graphics.Direct3D.D3D_DRIVER_TYPE.D3D_DRIVER_TYPE_UNKNOWN,
                Windows.Win32.Foundation.HMODULE.Null,
                Windows.Win32.Graphics.Direct3D11.D3D11_CREATE_DEVICE_FLAG.D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                null, 
                0,    
                7u,   
                out _d3dDevice,
                null,
                out _d3dContext);
            if (result.Failed)
                throw new COMException($"Failed to create D3D11 device for dGPU awake. [hresult={result}]");
        }
        finally
        {
            Marshal.ReleaseComObject(dgpuAdapter);
            Marshal.ReleaseComObject(factory);
        }
    }

    private void DisposeD3D11Device()
    {
        if (_d3dContext != null)
        {
            Marshal.ReleaseComObject(_d3dContext);
            _d3dContext = null;
        }

        if (_d3dDevice != null)
        {
            Marshal.ReleaseComObject(_d3dDevice);
            _d3dDevice = null;
        }
    }

    public async ValueTask DisposeAsync()
    {
        if (Interlocked.Exchange(ref _disposed, 1) != 0) return;

        CancelPulse();
        _powerStateListener.Changed -= PowerStateListener_Changed;

        await ObserveTaskAsync(_initializationTask).ConfigureAwait(false);
        await ObserveTaskAsync(_pulseTask).ConfigureAwait(false);

        await StopInternalAsync().ConfigureAwait(false);
        _lock.Dispose();
    }

    public void Dispose()
    {
        if (Interlocked.Exchange(ref _disposed, 1) != 0) return;

        CancelPulse();
        _powerStateListener.Changed -= PowerStateListener_Changed;

        ObserveTaskAsync(_initializationTask).GetAwaiter().GetResult();
        ObserveTaskAsync(_pulseTask).GetAwaiter().GetResult();
        StopInternalAsync().GetAwaiter().GetResult();
        _lock.Dispose();
    }

    private static async Task ObserveTaskAsync(Task? task)
    {
        if (task is null) return;
        try { await task.ConfigureAwait(false); }
        catch (OperationCanceledException) { }
        catch (Exception ex) { Log.Instance.Trace($"dGPU awake lifecycle task failed.", ex); }
    }
}
