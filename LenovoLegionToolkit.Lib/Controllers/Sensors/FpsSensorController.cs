using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.Linq;
using System.Runtime.InteropServices;
using System.Threading;
using System.Threading.Tasks;
using LenovoLegionToolkit.Lib.Utils;
using PresentMonFps;

namespace LenovoLegionToolkit.Lib.Controllers.Sensors
{
    public class FpsSensorController : IDisposable
    {
        [DllImport("user32.dll")]
        private static extern IntPtr GetForegroundWindow();

        [DllImport("user32.dll")]
        private static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);

        public class FpsData
        {
            public string Fps { get; set; } = "-1";
            public string LowFps { get; set; } = "-1";
            public string FrameTime { get; set; } = "-1";
            public override string ToString() => $"FPS: {Fps}, Low: {LowFps}, Time: {FrameTime}ms";
        }

        public List<string> Blacklist = new List<string>();

        private FpsData _currentFpsData = new FpsData();
        private CancellationTokenSource? _cancellationTokenSource;
        private int? _currentMonitoredProcessId;
        private readonly Lock _lockObject = new Lock();
        private bool _isRunning = false;
        private CancellationTokenSource? _currentProcessTokenSource;

        public event EventHandler<FpsData>? FpsDataUpdated;

        public void InitializeBlacklist()
        {
            var systemProcesses = new[]
            {
                "explorer", "taskmgr", "ApplicationFrameHost", "System",
                "svchost", "csrss", "wininit", "services", "lsass",
                "winlogon", "smss", "spoolsv", "SearchIndexer", "SearchUI",
                "RuntimeBroker", "dwm", "ctfmon", "audiodg", "fontdrvhost",
                "taskhost", "conhost", "sihost", "StartMenuExperienceHost",
                "ShellExperienceHost", "Lenovo Legion Toolkit"
            };

            foreach (var process in systemProcesses)
            {
                if (!Blacklist.Contains(process))
                {
                    Blacklist.Add(process);
                }
            }
        }

        public Task StartMonitoringAsync()
        {
            CancellationToken token;
            lock (_lockObject)
            {
                if (_isRunning) return Task.CompletedTask;

                _isRunning = true;
                _cancellationTokenSource?.Dispose();
                _cancellationTokenSource = new CancellationTokenSource();
                // Capture the token: re-reading the field would let a stale loop adopt a newer session's token.
                token = _cancellationTokenSource.Token;
            }

            _ = Task.Run(async () =>
            {
                int? lastProcessId = null;

                while (!token.IsCancellationRequested)
                {
                    try
                    {
                        var currentProcess = GetForegroundProcessInfo();

                        if (currentProcess is { } info && info.Id != lastProcessId)
                        {
                            StopProcessMonitoring();

                            if (!token.IsCancellationRequested)
                            {
                                await StartProcessMonitoringAsync(info.Id, info.Name, token).ConfigureAwait(false);
                                lastProcessId = info.Id;
                            }
                        }
                        else if (currentProcess is null && _currentMonitoredProcessId is not null)
                        {
                            StopProcessMonitoring();
                            lastProcessId = null;
                        }

                        await Task.Delay(1000, token).ConfigureAwait(false);
                    }
                    catch (OperationCanceledException)
                    {
                        break;
                    }
                    catch (Exception ex)
                    {
                        Log.Instance.Trace($"Monitoring loop error: {ex.Message}");

                        try { await Task.Delay(1000, token).ConfigureAwait(false); }
                        catch (OperationCanceledException) { break; }
                    }
                }
            }, token);

            return Task.CompletedTask;
        }

        public void StopMonitoring()
        {
            CancellationTokenSource? sessionCts;
            lock (_lockObject)
            {
                _isRunning = false;
                sessionCts = _cancellationTokenSource;
                _cancellationTokenSource = null;
            }

            if (sessionCts is not null)
            {
                try { sessionCts.Cancel(); } catch (ObjectDisposedException) { }
                sessionCts.Dispose();
            }

            StopProcessMonitoring();
        }

        public FpsData GetCurrentFpsData()
        {
            lock (_lockObject)
            {
                return new FpsData
                {
                    Fps = _currentFpsData.Fps,
                    LowFps = _currentFpsData.LowFps,
                    FrameTime = _currentFpsData.FrameTime
                };
            }
        }

        private (int Id, string Name)? GetForegroundProcessInfo()
        {
            try
            {
                var hwnd = GetForegroundWindow();
                if (hwnd == IntPtr.Zero)
                    return null;

                GetWindowThreadProcessId(hwnd, out var processId);
                switch (processId)
                {
                    case 0:
                    case 4:
                        return null;
                }

                using var process = Process.GetProcessById((int)processId);
                var name = process.ProcessName;

                if (string.IsNullOrEmpty(name) || process.HasExited)
                    return null;

                return IsProcessBlacklisted(name) ? null : ((int)processId, name);
            }
            catch (ArgumentException) { return null; }
            catch (InvalidOperationException) { return null; }
            catch (Win32Exception) { return null; }
        }

        private Task StartProcessMonitoringAsync(int processId, string processName, CancellationToken sessionToken)
        {
            CancellationTokenSource? linkedTokenSource = null;
            try
            {
                CancellationToken processToken;
                lock (_lockObject)
                {
                    if (!_isRunning || sessionToken.IsCancellationRequested)
                        return Task.CompletedTask;

                    _currentProcessTokenSource?.Dispose();
                    _currentProcessTokenSource = new CancellationTokenSource();
                    _currentMonitoredProcessId = processId;
                    processToken = _currentProcessTokenSource.Token;
                }

                var request = new FpsRequest((uint)processId);
                linkedTokenSource = CancellationTokenSource.CreateLinkedTokenSource(processToken, sessionToken);
                var capturedLinked = linkedTokenSource;
                linkedTokenSource = null;

                var monitoringTask = Task.Run(async () =>
                {
                    try
                    {
                        await FpsInspector.StartForeverAsync(request, OnFpsDataReceived, capturedLinked.Token).ConfigureAwait(true);
                    }
                    finally
                    {
                        capturedLinked.Dispose();
                    }
                }, CancellationToken.None);

                monitoringTask.ContinueWith(t =>
                {
                    if (t.IsCanceled || !t.IsFaulted)
                    {
                        return;
                    }

                    var ex = t.Exception?.Flatten().InnerException ?? t.Exception;

                    Log.Instance.Trace($"Monitoring failed for {processName}", ex!);

                    lock (_lockObject)
                    {
                        if (_currentMonitoredProcessId == processId)
                        {
                            _currentMonitoredProcessId = null;
                        }
                    }
                }, TaskContinuationOptions.ExecuteSynchronously);
            }
            catch (Exception ex)
            {
                linkedTokenSource?.Dispose();
                Log.Instance.Trace($"Failed to start monitoring for {processName}", ex);

                lock (_lockObject)
                {
                    if (_currentMonitoredProcessId == processId)
                    {
                        _currentMonitoredProcessId = null;
                    }
                }
            }

            return Task.CompletedTask;
        }

        private void StopProcessMonitoring()
        {
            try
            {
                CancellationTokenSource? processCts;
                lock (_lockObject)
                {
                    processCts = _currentProcessTokenSource;
                    _currentProcessTokenSource = null;

                    if (_currentMonitoredProcessId is not null)
                    {
                        _currentMonitoredProcessId = null;
                        _currentFpsData = new FpsData();
                    }
                }

                if (processCts is not null)
                {
                    try { processCts.Cancel(); } catch (ObjectDisposedException) { }
                    processCts.Dispose();
                }

                FpsDataUpdated?.Invoke(this, GetCurrentFpsData());
            }
            catch (Exception ex)
            {
                Log.Instance.Trace($"Error stopping process monitoring", ex);
            }
        }

        private void OnFpsDataReceived(FpsResult result)
        {
            var fpsData = new FpsData
            {
                Fps = $"{result.Fps:0}",
                LowFps = $"{result.OnePercentLowFps:0}",
                FrameTime = $"{result.FrameTime:0.0}"
            };

            lock (_lockObject)
            {
                _currentFpsData = fpsData;
            }

            FpsDataUpdated?.Invoke(this, fpsData);
        }

        private bool IsProcessBlacklisted(string processName)
        {
            return Blacklist?.Any(x => string.Equals(processName, x, StringComparison.OrdinalIgnoreCase)) == true;
        }

        public void Dispose()
        {
            StopMonitoring();
            GC.SuppressFinalize(this);
        }
    }
}