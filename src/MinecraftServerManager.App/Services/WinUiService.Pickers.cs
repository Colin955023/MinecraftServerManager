using Microsoft.Windows.Storage.Pickers;
using MinecraftServerManager.Presentation.Services;
using Windows.ApplicationModel.DataTransfer;

namespace MinecraftServerManager.App.Services;

public sealed partial class WinUiService
{
    public void CopyToClipboard(string text)
    {
        PostToUi(() =>
        {
            try
            {
                var package = new DataPackage();
                package.SetText(text);
                Clipboard.SetContent(package);
            }
            catch (Exception ex)
            {
                // 剪貼簿可能被其他程式鎖定
                Logger.Warning(ex, "複製到剪貼簿失敗");
                ShowNotification("剪貼簿目前無法使用，請稍後再試。", "複製失敗", NotificationType.Warning);
            }
        });
    }

    public Task<IReadOnlyList<string>?> PickFilesAsync(string title, FileTypeChoice fileType, bool multiselect = false) =>
        RunOnUiAsync<IReadOnlyList<string>?>(async () =>
        {
            var picker = new FileOpenPicker(CurrentActiveWindow.AppWindow.Id)
            {
                Title = title,
            };
            picker.FileTypeFilter.Add(fileType.Extension);

            if (multiselect)
            {
                var files = await picker.PickMultipleFilesAsync();
                return files is { Count: > 0 } ? files.Select(static f => f.Path).ToList() : null;
            }

            var file = await picker.PickSingleFileAsync();
            return file is not null ? (string[])[file.Path] : null;
        });

    public Task<string?> PickSaveFileAsync(string title, string fileName, FileTypeChoice fileType) =>
        RunOnUiAsync(async () =>
        {
            var picker = new FileSavePicker(CurrentActiveWindow.AppWindow.Id)
            {
                Title = title,
                SuggestedFileName = fileName,
            };
            picker.FileTypeChoices[fileType.Label] = [fileType.Extension];

            var file = await picker.PickSaveFileAsync();
            return file?.Path;
        });

    public Task<string?> PickFolderAsync(string title, string? initialDirectory = null) =>
        RunOnUiAsync(async () =>
        {
            var picker = new FolderPicker(CurrentActiveWindow.AppWindow.Id)
            {
                Title = title,
            };
            if (!string.IsNullOrWhiteSpace(initialDirectory) && Path.IsPathFullyQualified(initialDirectory))
            {
                picker.SuggestedFolder = initialDirectory;
            }

            var folder = await picker.PickSingleFolderAsync();
            return folder?.Path;
        });
}
