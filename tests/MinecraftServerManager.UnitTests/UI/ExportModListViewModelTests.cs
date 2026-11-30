using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Domain.Mods;
using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.UnitTests.UI;

public sealed class ExportModListViewModelTests
{
    [Fact]
    public async Task ExportAsync_WhenUserCancelsFilePicker_ReturnsFalse()
    {
        var fakeUi = new ManualUiService { SaveFileResult = null };
        var fakeExporter = new FakeExporter();
        var vm = new ExportModListViewModel("TestServer", [], LoaderKind.Fabric, fakeExporter, NoOp.Create<IExternalLauncher>(), fakeUi, fakeUi, fakeUi);

        bool result = await vm.ExportAsync(ModListExportFormat.Json);

        Assert.False(result);
        Assert.False(fakeExporter.ExportCalled);
    }

    [Fact]
    public async Task ExportAsync_PaperServer_UsesPluginTermForSaveDialogAndExporter()
    {
        var fakeUi = new ManualUiService { SaveFileResult = @"C:\Exports\plugins.txt" };
        var fakeExporter = new FakeExporter();
        var vm = new ExportModListViewModel("Lobby", [], LoaderKind.Paper, fakeExporter, NoOp.Create<IExternalLauncher>(), fakeUi, fakeUi, fakeUi);

        Assert.True(await vm.ExportAsync(ModListExportFormat.Text));

        Assert.Equal(("儲存外掛清單", "Lobby_外掛清單.txt"), fakeUi.LastSaveFilePrompt);
        Assert.Equal(LoaderKind.Paper, fakeExporter.Loader);
    }

    [Fact]
    public async Task ExportAsync_WhenSuccessAndUserConfirms_OpensFileAndReturnsTrue()
    {
        var fakeUi = new ManualUiService
        {
            SaveFileResult = @"C:\Exports\mods.json",
            ConfirmResult = true
        };
        var fakeExporter = new FakeExporter();
        var fakeLauncher = new RecordingLauncher();
        var vm = new ExportModListViewModel("TestServer", [], LoaderKind.Fabric, fakeExporter, fakeLauncher, fakeUi, fakeUi, fakeUi);

        bool result = await vm.ExportAsync(ModListExportFormat.Json);

        Assert.True(result);
        Assert.True(fakeExporter.ExportCalled);
        Assert.Equal(@"C:\Exports\mods.json", fakeExporter.SavedPath);
        Assert.Contains(@"C:\Exports\mods.json", fakeLauncher.OpenedFiles);
    }

    [Fact]
    public async Task ExportAsync_WhenExporterThrows_ShowsErrorAndReturnsFalse()
    {
        var fakeUi = new ManualUiService
        {
            SaveFileResult = @"C:\Exports\mods.json"
        };
        var fakeExporter = new FakeExporter { ShouldThrow = true };
        var vm = new ExportModListViewModel("TestServer", [], LoaderKind.Fabric, fakeExporter, NoOp.Create<IExternalLauncher>(), fakeUi, fakeUi, fakeUi);

        bool result = await vm.ExportAsync(ModListExportFormat.Json);

        Assert.False(result);
        Assert.NotEmpty(fakeUi.ErrorMessages);
        Assert.Equal(["匯出失敗"], fakeUi.ErrorTitles);
    }

    [Fact]
    public async Task RunAsync_WhenUserCancelsFormatDialog_DoesNotExport()
    {
        var fakeUi = new ManualUiService();
        var fakeExporter = new FakeExporter();
        var vm = new ExportModListViewModel("TestServer", [], LoaderKind.Fabric, fakeExporter, NoOp.Create<IExternalLauncher>(), fakeUi, fakeUi, fakeUi);

        await vm.RunAsync();

        Assert.False(fakeExporter.ExportCalled);
    }

    [Fact]
    public async Task RunAsync_WhenFirstSaveCancelledAndSecondSucceeds_RetriesAndExports()
    {
        var fakeUi = new QueueSavePickerUiService([null, @"C:\Exports\mods.html"])
        {
            ConfirmResult = false
        };
        fakeUi.ExportModListFormats.Enqueue(ModListExportFormat.Json);
        fakeUi.ExportModListFormats.Enqueue(ModListExportFormat.Html);
        var fakeExporter = new FakeExporter();
        var vm = new ExportModListViewModel("TestServer", [], LoaderKind.Fabric, fakeExporter, NoOp.Create<IExternalLauncher>(), fakeUi, fakeUi, fakeUi);

        await vm.RunAsync();

        Assert.True(fakeExporter.ExportCalled);
        Assert.Equal(@"C:\Exports\mods.html", fakeExporter.SavedPath);
        Assert.Empty(fakeUi.ExportModListFormats);
    }

    [Fact]
    public async Task ExportAsync_WhenOpenConfirmationFails_StillReturnsTrueWithoutError()
    {
        var fakeUi = new ManualUiService
        {
            SaveFileResult = @"C:\Exports\mods.html",
            ConfirmThrows = true
        };
        var fakeExporter = new FakeExporter();
        var vm = new ExportModListViewModel("TestServer", [], LoaderKind.Fabric, fakeExporter, new RecordingLauncher(), fakeUi, fakeUi, fakeUi);

        bool result = await vm.ExportAsync(ModListExportFormat.Html);

        Assert.True(result);
        Assert.True(fakeExporter.ExportCalled);
        Assert.Empty(fakeUi.ErrorMessages);
        Assert.NotEmpty(fakeUi.Notifications);
    }

    private sealed class FakeExporter : IModListExporter
    {
        public bool ExportCalled { get; private set; }
        public string? SavedPath { get; private set; }
        public LoaderKind? Loader { get; private set; }
        public bool ShouldThrow { get; init; }

        public Task ExportAsync(IReadOnlyList<ModListExportRow> rows, ModListExportFormat format, string filePath, LoaderKind loader, CancellationToken cancellationToken = default)
        {
            if (ShouldThrow)
            {
                throw new InvalidOperationException("磁碟已滿");
            }

            ExportCalled = true;
            SavedPath = filePath;
            Loader = loader;
            return Task.CompletedTask;
        }
    }

    private sealed class QueueSavePickerUiService(IEnumerable<string?> saveResults) : ManualUiService
    {
        private readonly Queue<string?> _saveResults = new(saveResults);

        public override Task<string?> PickSaveFileAsync(string title, string defaultFileName, Presentation.Services.FileTypeChoice fileType) =>
            Task.FromResult(_saveResults.Count > 0 ? _saveResults.Dequeue() : null);
    }
}
