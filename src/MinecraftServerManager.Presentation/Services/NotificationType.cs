namespace MinecraftServerManager.Presentation.Services;

/// <summary>通知提示類型：資訊、成功與警告以 InfoBar 顯示，錯誤以對話方塊顯示</summary>
public enum NotificationType
{
    Info,
    Success,
    Warning,
    Error,
}

/// <summary>InfoBar 嚴重性層級（錯誤改以對話框顯示，故不含錯誤層級）</summary>
public enum InfoBarLevel
{
    Informational,
    Success,
    Warning,
}

/// <summary>通知呈現規則</summary>
public static class NotificationPresentation
{
    /// <summary>是否以對話框顯示（僅錯誤）</summary>
    public static bool UsesDialog(NotificationType type) => type == NotificationType.Error;

    /// <summary>InfoBar 嚴重性層級</summary>
    public static InfoBarLevel GetInfoBarLevel(NotificationType type) => type switch
    {
        NotificationType.Success => InfoBarLevel.Success,
        NotificationType.Warning => InfoBarLevel.Warning,
        _ => InfoBarLevel.Informational,
    };

    /// <summary>InfoBar 自動關閉秒數：警告停留較久以便閱讀</summary>
    public static int GetDisplaySeconds(NotificationType type) => type == NotificationType.Warning ? 8 : 3;

    /// <summary>未指定標題時的預設標題</summary>
    public static string GetDefaultTitle(NotificationType type) => type switch
    {
        NotificationType.Success => "完成",
        NotificationType.Warning => "警告",
        NotificationType.Error => "錯誤",
        _ => "提示",
    };
}
