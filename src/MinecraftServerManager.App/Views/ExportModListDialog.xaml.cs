using Microsoft.UI.Xaml.Controls;
using MinecraftServerManager.Domain.Mods;

namespace MinecraftServerManager.App.Views;

/// <summary>模組或外掛清單匯出格式選擇對話框；後續流程由 <see cref="Presentation.ViewModels.ExportModListViewModel"/> 執行</summary>
public sealed partial class ExportModListDialog : ContentDialog
{
    public ExportModListDialog(string contentTerm)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(contentTerm);
        HeaderText = $"請選擇欲匯出的{contentTerm}清單檔案格式：";
        InitializeComponent();
    }

    /// <summary>格式選項標題（依伺服器顯示「模組」或「外掛」）</summary>
    public string HeaderText { get; }

    /// <summary>使用者選取的匯出格式</summary>
    public ModListExportFormat SelectedFormat => FormatButtons.SelectedIndex switch
    {
        1 => ModListExportFormat.Json,
        2 => ModListExportFormat.Html,
        3 => ModListExportFormat.Xlsx,
        _ => ModListExportFormat.Text,
    };
}
