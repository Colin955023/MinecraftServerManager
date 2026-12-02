using Microsoft.UI.Xaml.Controls;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.App.Services;

/// <summary>通知類型對應 WinUI InfoBar 嚴重性轉換</summary>
public static class NotificationSeverityExtensions
{
    /// <summary>轉為 InfoBar 嚴重性</summary>
    public static InfoBarSeverity ToSeverity(this NotificationType type) => NotificationPresentation.GetInfoBarLevel(type) switch
    {
        InfoBarLevel.Success => InfoBarSeverity.Success,
        InfoBarLevel.Warning => InfoBarSeverity.Warning,
        _ => InfoBarSeverity.Informational,
    };
}
