using MinecraftServerManager.Core.Ports;

namespace MinecraftServerManager.Presentation.Formatting;

/// <summary>表格呈現與主題資源鍵之純邏輯輔助（無 WinUI 相依）</summary>
public static class TablePresentationMath
{
    public const double DefaultMinColumnWidth = 48.0;
    public const double DefaultMaxColumnWidth = 1200.0;

    /// <summary>成功狀態文字主題資源鍵</summary>
    public const string SuccessTextBrushKey = "SuccessTextBrush";

    /// <summary>錯誤狀態文字主題資源鍵</summary>
    public const string DangerTextBrushKey = "DangerTextBrush";

    /// <summary>警告狀態文字主題資源鍵</summary>
    public const string WarningTextBrushKey = "WarningTextBrush";

    /// <summary>強調色文字主題資源鍵（由 AccentColorService 寫入主題字典）</summary>
    public const string AccentTextBrushKey = "AccentTextBrush";

    /// <summary>次要文字主題資源鍵</summary>
    public const string MutedTextBrushKey = "MutedTextBrush";

    /// <summary>是否應顯示狀態圓點</summary>
    public static bool ShouldShowDot(string? dotBrushKey) => !string.IsNullOrWhiteSpace(dotBrushKey);

    /// <summary>取得實際顯示的 ToolTip；空白時回傳 null 以免顯示空白提示</summary>
    public static string? PickToolTip(string? toolTipText, string? text) =>
        string.IsNullOrWhiteSpace(toolTipText) ? (string.IsNullOrWhiteSpace(text) ? null : text) : toolTipText;

    /// <summary>儲存格右框線寬度：僅欄間分隔顯示 1，其他邊固定為 0</summary>
    public static double RightBorderWidth(bool showRightBorder) => showRightBorder ? 1 : 0;

    /// <summary>錯誤狀態前景資源鍵</summary>
    public static string ErrorBrushKey(bool hasError) =>
        hasError ? DangerTextBrushKey : MutedTextBrushKey;

    /// <summary>警告狀態前景資源鍵</summary>
    public static string WarningBrushKey(bool hasWarning) =>
        hasWarning ? WarningTextBrushKey : MutedTextBrushKey;

    /// <summary>相容狀態前景資源鍵</summary>
    public static string FormatStatusBrushKey(bool isRecommended) =>
        isRecommended ? SuccessTextBrushKey : MutedTextBrushKey;

    /// <summary>Java winget 更新狀態文字前景資源鍵</summary>
    public static string JavaUpdateBrushKey(JavaWingetUpdateState state) => state switch
    {
        JavaWingetUpdateState.UpdateAvailable => WarningTextBrushKey,
        JavaWingetUpdateState.UpToDate => SuccessTextBrushKey,
        JavaWingetUpdateState.CheckFailed => DangerTextBrushKey,
        _ => MutedTextBrushKey,
    };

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

    /// <summary>計算對齊該欄最寬項目（包含表頭與所有資料列內容）所需之欄位像素寬度</summary>
    public static double CalculateAutoFitWidth(
        double minOrDefaultWidth,
        IEnumerable<string?> values,
        Func<string, double> measureText,
        string? headerText = null)
    {
        ArgumentNullException.ThrowIfNull(measureText);
        double maxEstimatedWidth = Math.Max(DefaultMinColumnWidth, minOrDefaultWidth);

        if (!string.IsNullOrWhiteSpace(headerText))
        {
            double headerWidth = measureText(headerText) + 40.0;
            if (headerWidth > maxEstimatedWidth)
            {
                maxEstimatedWidth = headerWidth;
            }
        }

        foreach (string? val in values)
        {
            if (string.IsNullOrWhiteSpace(val))
            {
                continue;
            }

            double estimated = measureText(val) + 32.0;
            if (estimated > maxEstimatedWidth)
            {
                maxEstimatedWidth = estimated;
            }
        }

        return Math.Min(maxEstimatedWidth, DefaultMaxColumnWidth);
    }
}
