namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>頁面 ViewModel 基礎類別：保證 <see cref="OnDispose"/> 僅執行一次</summary>
public abstract class PageViewModel(string title, string pageKey) : ViewModelBase, IDisposable
{
    public string Title { get; } = title;

    /// <summary>對應主導覽項目之頁面識別鍵</summary>
    public string PageKey { get; } = pageKey;

    /// <summary>是否已釋放</summary>
    protected bool IsDisposed { get; private set; }

    public void Dispose()
    {
        if (IsDisposed)
        {
            return;
        }

        IsDisposed = true;
        OnDispose();
        GC.SuppressFinalize(this);
    }

    /// <summary>釋放頁面資源與事件訂閱</summary>
    protected abstract void OnDispose();
}
