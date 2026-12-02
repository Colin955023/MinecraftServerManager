using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using MinecraftServerManager.App.Controls;
using MinecraftServerManager.App.Services;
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
            AssertWinRtProjections(probe, listView);
            Logger.Information("煙霧測試控制項檢查完成：{Count} 頁、TextBox／ScrollViewer／ListView／ToolTip、WinRT 型別投影", SmokePageKeys.Length);
        }
        finally
        {
            RootGrid.Children.Remove(probe);
        }
    }

    /// <summary>NativeAOT 下原生建立的物件可能只投影為基底型別，向下轉型會靜默失敗；逐項確認常用轉型仍成立</summary>
    private void AssertWinRtProjections(Panel probe, ListView listView)
    {
        List<string> failures = [];
        if (listView.FindDescendant<ScrollViewer>() is null)
        {
            failures.Add("視覺樹 FindDescendant<ScrollViewer>");
        }

        if (ThemeBrush.ResolveBrush("DangerTextBrush", RootGrid.ActualTheme) is not SolidColorBrush)
        {
            failures.Add("主題字典 SolidColorBrush");
        }

        if (Application.Current.Resources["TableCellBorderStyle"] is not Style)
        {
            failures.Add("資源字典 Style");
        }

        if (WindowLayoutHelper.GetOverlappedPresenter(AppWindow) is null)
        {
            failures.Add("OverlappedPresenter");
        }

        if (NavView.SelectedItem is not NavigationViewItem)
        {
            failures.Add("NavigationViewItem");
        }

        int children = 0;
        foreach (UIElement _ in probe.Children)
        {
            children++;
        }

        if (children != probe.Children.Count)
        {
            failures.Add("UIElementCollection 列舉");
        }

        if (failures.Count > 0)
        {
            throw new InvalidOperationException("WinRT 型別投影檢查失敗：" + string.Join("、", failures));
        }
    }
}
