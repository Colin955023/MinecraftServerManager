using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.App;

public sealed partial class MainWindow
{
    private static readonly string[] SmokePageKeys = [PageKeys.Manage, PageKeys.Mods, PageKeys.AboutPreferences, PageKeys.Create];

    /// <summary>煙霧測試：走訪各頁並建立常用控制項，抓出發布時誤刪的資源</summary>
    internal async Task RunSmokeChecksAsync()
    {
        if (_viewModel is null)
        {
            throw new InvalidOperationException("煙霧測試前尚未初始化 ViewModel");
        }

        foreach (string key in SmokePageKeys)
        {
            _viewModel.Navigate(key);
            RootGrid.UpdateLayout();
            await Task.Delay(200);
        }

        var textBox = new TextBox { Text = "smoke" };
        var listView = new ListView { ItemsSource = new[] { "a", "b", "c" }, Height = 120 };
        var probe = new StackPanel
        {
            Opacity = 0,
            IsHitTestVisible = false,
            Children =
            {
                textBox,
                new ScrollViewer { Height = 40, Content = new TextBlock { Text = "smoke" } },
                listView
            }
        };
        ToolTipService.SetToolTip(textBox, "smoke");
        RootGrid.Children.Add(probe);
        try
        {
            RootGrid.UpdateLayout();
            textBox.Focus(FocusState.Programmatic);
            textBox.Select(0, textBox.Text.Length);
            await Task.Delay(200);
            Logger.Information("煙霧測試控制項檢查完成：{Count} 頁、TextBox／ScrollViewer／ListView／ToolTip", SmokePageKeys.Length);
        }
        finally
        {
            RootGrid.Children.Remove(probe);
        }
    }
}
