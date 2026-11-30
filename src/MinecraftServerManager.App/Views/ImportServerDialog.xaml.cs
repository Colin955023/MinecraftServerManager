using Microsoft.UI.Xaml.Controls;
using MinecraftServerManager.App.Services;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.App.Views;

/// <summary>匯入伺服器對話方塊</summary>
public sealed partial class ImportServerDialog : ContentDialog, IBindingTrackingDialog
{
    public ImportServerDialog(ImportServerViewModel viewModel)
    {
        ArgumentNullException.ThrowIfNull(viewModel);
        ViewModel = viewModel;
        InitializeComponent();
    }

    public void StopBindingTracking() => Bindings.StopTracking();

    public ImportServerViewModel ViewModel { get; }

    private void OnPrimaryButtonClicked(ContentDialog sender, ContentDialogButtonClickEventArgs args)
    {
        if (!ViewModel.ValidateInputs())
        {
            args.Cancel = true;
        }
    }
}
