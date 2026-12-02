namespace MinecraftServerManager.Presentation.Services;

/// <summary>單次 UI 防彈跳計時器：重設並延遲執行回呼，觸發時自動停表</summary>
public sealed class UiDebouncer : IDisposable
{
    private readonly IUiTimer _timer;

    public UiDebouncer(IUiDispatcher dispatcher, TimeSpan interval, Action callback)
    {
        ArgumentNullException.ThrowIfNull(dispatcher);
        ArgumentNullException.ThrowIfNull(callback);
        _timer = dispatcher.CreateUiTimer(interval, () =>
        {
            _timer!.StopTimer();
            callback();
        });
    }

    /// <summary>重設等待時間，延遲後執行一次</summary>
    public void Schedule()
    {
        _timer.StopTimer();
        _timer.StartTimer();
    }

    /// <summary>停止尚未觸發的排程</summary>
    public void Stop() => _timer.StopTimer();

    public void Dispose() => _timer.Dispose();
}
