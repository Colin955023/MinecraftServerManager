namespace MinecraftServerManager.Presentation.Services;

/// <summary>檔案與資料夾選取器服務</summary>
public interface IPickerService
{
    /// <summary>選取檔案；取消時回傳 null</summary>
    public Task<IReadOnlyList<string>?> PickFilesAsync(string title, FileTypeChoice fileType, bool multiselect = false);

    public Task<string?> PickSaveFileAsync(string title, string fileName, FileTypeChoice fileType);

    public Task<string?> PickFolderAsync(string title, string? initialDirectory = null);
}
