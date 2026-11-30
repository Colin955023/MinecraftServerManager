using Microsoft.UI.Xaml;
using MinecraftServerManager.App.Controls;
using MinecraftServerManager.App.Services;
using MinecraftServerManager.Presentation.Sorting;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.App.Views;

/// <summary>模組或外掛更新視窗</summary>
public sealed partial class ModUpdatesWindow : Window
{
    public ModUpdatesWindow(ModUpdateSelectionViewModel viewModel)
    {
        ArgumentNullException.ThrowIfNull(viewModel);
        ViewModel = viewModel;
        InitializeComponent();
        ModalWindowHost.AttachDialog(this, viewModel.WindowTitle, 800, 540, Bindings.StopTracking, ViewModel, sortTargets: HeaderSort);
    }

    public ModUpdateSelectionViewModel ViewModel { get; }

    public ITableSortTarget HeaderSort => field ??= new TableSortTarget<ModUpdateCandidateItem>(() => ViewModel.CandidateItems, TableSortKeys.UpdateCandidates);
}
