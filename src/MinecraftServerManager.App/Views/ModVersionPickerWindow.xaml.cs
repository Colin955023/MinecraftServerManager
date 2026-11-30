using Microsoft.UI.Xaml;
using MinecraftServerManager.App.Controls;
using MinecraftServerManager.App.Services;
using MinecraftServerManager.Presentation.Sorting;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.App.Views;

/// <summary>模組或外掛版本選擇視窗</summary>
public sealed partial class ModVersionPickerWindow : Window
{
    public ModVersionPickerWindow(ModVersionPickerViewModel viewModel)
    {
        ArgumentNullException.ThrowIfNull(viewModel);
        ViewModel = viewModel;
        InitializeComponent();
        ModalWindowHost.AttachDialog(this, viewModel.WindowTitle, 820, 560, Bindings.StopTracking, ViewModel, sortTargets: HeaderSort);
    }

    public ModVersionPickerViewModel ViewModel { get; }

    public ITableSortTarget HeaderSort => field ??= new TableSortTarget<ModVersionDisplayItem>(() => ViewModel.Versions, TableSortKeys.ModVersions);
}
