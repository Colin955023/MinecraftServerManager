using Microsoft.UI.Xaml.Controls;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.App.Views;

/// <summary>建立新伺服器分頁 View</summary>
public sealed partial class CreateServerView : UserControl
{
    public CreateServerView(CreateServerViewModel viewModel)
    {
        ArgumentNullException.ThrowIfNull(viewModel);
        ViewModel = viewModel;
        InitializeComponent();
    }

    public CreateServerViewModel ViewModel { get; }
}
