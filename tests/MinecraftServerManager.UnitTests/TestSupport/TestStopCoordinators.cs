using MinecraftServerManager.App.Services;
using MinecraftServerManager.Core.Ports;

namespace MinecraftServerManager.UnitTests.TestSupport;

/// <summary>建立停止協調器；未指定時備份協調器使用無作用的備份服務與登記</summary>
internal static class TestStopCoordinators
{
    public static LiveBackupCoordinator CreateLiveBackup(IUiService ui, IServerRuntimeHost host, IServerBackupService? backupService = null) =>
        new(ui, backupService ?? NoOp.Create<IServerBackupService>(), host, NoOp.Create<IRunningServerRegistry>(), TimeProvider.System);

    public static ServerStopCoordinator Create(IUiService ui, IServerRuntimeHost host, LiveBackupCoordinator? liveBackup = null) =>
        new(ui, host, liveBackup ?? CreateLiveBackup(ui, host));
}
