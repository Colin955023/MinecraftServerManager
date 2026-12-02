using System.Runtime.InteropServices;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Infrastructure.Settings;
using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.App.Services;

/// <summary>系統提示音效（Win32 MessageBeep）；偏好設定關閉音效時不播放</summary>
public sealed partial class AudioFeedback
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(AudioFeedback));
    private const uint MB_ICONHAND = 0x00000010;
    private const uint MB_ICONEXCLAMATION = 0x00000030;
    private const uint MB_ICONASTERISK = 0x00000040;

    private readonly ISettingsManager _settings;

    public AudioFeedback(ISettingsManager settings)
    {
        ArgumentNullException.ThrowIfNull(settings);
        _settings = settings;
    }

    [LibraryImport("user32.dll")]
    [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool MessageBeep(uint uType);

    /// <summary>依訊息層級播放對應之系統音效</summary>
    public void Play(UiMessageLevel level)
    {
        switch (level)
        {
            case UiMessageLevel.Warning:
                PlayWarning();
                break;
            case UiMessageLevel.Error:
                PlayError();
                break;
            case UiMessageLevel.Question:
            case UiMessageLevel.Information:
            default:
                PlayInfo();
                break;
        }
    }

    /// <summary>播放警告音效</summary>
    public void PlayWarning() => PlayCore(MB_ICONEXCLAMATION, "播放警告提示音效失敗");

    /// <summary>播放錯誤音效</summary>
    public void PlayError() => PlayCore(MB_ICONHAND, "播放錯誤提示音效失敗");

    /// <summary>播放提示資訊與確認詢問音效（兩者共用系統「星號」音效）</summary>
    public void PlayInfo() => PlayCore(MB_ICONASTERISK, "播放資訊提示音效失敗");

    private void PlayCore(uint uType, string errorMessage)
    {
        if (!_settings.IsSoundEffectsEnabled())
        {
            return;
        }

        try
        {
            MessageBeep(uType);
        }
        catch (Exception ex)
        {
            Logger.Warning(ex, errorMessage);
        }
    }
}
