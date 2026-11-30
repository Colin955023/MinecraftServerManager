using Microsoft.UI.Xaml;
using MinecraftServerManager.App.Controls;
using MinecraftServerManager.App.Services;
using MinecraftServerManager.Presentation.Sorting;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.App.Views;

/// <summary>備份還原與管理視窗</summary>
public sealed partial class RestoreBackupWindow : Window
{
    public RestoreBackupWindow(RestoreBackupViewModel viewModel)
    {
        ArgumentNullException.ThrowIfNull(viewModel);
        ViewModel = viewModel;
        InitializeComponent();
        ModalWindowHost.AttachDialog(this, "備份還原與管理", 720, 520, Bindings.StopTracking, ViewModel, sortTargets: HeaderSort);

        // 還原無法中途取消：作業中攔截關閉鈕，避免視窗關閉後還原仍在背景進行
        var appWindow = AppWindow;
        appWindow.Closing += OnWindowClosing;
        Closed += (_, _) => appWindow.Closing -= OnWindowClosing;
    }

    private void OnWindowClosing(Microsoft.UI.Windowing.AppWindow sender, Microsoft.UI.Windowing.AppWindowClosingEventArgs args) =>
        args.Cancel = ViewModel.IsOperating;

    public RestoreBackupViewModel ViewModel { get; }

    public ITableSortTarget HeaderSort => field ??= new TableSortTarget<BackupDisplayItem>(() => ViewModel.Backups, TableSortKeys.Backups);
}
