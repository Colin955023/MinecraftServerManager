using System.Runtime.InteropServices;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.App;

public partial class App
{
    private const int MaxConsecutiveExceptions = 3;
    private const uint MB_OK = 0x00000000;
    private const uint MB_ICONERROR = 0x00000010;
    private const uint MB_ICONWARNING = 0x00000030;

    private static readonly TimeSpan ExceptionThrottleWindow = TimeSpan.FromSeconds(5);

    private static int s_unhandledExceptionCount;
    private static long s_lastUnhandledExceptionTicks;

    [LibraryImport("user32.dll", EntryPoint = "MessageBoxW", StringMarshalling = StringMarshalling.Utf16)]
    [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
    private static partial int MessageBox(IntPtr hWnd, string lpText, string lpCaption, uint uType);

    private static void ShowNativeMessageBox(string text, string caption, uint type)
    {
        if (!IsSmokeTest)
        {
            MessageBox(IntPtr.Zero, text, caption, type);
        }
    }

    private static void ShowNativeErrorMessageBox(
        string prefix,
        Exception ex,
        string caption = "Minecraft Server Manager 啟動錯誤",
        uint type = MB_OK | MB_ICONERROR,
        string? extraNote = null)
    {
        string logsDir = RuntimePaths.GetLogDir();
        string note = string.IsNullOrWhiteSpace(extraNote) ? string.Empty : $"\n{extraNote}";
        ShowNativeMessageBox(
            $"{prefix}：\n\n{ex.Message}{note}\n\n詳細記錄請見：\n{logsDir}",
            caption,
            type);
    }

    private void OnAppUnhandledException(object sender, Microsoft.UI.Xaml.UnhandledExceptionEventArgs e)
    {
        Logger.Error(e.Exception, "WinUI 攔截到未處理例外");

        if (IsSmokeTest)
        {
            // 煙霧測試以結束碼回報失敗，不吞掉例外
            Environment.Exit(1);
            return;
        }

        bool shouldTerminate = RecordAndCheckThrottling();

        if (shouldTerminate)
        {
            ShowNativeErrorMessageBox(
                "應用程式發生頻繁且嚴重的未處理例外",
                e.Exception,
                "Minecraft Server Manager 致命錯誤",
                MB_OK | MB_ICONERROR,
                "為避免資料損毀，應用程式即將結束。");

            Environment.Exit(1);
            return;
        }

        ShowNativeErrorMessageBox(
            "應用程式發生未預期的例外",
            e.Exception,
            "Minecraft Server Manager 錯誤",
            MB_OK | MB_ICONWARNING);

        e.Handled = true;
    }

    private static void OnUnobservedTaskException(object? sender, UnobservedTaskExceptionEventArgs e)
    {
        Logger.Error(e.Exception, "TaskScheduler 攔截到未觀察任務例外");
        e.SetObserved();
    }

    private static void OnCurrentDomainUnhandledException(object sender, UnhandledExceptionEventArgs e)
    {
        if (e.ExceptionObject is Exception ex)
        {
            Logger.Error(ex, "AppDomain 攔截到致命未處理例外");
            ShowNativeErrorMessageBox(
                "應用程式發生致命錯誤",
                ex,
                "Minecraft Server Manager 致命錯誤");
        }
    }

    private static bool RecordAndCheckThrottling()
    {
        long nowTicks = DateTime.UtcNow.Ticks;
        long lastTicks = Interlocked.Exchange(ref s_lastUnhandledExceptionTicks, nowTicks);
        if (nowTicks - lastTicks <= ExceptionThrottleWindow.Ticks)
        {
            int count = Interlocked.Increment(ref s_unhandledExceptionCount);
            return count >= MaxConsecutiveExceptions;
        }

        Interlocked.Exchange(ref s_unhandledExceptionCount, 1);
        return false;
    }
}
