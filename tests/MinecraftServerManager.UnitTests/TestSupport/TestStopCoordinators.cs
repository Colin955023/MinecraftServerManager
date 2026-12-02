using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.UnitTests.TestSupport;

/// <summary>建立停止協調器；未指定時備份協調器使用無作用的備份服務與登記</summary>
internal static class TestStopCoordinators
{
    public static LiveBackupCoordinator CreateLiveBackup(INotificationService notifications, IServerRuntimeHost host, IServerBackupService? backupService = null) =>
        new(notifications, backupService ?? NoOp.Create<IServerBackupService>(), host, NoOp.Create<IRunningServerRegistry>(), TimeProvider.System);

    public static ServerStopCoordinator Create(NoOpUiService ui, IServerRuntimeHost host, LiveBackupCoordinator? liveBackup = null) =>
        new(ui, ui, ui, ui, host, liveBackup ?? CreateLiveBackup(ui, host));
}
