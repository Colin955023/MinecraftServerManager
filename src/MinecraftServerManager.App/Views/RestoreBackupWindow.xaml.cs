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
        // 還原無法中途取消：作業中攔截關閉鈕，避免視窗關閉後還原仍在背景進行
        ModalWindowHost.AttachDialog(
            this,
            "備份還原與管理",
            720,
            520,
            Bindings.StopTracking,
            ViewModel,
            cancelClosing: () => ViewModel.IsOperating,
            sortTargets: HeaderSort);
    }

    public RestoreBackupViewModel ViewModel { get; }

    public ITableSortTarget HeaderSort => field ??= new TableSortTarget<BackupDisplayItem>(() => ViewModel.Backups, TableSortKeys.Backups);
}
