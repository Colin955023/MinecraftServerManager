using Microsoft.UI.Xaml;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Presentation.Formatting;

namespace MinecraftServerManager.App.Controls;

/// <summary>{x:Bind} 專用之高效能靜態資料繫結轉換函式</summary>
public static class UiBindHelpers
{
    public const string SuccessTextBrushKey = TablePresentationMath.SuccessTextBrushKey;
    public const string DangerTextBrushKey = TablePresentationMath.DangerTextBrushKey;
    public const string WarningTextBrushKey = TablePresentationMath.WarningTextBrushKey;
    public const string AccentTextBrushKey = TablePresentationMath.AccentTextBrushKey;
    public const string MutedTextBrushKey = TablePresentationMath.MutedTextBrushKey;

    /// <summary>布林反相</summary>
    public static bool Not(bool value) => !value;

    /// <summary>true 轉 Collapsed，false 轉 Visible</summary>
    public static Visibility InverseBoolToVis(bool value) =>
        value ? Visibility.Collapsed : Visibility.Visible;

    /// <summary>空白或 null 轉 Collapsed，否則 Visible</summary>
    public static Visibility NullOrWhitespaceToVis(string? value) =>
        string.IsNullOrWhiteSpace(value) ? Visibility.Collapsed : Visibility.Visible;

    /// <summary>非空白字串為 true（InfoBar.IsOpen 用）</summary>
    public static bool HasText(string? value) => !string.IsNullOrWhiteSpace(value);

    /// <summary>項目數為 0 且非忙碌時為 true（表格空狀態用）</summary>
    public static bool IsIdleEmpty(int count, bool isBusy) => count == 0 && !isBusy;

    /// <summary>項目數為 0 時為 true（無忙碌狀態之表格空狀態用）</summary>
    public static bool IsEmpty(int count) => count == 0;

    /// <summary>已載入且項目數為 0 時為 true（非同步載入表格空狀態用）</summary>
    public static bool IsLoadedEmpty(int count, bool isLoaded) => count == 0 && isLoaded;

    /// <summary>錯誤轉 Error，否則 Success</summary>
    public static Microsoft.UI.Xaml.Controls.InfoBarSeverity ErrorSeverity(bool isError) =>
        isError ? Microsoft.UI.Xaml.Controls.InfoBarSeverity.Error : Microsoft.UI.Xaml.Controls.InfoBarSeverity.Success;

    /// <summary>錯誤狀態前景資源鍵</summary>
    public static string ErrorBrushKey(bool hasError) =>
        hasError ? DangerTextBrushKey : MutedTextBrushKey;

    /// <summary>相容狀態字型粗細</summary>
    public static Windows.UI.Text.FontWeight FormatStatusWeight(bool isRecommended) =>
        isRecommended ? Microsoft.UI.Text.FontWeights.SemiBold : Microsoft.UI.Text.FontWeights.Normal;

    /// <summary>相容狀態前景資源鍵</summary>
    public static string FormatStatusBrushKey(bool isRecommended) =>
        isRecommended ? SuccessTextBrushKey : MutedTextBrushKey;

    /// <summary>組合表格列操作之無障礙名稱</summary>
    public static string ActionFor(string action, string target) => $"{action} {target}";

    /// <summary>Java winget 更新狀態文字前景資源鍵</summary>
    public static string JavaUpdateBrushKey(JavaWingetUpdateState state) => state switch
    {
        JavaWingetUpdateState.UpdateAvailable => WarningTextBrushKey,
        JavaWingetUpdateState.UpToDate => SuccessTextBrushKey,
        JavaWingetUpdateState.CheckFailed => DangerTextBrushKey,
        _ => MutedTextBrushKey,
    };

    /// <summary>Java winget 更新狀態字型粗細</summary>
    public static Windows.UI.Text.FontWeight JavaUpdateWeight(JavaWingetUpdateState state) =>
        state == JavaWingetUpdateState.UpdateAvailable
            ? Microsoft.UI.Text.FontWeights.SemiBold
            : Microsoft.UI.Text.FontWeights.Normal;

    /// <summary>Java winget 更新狀態圓點筆刷資源鍵（無明確狀態時回傳 null）</summary>
    public static string? JavaUpdateDotBrushKey(JavaWingetUpdateState state) => state switch
    {
        JavaWingetUpdateState.UpdateAvailable => WarningTextBrushKey,
        JavaWingetUpdateState.UpToDate => SuccessTextBrushKey,
        JavaWingetUpdateState.CheckFailed => DangerTextBrushKey,
        _ => null,
    };

    /// <summary>伺服器狀態圓點筆刷資源鍵</summary>
    public static string ServerStatusDotBrushKey(bool isRunning, bool hasMissingFiles) =>
        hasMissingFiles ? DangerTextBrushKey : isRunning ? SuccessTextBrushKey : MutedTextBrushKey;
}
