using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Domain.ValueObjects;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.UnitTests.UI;

public sealed class ServerBackupViewModelTests : IDisposable
{
    private readonly TempDirectory _temp = new("msm-backup-vm-");

    public void Dispose() => _temp.Dispose();

    [Fact]
    public async Task BackupServerAsync_WhenBackupPathMissingAndCancelled_DoesNotCreateBackup()
    {
        var ui = new ManualUiService { ConfirmResult = false };
        var deps = TestDependencies.Create(_temp.FullName, ui);
        using var page = TestDependencies.CreateManagePage(deps);

        var created = await deps.ServerManager.CreateServerAsync(
            ServerCreationPlan.Create(
                ServerName.Parse("BackupSrv"),
                MinecraftVersion.Parse("1.21.4"),
                LoaderKind.Paper,
                memoryMaxMb: 2048),
            cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(created.Completed);
        await page.List.RefreshAndSelectServerAsync("BackupSrv");

        await page.Backup.BackupServerCommand.ExecuteAsync(null);

        Assert.Contains(ui.Notifications, static n =>
            n.Type == NotificationType.Warning &&
            n.Message.Contains("尚未設定外部備份資料夾", StringComparison.Ordinal));
    }

    [Fact]
    public async Task OpenBackupFolderAsync_ValidBackupPath_OpensFolder()
    {
        string backupDir = _temp.CreateSubdirectory("backups");
        var ui = new ManualUiService();
        var launcher = new RecordingLauncher();
        var deps = TestDependencies.Create(_temp.FullName, ui, launcher: launcher);
        using var page = TestDependencies.CreateManagePage(deps);

        var created = await deps.ServerManager.CreateServerAsync(
            ServerCreationPlan.Create(
                ServerName.Parse("OpenBackupSrv"),
                MinecraftVersion.Parse("1.21.4"),
                LoaderKind.Paper,
                memoryMaxMb: 2048),
            cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(created.Completed);
        await deps.ServerManager.UpdateServerAsync(
            created.Config!.WithBackupPath(backupDir),
            TestContext.Current.CancellationToken);

        await page.List.RefreshAndSelectServerAsync("OpenBackupSrv");
        await page.Backup.OpenBackupFolderCommand.ExecuteAsync(null);

        Assert.Contains(backupDir, launcher.OpenedFolders);
    }

    [Fact]
    public async Task OpenBackupFolderAsync_MissingDirectoryAndDeclined_DoesNotOpenFolder()
    {
        var ui = new ManualUiService { ConfirmResult = false };
        var launcher = new RecordingLauncher();
        var deps = TestDependencies.Create(_temp.FullName, ui, launcher: launcher);
        using var page = TestDependencies.CreateManagePage(deps);

        var created = await deps.ServerManager.CreateServerAsync(
            ServerCreationPlan.Create(
                ServerName.Parse("NoBackupDirSrv"),
                MinecraftVersion.Parse("1.21.4"),
                LoaderKind.Paper,
                memoryMaxMb: 2048),
            cancellationToken: TestContext.Current.CancellationToken);
        Assert.True(created.Completed);
        await page.List.RefreshAndSelectServerAsync("NoBackupDirSrv");

        await page.Backup.OpenBackupFolderCommand.ExecuteAsync(null);

        Assert.Empty(launcher.OpenedFolders);
        Assert.Contains("尚未設定", Assert.Single(ui.ConfirmMessages), StringComparison.Ordinal);
    }
}
