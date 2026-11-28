using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.UnitTests.UI;

public sealed class ImportServerViewModelTests
{
    [Fact]
    public async Task BrowseFolder_TrailingSeparator_UsesFolderNameAsServerName()
    {
        var ui = new ManualUiService { FolderToPick = @"C:\Servers\MyServer\" };
        var vm = new ImportServerViewModel(new StubServerManager(), ui, ui, ui);

        await vm.BrowseFolderAsync();

        Assert.Equal(@"C:\Servers\MyServer", vm.SourcePath);
        Assert.Equal("MyServer", vm.ServerName);
    }

    [Fact]
    public async Task ExecuteImportAsync_WhenSourcePathEmpty_SetsStatusMessageAndFails()
    {
        var fakeServerManager = new StubServerManager();
        var vm = new ImportServerViewModel(fakeServerManager, NoOpUiService.Instance, NoOpUiService.Instance, NoOpUiService.Instance);

        await vm.ExecuteImportAsync();

        Assert.Contains("請先選取來源目錄", vm.StatusMessage);
        Assert.False(fakeServerManager.ImportCalled);
    }

    [Fact]
    public async Task ExecuteImportAsync_WhenServerNameEmpty_SetsStatusMessageAndFails()
    {
        var fakeServerManager = new StubServerManager();
        var vm = new ImportServerViewModel(fakeServerManager, NoOpUiService.Instance, NoOpUiService.Instance, NoOpUiService.Instance)
        {
            SourcePath = "C:\\Servers\\MyServer",
            ServerName = "   "
        };

        await vm.ExecuteImportAsync();

        Assert.Contains("請輸入匯入後的伺服器名稱", vm.StatusMessage);
        Assert.False(fakeServerManager.ImportCalled);
    }

    [Fact]
    public async Task ExecuteImportAsync_WhenValidInput_ExecutesImportSuccessfully()
    {
        var fakeServerManager = new StubServerManager();
        var vm = new ImportServerViewModel(fakeServerManager, NoOpUiService.Instance, NoOpUiService.Instance, NoOpUiService.Instance)
        {
            SourcePath = "C:\\Servers\\MyServer",
            ServerName = "ImportedServer"
        };

        bool success = await vm.ExecuteImportAsync();

        Assert.True(success);
        Assert.True(fakeServerManager.ImportCalled);
        Assert.Equal(ImportTransferMode.Copy, fakeServerManager.LastMode);
        Assert.Equal("ImportedServer", vm.ImportedServerName);
    }

    [Fact]
    public async Task ExecuteImportAsync_WhenMoveModeSelected_PassesMoveModeToServerManager()
    {
        var fakeServerManager = new StubServerManager();
        var vm = new ImportServerViewModel(fakeServerManager, NoOpUiService.Instance, NoOpUiService.Instance, NoOpUiService.Instance)
        {
            SourcePath = "C:\\Servers\\MyServer",
            ServerName = "MovedServer",
            IsMoveMode = true,
        };

        Assert.False(vm.IsCopyMode);
        Assert.True(vm.IsMoveMode);
        Assert.Equal(ImportTransferMode.Move, vm.TransferMode);

        await vm.ExecuteImportAsync();

        Assert.True(fakeServerManager.ImportCalled);
        Assert.Equal(ImportTransferMode.Move, fakeServerManager.LastMode);
    }

    [Fact]
    public async Task ExecuteImportAsync_WhenFailedResult_SetsStatusAndShowsWarning()
    {
        var fakeServerManager = new StubServerManager
        {
            ResultToReturn = ServerImportResult.Failed("ImportedServer", "目錄格式不正確")
        };
        var vm = new ImportServerViewModel(fakeServerManager, NoOpUiService.Instance, NoOpUiService.Instance, NoOpUiService.Instance)
        {
            SourcePath = "C:\\Servers\\MyServer",
            ServerName = "ImportedServer"
        };

        bool success = await vm.ExecuteImportAsync();

        Assert.False(success);
        Assert.Contains("目錄格式不正確", vm.StatusMessage);
    }

    [Fact]
    public async Task ExecuteImportAsync_WhenOperationCanceled_SetsCanceledStatus()
    {
        var fakeServerManager = new StubServerManager
        {
            ThrowOnImport = new OperationCanceledException()
        };
        var vm = new ImportServerViewModel(fakeServerManager, NoOpUiService.Instance, NoOpUiService.Instance, NoOpUiService.Instance)
        {
            SourcePath = "C:\\Servers\\MyServer",
            ServerName = "ImportedServer"
        };

        bool success = await vm.ExecuteImportAsync();

        Assert.False(success);
        Assert.Contains("已取消", vm.StatusMessage);
    }
}
