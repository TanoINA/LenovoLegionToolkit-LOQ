using System.Diagnostics;
using System.IO.Pipes;
using System.Security.AccessControl;
using System.Security.Principal;
using LenovoLegionToolkit.CLI.Lib;
using LenovoLegionToolkit.Lib;
using LenovoLegionToolkit.Lib.Controllers;
using LenovoLegionToolkit.Lib.Controllers.GodMode;
using LenovoLegionToolkit.Lib.Controllers.Sensors;
using LenovoLegionToolkit.Lib.Listeners;
using LenovoLegionToolkit.Lib.PackageDownloader;
using LenovoLegionToolkit.Lib.Settings;
using LenovoLegionToolkit.Lib.System;

namespace LenovoLegionToolkit.Tests;

[TestClass]
public class AuditHardeningTests
{
    [TestMethod]
    public async Task IpcPipeSecurity_AppliesMediumIntegrityLabelAndAllowsSameUserRoundTrip()
    {
        using var identity = WindowsIdentity.GetCurrent();
        Assert.IsNotNull(identity.User);

        var pipeName = $"LLT-Test-Pipe-{Guid.NewGuid():N}";
        await using var server = IpcPipeSecurity.CreateServerStream(pipeName, identity.User);

        var kernelSddl = IpcPipeSecurity.ReadKernelSddl(server.SafePipeHandle);
        StringAssert.Contains(kernelSddl, identity.User.Value);
        StringAssert.Contains(kernelSddl, IpcPipeSecurity.MediumIntegrityLabelSddl);
        Assert.IsFalse(kernelSddl.Contains("WD", StringComparison.Ordinal), "Pipe DACL must not grant access to Everyone (WD).");
        Assert.IsFalse(kernelSddl.Contains("BU", StringComparison.Ordinal), "Pipe DACL must not grant access to Builtin Users (BU).");

        using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        var acceptTask = server.WaitForConnectionAsync(cts.Token);

        await using var client = new NamedPipeClientStream(".", pipeName, PipeDirection.InOut, PipeOptions.Asynchronous);
        await client.ConnectAsync(cts.Token);
        await acceptTask;

        Assert.IsTrue(server.IsConnected);
        Assert.IsTrue(client.IsConnected);
    }

    [TestMethod]
    [DataRow(false, HybridModeState.On, PowerAdapterStatus.Connected, false)]
    [DataRow(true, HybridModeState.OnIGPUOnly, PowerAdapterStatus.Connected, false)]
    [DataRow(true, HybridModeState.UMA, PowerAdapterStatus.Connected, false)]
    [DataRow(true, HybridModeState.OnAuto, PowerAdapterStatus.Disconnected, false)]
    [DataRow(true, HybridModeState.OnAuto, PowerAdapterStatus.Connected, true)]
    [DataRow(true, HybridModeState.On, PowerAdapterStatus.Disconnected, true)]
    [DataRow(true, HybridModeState.Off, PowerAdapterStatus.Disconnected, true)]
    public void DgpuAwakeManager_ShouldKeepAwake_EnforcesHybridAndPowerPolicy(
        bool settingEnabled,
        HybridModeState hybridState,
        PowerAdapterStatus acStatus,
        bool expected)
    {
        Assert.AreEqual(expected, DgpuAwakeManager.ShouldKeepAwake(settingEnabled, hybridState, acStatus));
    }

    [TestMethod]
    public async Task DgpuAwakeManager_DisposeAsyncIsIdempotentAndBlocksPostDisposePulse()
    {
        var settings = new ApplicationSettings();
        settings.Store.KeepDgpuAwake = false;
        using var listener = new PowerStateListener(null!, null!, null!, null!);

        var manager = new DgpuAwakeManager(settings, listener);
        await manager.DisposeAsync();
        await manager.DisposeAsync();

        manager.CancelPulse();
        await manager.PulseDgpuAsync(TimeSpan.FromSeconds(1));
    }

    [TestMethod]
    public async Task FpsSensorController_RapidStartStopDispose_DoesNotThrow()
    {
        using var controller = new FpsSensorController();
        controller.InitializeBlacklist();

        for (var i = 0; i < 10; i++)
        {
            await controller.StartMonitoringAsync();
            controller.StopMonitoring();
        }

        controller.Dispose();
        controller.StopMonitoring();
    }

    [TestMethod]
    public async Task GPUController_StopAndDispose_AreIdempotent()
    {
        var controller = new GPUController();

        await controller.StopAsync();
        controller.Dispose();
        controller.Dispose();

        Assert.IsFalse(controller.IsStarted);
    }

    [TestMethod]
    public void GodModeController_ExposesApplyFanTableAsyncForPlugins()
    {
        var method = typeof(GodModeController).GetMethod(nameof(GodModeController.ApplyFanTableAsync), Type.EmptyTypes);
        Assert.IsNotNull(method, "GodModeController.ApplyFanTableAsync() is required by the CustomFanCurve plugin.");
        Assert.IsTrue(method.IsPublic);
        Assert.AreEqual(typeof(Task), method.ReturnType);
    }

    [TestMethod]
    [DataRow("BIOS Update", "n123456.exe", "BIOS Update - n123456.exe")]
    [DataRow("BIOS: Update", @"..\..\Windows\System32\evil.exe", "BIOS_ Update - evil.exe")]
    [DataRow("Driver", "sub/dir/setup.exe", "Driver - setup.exe")]
    [DataRow("Empty", "   ", "Empty - package")]
    public void AbstractPackageDownloader_BuildSafeDestinationPath_StaysInsideLocation(
        string title,
        string fileName,
        string expectedFileName)
    {
        var baseDir = Path.Combine(Path.GetTempPath(), "LLT-PackageDownloader-Test");
        var normalizedBaseDir = Path.GetFullPath(baseDir) + Path.DirectorySeparatorChar;

        var result = AbstractPackageDownloader.BuildSafeDestinationPath(baseDir, title, fileName);

        StringAssert.StartsWith(result, normalizedBaseDir);
        Assert.AreEqual(expectedFileName, Path.GetFileName(result));
        Assert.AreEqual(Path.GetFullPath(baseDir), Path.GetDirectoryName(result));
    }

    [TestMethod]
    [DataRow("ABCDEF0123456789\r\n", "ABCDEF0123456789")]
    [DataRow("  abcdef0123456789  package.exe\n", "abcdef0123456789")]
    [DataRow("abcdef0123456789 *package.exe", "abcdef0123456789")]
    [DataRow("", "")]
    [DataRow("   \r\n", "")]
    [DataRow(null, "")]
    public void AbstractPackageDownloader_ExtractSha256Hash_ParsesExpectedToken(string? input, string expected)
    {
        Assert.AreEqual(expected, AbstractPackageDownloader.ExtractSha256Hash(input));
    }
}
