using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using MinecraftServerManager.App.Views;
using MinecraftServerManager.Domain.Mods;
using MinecraftServerManager.Presentation.Services;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.App.Services;

/// <summary>支援暫時隱藏以讓位給巢狀對話框的 ContentDialog</summary>
public interface INestableContentDialog
{
    public void HideForNestedDialog();
}

/// <summary>具 OneWay x:Bind 的 ContentDialog；巢狀隱藏也會觸發 Closed，故於取得最終結果後才停止繫結追蹤</summary>
public interface IBindingTrackingDialog
{
    public void StopBindingTracking();
}

public sealed partial class WinUiService
{
    public Task<bool?> ShowManageJavaAsync(ManageJavaViewModel viewModel) =>
        ShowModalAsync(() => new ManageJavaWindow(viewModel));

    public Task<bool?> ShowJvmArgsAsync(JvmArgsViewModel viewModel) =>
        ShowContentBoolDialogAsync(() => new JvmArgsDialog(viewModel));

    public Task<bool?> ShowServerPropertiesAsync(ServerPropertiesViewModel viewModel) =>
        ShowModalAsync(() => new ServerPropertiesWindow(viewModel));

    public Task<bool?> ShowPlayerManagementAsync(PlayerManagementViewModel viewModel) =>
        ShowModalAsync(() => new PlayerManagementWindow(viewModel));

    public Task<bool?> ShowRestoreBackupAsync(RestoreBackupViewModel viewModel) =>
        ShowModalAsync(() => new RestoreBackupWindow(viewModel));

    public Task<bool?> ShowBackupSettingsAsync(BackupSettingsViewModel viewModel) =>
        ShowContentBoolDialogAsync(() => new BackupSettingsDialog(viewModel));

    public Task<bool?> ShowUpgradeServerAsync(UpgradeServerViewModel viewModel) =>
        ShowModalAsync(() => new UpgradeServerWindow(viewModel));

    public Task<bool?> ShowServerMemoryAsync(ServerMemoryViewModel viewModel) =>
        ShowContentBoolDialogAsync(() => new ServerMemoryDialog(viewModel));

    public Task<bool?> ShowImportServerAsync(ImportServerViewModel viewModel) =>
        ShowContentBoolDialogAsync(() => new ImportServerDialog(viewModel));

    public Task<bool?> ShowModVersionPickerAsync(ModVersionPickerViewModel viewModel) =>
        ShowModalAsync(() => new ModVersionPickerWindow(viewModel));

    public Task<bool?> ShowModInstallQueueAsync(ModInstallQueueReviewViewModel viewModel) =>
        ShowModalAsync(() => new ModInstallQueueWindow(viewModel));

    public Task<IReadOnlyList<ModUpdateCandidateItem>?> ShowModUpdatesAsync(ModUpdateSelectionViewModel viewModel) =>
        ShowModalAsync(() => new ModUpdatesWindow(viewModel), static d => ModalWindowHost.GetDialogResult(d) == true ? d.ViewModel.GetSelectedItems() : null);

    public Task<ServerDeleteDecision> ShowServerDeleteConfirmationAsync(string serverName, int backupCount)
    {
        _audio.PlayWarning();
        string message = backupCount > 0
            ? $"確定要刪除伺服器「{serverName}」嗎？\n\n這將永久刪除伺服器檔案，無法復原！\n\n偵測到此伺服器有 {backupCount} 個外部備份檔案，是否一併刪除？"
            : $"確定要刪除伺服器「{serverName}」嗎？\n\n這將永久刪除伺服器檔案，無法復原！";
        string primaryText = backupCount > 0 ? "連同備份一併刪除" : "確定刪除";
        string? secondaryText = backupCount > 0 ? "僅刪除伺服器" : null;

        return ShowContentDialogAsync(
            () => new CustomConfirmDialog(
                message,
                "刪除伺服器",
                UiMessageLevel.Warning,
                primaryButtonText: primaryText,
                secondaryButtonText: secondaryText,
                closeButtonText: "取消"),
            (dialog, result) => result switch
            {
                ContentDialogResult.Primary => backupCount > 0
                    ? ServerDeleteDecision.DeleteServerAndBackups
                    : ServerDeleteDecision.DeleteServerOnly,
                ContentDialogResult.Secondary => ServerDeleteDecision.DeleteServerOnly,
                _ => ServerDeleteDecision.Cancel,
            });
    }

    public Task<ModListExportFormat?> ShowExportModListAsync(string contentTerm) =>
        ShowContentDialogAsync(
            () => new ExportModListDialog(contentTerm),
            static (dialog, result) => result == ContentDialogResult.Primary ? (ModListExportFormat?)dialog.SelectedFormat : null);

    public Task<bool> ShowServerInitializationAsync(ServerInitializationViewModel viewModel) =>
        ShowModalAsync(() => new ServerInitializationWindow(viewModel, this), static d =>
        {
            bool success = d.IsSuccess;
            d.Dispose();
            return success;
        });

    /// <summary>於 UI 執行緒建立並排隊顯示 ContentDialog，以 <paramref name="selector"/> 取得結果</summary>
    private Task<TResult> ShowContentDialogAsync<TDialog, TResult>(Func<TDialog> factory, Func<TDialog, ContentDialogResult, TResult> selector)
        where TDialog : ContentDialog =>
        RunOnUiAsync(async () =>
        {
            TDialog dialog = factory();
            try
            {
                ContentDialogResult result = await ShowCreatedDialogAsync(dialog);
                TResult value = selector(dialog, result);
                if (dialog is IBindingTrackingDialog tracking)
                {
                    tracking.StopBindingTracking();
                }

                return value;
            }
            finally
            {
                (dialog as IDisposable)?.Dispose();
            }
        });

    private Task<ContentDialogResult> ShowContentDialogAsync(Func<ContentDialog> factory) =>
        ShowContentDialogAsync(factory, static (_, result) => result);

    /// <summary>於 UI 執行緒顯示已建立的對話框；同一執行緒同時只能開一個 ContentDialog，一律共用主視窗協調器排隊</summary>
    private Task<ContentDialogResult> ShowCreatedDialogAsync(ContentDialog dialog)
    {
        XamlRoot root = GetCurrentXamlRoot();
        dialog.XamlRoot = root;
        dialog.RequestedTheme = CurrentTheme;

        var coordinator = _coordinators.GetOrCreateValue(MainWindow?.Content?.XamlRoot ?? root);
        return coordinator.ShowDialogAsync(
            () => dialog.ShowAsync().AsTask(),
            () =>
            {
                if (dialog is INestableContentDialog nestable)
                {
                    nestable.HideForNestedDialog();
                }
                else
                {
                    dialog.Hide();
                }
            });
    }

    public Task<bool> ConfirmAsync(string message, string title, UiMessageLevel level = UiMessageLevel.Question)
    {
        _audio.Play(level);
        return ShowContentDialogAsync(
            () => new CustomConfirmDialog(message, title, level),
            static (_, result) => result == ContentDialogResult.Primary);
    }

    public Task<bool> ConfirmChoiceAsync(string message, string title, string primaryText, string closeText, UiMessageLevel level = UiMessageLevel.Question)
    {
        _audio.Play(level);
        return ShowContentDialogAsync(
            () => new CustomConfirmDialog(message, title, level, primaryText, null, closeText),
            static (_, result) => result == ContentDialogResult.Primary);
    }

    public Task<bool?> ConfirmYesNoCancelAsync(
        string message,
        string title,
        string yesText = "是",
        string noText = "否",
        string cancelText = "取消",
        UiMessageLevel level = UiMessageLevel.Question)
    {
        _audio.Play(level);
        return ShowContentDialogAsync(
            () => new CustomConfirmDialog(message, title, level, yesText, noText, cancelText),
            static (_, result) => result switch
            {
                ContentDialogResult.Primary => true,
                ContentDialogResult.Secondary => (bool?)false,
                _ => null,
            });
    }

    public void ShowNotification(string message, string? title = null, NotificationType type = NotificationType.Info)
    {
        if (NotificationPresentation.UsesDialog(type))
        {
            PostToUi(() => _ = ShowErrorDialogSafeAsync(message, title ?? NotificationPresentation.GetDefaultTitle(type)));
            return;
        }

        PostToUi(() =>
        {
            if (MainWindow is MainWindow mw)
            {
                mw.ShowNotification(message, title, type);
            }
        });
    }

    private async Task ShowErrorDialogSafeAsync(string message, string title)
    {
        try
        {
            await ShowErrorAsync(message, title);
        }
        catch (OperationCanceledException)
        {
            Logger.Information("顯示通知對話框已取消");
        }
        catch (Exception ex)
        {
            Logger.Warning(ex, "顯示通知對話方塊失敗");
        }
    }

    public Task ShowErrorAsync(string message, string title)
    {
        _audio.PlayError();
        return ShowContentDialogAsync(() => new NotificationDialog(this, title, message));
    }

    /// <summary>以目前作用中視窗為擁有者，於 UI 執行緒建立並開啟原生模態視窗後回傳宿主記錄之 DialogResult</summary>
    private Task<bool?> ShowModalAsync<TWindow>(Func<TWindow> factory)
        where TWindow : Window =>
        ShowModalAsync(factory, ModalWindowHost.GetDialogResult);

    /// <summary>於 UI 執行緒建立並排隊顯示 ContentDialog，回傳是否按下主按鈕</summary>
    private Task<bool?> ShowContentBoolDialogAsync<TDialog>(Func<TDialog> factory)
        where TDialog : ContentDialog =>
        ShowContentDialogAsync(factory, static (_, result) => (bool?)(result == ContentDialogResult.Primary));

    /// <summary>以目前作用中視窗為擁有者，於 UI 執行緒建立並開啟原生模態視窗後等待結果（統一主題、置中與視窗堆疊）</summary>
    private Task<TResult> ShowModalAsync<TWindow, TResult>(Func<TWindow> factory, Func<TWindow, TResult> resultSelector)
        where TWindow : Window =>
        RunOnUiAsync(() => ModalWindowHost.ShowModalAsync(factory(), CurrentActiveWindow, CurrentTheme, resultSelector, PushModal, PopModal));
}
