namespace MinecraftServerManager.Presentation.Services;

/// <summary>UI 執行緒派送、計時器、剪貼簿與應用程式生命週期控制服務</summary>
public interface IUiDispatcher
{
    public void CopyToClipboard(string text);

    public void ActivateMainWindow();

    public void ShutdownApplication(int exitCode = 0);

    public void RestartApplication();

    /// <summary>於 UI 執行緒釋放單一實體鎖後執行取代作業（如套用更新並啟動新版）；失敗時取回鎖並重新擲回例外</summary>
    public Task RunWithReleasedSingleInstanceAsync(Func<Task> action);

    /// <summary>以非阻塞方式於 UI 執行緒執行動作；非 UI 環境時不執行</summary>
    public void PostToUi(Action action, bool afterLayout = false);

    /// <summary>在 UI 執行緒執行；已在 UI 執行緒或非 UI 環境時直接執行</summary>
    public void RunOnUi(Action action);

    public IUiTimer CreateUiTimer(TimeSpan interval, Action tick);
}
