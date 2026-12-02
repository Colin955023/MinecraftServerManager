using MinecraftServerManager.Domain.Mods;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.Presentation.Services;

/// <summary>訊息對話方塊的嚴重程度</summary>
public enum UiMessageLevel
{
    Question,
    Information,
    Warning,
    Error,
}

/// <summary>刪除伺服器確認結果列舉</summary>
public enum ServerDeleteDecision
{
    Cancel,
    DeleteServerOnly,
    DeleteServerAndBackups,
}

/// <summary>非模態監控視窗控制點</summary>
public interface IMonitorWindow
{
    public bool IsOpen { get; }

    public event Action? Closed;

    public void BringToFront();

    public void Close();
}

/// <summary>對話方塊與視窗互動服務</summary>
public interface IDialogService
{
    public Task<bool> ConfirmAsync(string message, string title, UiMessageLevel level = UiMessageLevel.Question);

    /// <summary>顯示兩鍵確認對話方塊；主要按鈕回傳 true，次要按鈕或關閉回傳 false</summary>
    public Task<bool> ConfirmChoiceAsync(string message, string title, string primaryText, string closeText, UiMessageLevel level = UiMessageLevel.Question);

    /// <summary>三鍵確認：是 true、否 false、取消或關閉 null</summary>
    public Task<bool?> ConfirmYesNoCancelAsync(
        string message,
        string title,
        string yesText = "是",
        string noText = "否",
        string cancelText = "取消",
        UiMessageLevel level = UiMessageLevel.Question);

    public Task ShowErrorAsync(string message, string title);

    public Task<bool?> ShowManageJavaAsync(ManageJavaViewModel viewModel);

    public Task<bool?> ShowJvmArgsAsync(JvmArgsViewModel viewModel);

    public Task<bool?> ShowServerPropertiesAsync(ServerPropertiesViewModel viewModel);

    public Task<bool?> ShowPlayerManagementAsync(PlayerManagementViewModel viewModel);

    public Task<bool?> ShowRestoreBackupAsync(RestoreBackupViewModel viewModel);

    public Task<bool?> ShowBackupSettingsAsync(BackupSettingsViewModel viewModel);

    public Task<bool?> ShowUpgradeServerAsync(UpgradeServerViewModel viewModel);

    public Task<bool?> ShowServerMemoryAsync(ServerMemoryViewModel viewModel);

    public Task<bool?> ShowImportServerAsync(ImportServerViewModel viewModel);

    public Task<bool?> ShowModVersionPickerAsync(ModVersionPickerViewModel viewModel);

    public Task<bool?> ShowModInstallQueueAsync(ModInstallQueueReviewViewModel viewModel);

    /// <summary>顯示模組更新清單；使用者確認時回傳所選項目，取消時回傳 null</summary>
    public Task<IReadOnlyList<ModUpdateCandidateItem>?> ShowModUpdatesAsync(ModUpdateSelectionViewModel viewModel);

    public Task<ServerDeleteDecision> ShowServerDeleteConfirmationAsync(string serverName, int backupCount);

    /// <summary>顯示匯出模組清單格式選擇對話方塊；使用者取消時回傳 null</summary>
    public Task<ModListExportFormat?> ShowExportModListAsync(string contentTerm);

    /// <summary>顯示初次啟動初始化對話方塊，回傳是否成功完成初始化</summary>
    public Task<bool> ShowServerInitializationAsync(ServerInitializationViewModel viewModel);

    public IMonitorWindow OpenServerMonitor(ServerMonitorViewModel viewModel);
}
