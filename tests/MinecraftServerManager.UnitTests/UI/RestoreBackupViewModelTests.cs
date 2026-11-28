using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.UnitTests.UI;

public sealed class RestoreBackupViewModelTests
{
    [Fact]
    public async Task RefreshBackupsAsync_BackupsExist_PopulatesList()
    {
        var backupService = new StubBackupService([
            new ServerBackupInfo("backup_2026.zip", "/backups/backup_2026.zip", 1024 * 1024, DateTimeOffset.UtcNow)
        ]);

        var vm = new RestoreBackupViewModel(backupService, "TestServer", NoOpUiService.Instance, NoOpUiService.Instance, NoOpUiService.Instance, "/backups", static () => false);
        await vm.RefreshBackupsAsync();

        var item = Assert.Single(vm.Backups);
        Assert.Equal("backup_2026.zip", item.FileName);
    }

    [Theory]
    [InlineData(true, false)]
    [InlineData(false, true)]
    public async Task RestoreAsync_ServerRunning_Blocks(bool isRunning, bool expectedRestored)
    {
        var backupService = new StubBackupService([
            new ServerBackupInfo("backup_2026.zip", "/backups/backup_2026.zip", 1024 * 1024, DateTimeOffset.UtcNow)
        ]);

        var vm = new RestoreBackupViewModel(
            backupService,
            "TestServer",
            NoOpUiService.Instance,
            NoOpUiService.Instance,
            NoOpUiService.Instance,
            "/backups",
            isServerRunningCheck: () => isRunning);

        await vm.RefreshBackupsAsync();
        vm.SelectedBackup = vm.Backups[0];

        await vm.RestoreAsync();

        Assert.Equal(expectedRestored, backupService.RestoreCalled);
        if (isRunning)
        {
            Assert.Contains("伺服器正在執行中", vm.StatusMessage);
        }
    }

    [Fact]
    public async Task RefreshBackupsAsync_EmptyList_ClearsSelectionAndDisablesCommands()
    {
        var vm = new RestoreBackupViewModel(new StubBackupService([]), "TestServer", NoOpUiService.Instance, NoOpUiService.Instance, NoOpUiService.Instance, "/backups", static () => false);
        await vm.RefreshBackupsAsync();

        Assert.Null(vm.SelectedBackup);
        Assert.False(vm.RestoreCommand.CanExecute(null));
        Assert.False(vm.DeleteCommand.CanExecute(null));
    }

    [Fact]
    public async Task RestoreAsync_SelectionChangedDuringConfirm_UsesSnapshot()
    {
        var backupService = new StubBackupService([
            new ServerBackupInfo("first.zip", "/backups/first.zip", 1, DateTimeOffset.UtcNow),
            new ServerBackupInfo("second.zip", "/backups/second.zip", 1, DateTimeOffset.UtcNow)
        ]);
        RestoreBackupViewModel? vm = null;
        var ui = new ManualUiService { OnConfirm = () => vm!.SelectedBackup = vm.Backups[1] };
        vm = new RestoreBackupViewModel(backupService, "TestServer", ui, ui, ui, "/backups", static () => false);
        await vm.RefreshBackupsAsync();

        await vm.RestoreAsync();

        Assert.Equal("first.zip", backupService.RestoredFileName);
        Assert.False(vm.IsOperating);
    }
}
