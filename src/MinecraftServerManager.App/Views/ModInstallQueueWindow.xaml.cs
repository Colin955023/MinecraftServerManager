using Microsoft.UI.Xaml;
using MinecraftServerManager.App.Controls;
using MinecraftServerManager.App.Services;
using MinecraftServerManager.Presentation.Sorting;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.App.Views;

/// <summary>待安裝模組或外掛清單視窗</summary>
public sealed partial class ModInstallQueueWindow : Window
{
    public ModInstallQueueWindow(ModInstallQueueReviewViewModel viewModel)
    {
        ArgumentNullException.ThrowIfNull(viewModel);
        ViewModel = viewModel;
        InitializeComponent();
        ModalWindowHost.AttachDialog(this, viewModel.WindowTitle, 800, 540, Bindings.StopTracking, ViewModel, sortTargets: HeaderSort);
    }

    public ModInstallQueueReviewViewModel ViewModel { get; }

    public ITableSortTarget HeaderSort => field ??= new TableSortTarget<ModInstallQueueItem>(() => ViewModel.Queue, TableSortKeys.InstallQueue);
}
