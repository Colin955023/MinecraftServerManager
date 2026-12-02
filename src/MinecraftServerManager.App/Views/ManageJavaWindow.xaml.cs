using Microsoft.UI.Xaml;
using MinecraftServerManager.App.Controls;
using MinecraftServerManager.App.Services;
using MinecraftServerManager.Presentation.Sorting;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.App.Views;

/// <summary>管理 Java 環境視窗</summary>
public sealed partial class ManageJavaWindow : Window
{
    public ManageJavaWindow(ManageJavaViewModel viewModel)
    {
        ArgumentNullException.ThrowIfNull(viewModel);
        ViewModel = viewModel;
        InitializeComponent();
        ModalWindowHost.AttachDialog(this, "管理 Java 環境", 1020, 640, Bindings.StopTracking, ViewModel, sortTargets: HeaderSort);
    }

    public ManageJavaViewModel ViewModel { get; }

    public ITableSortTarget HeaderSort => field ??= new TableSortTarget<JavaItemViewModel>(() => ViewModel.InstalledJavas, TableSortKeys.Javas);
}
