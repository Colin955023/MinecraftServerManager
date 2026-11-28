namespace MinecraftServerManager.Presentation.Services;

/// <summary>使用者通知服務：資訊、成功與警告以 InfoBar 呈現，錯誤以對話方塊呈現</summary>
public interface INotificationService
{
    /// <summary>顯示通知</summary>
    public void ShowNotification(string message, string? title = null, NotificationType type = NotificationType.Info);
}
