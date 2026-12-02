using System.Collections.ObjectModel;
using System.ComponentModel;
using Microsoft.UI.Dispatching;
using MinecraftServerManager.Presentation.Sorting;

namespace MinecraftServerManager.App.Controls;

/// <summary>WinUI 表頭自動欄寬擴充與表頭排序目標</summary>
public static class TableHeaderExtensions
{
    /// <summary>表頭按兩下自動欄寬共用入口：依欄位顯示文字對齊最寬項目；集合為空時不調整</summary>
    public static void AutoFit<T>(this SortableTableHeader header, IReadOnlyCollection<T> items, SortKeyMap<T> keys)
    {
        ArgumentNullException.ThrowIfNull(header);
        ArgumentNullException.ThrowIfNull(items);
        ArgumentNullException.ThrowIfNull(keys);
        if (items.Count > 0)
        {
            header.FitToContent(keys.GetDisplayTexts(items, header.SortPropertyName));
        }
    }
}

/// <summary>表頭排序與自動欄寬的目標</summary>
public interface ITableSortTarget
{
    /// <summary>依欄位與方向排序</summary>
    public void Sort(string column, ListSortDirection direction);

    /// <summary>依內容調整表頭欄寬</summary>
    public void AutoFit(SortableTableHeader header);

    /// <summary>重新監看集合並套用目前排序（頁面自快取還原時使用）；尚未排序時不動作</summary>
    public void Attach();

    /// <summary>解除對集合異動事件的訂閱（頁面卸載時使用）</summary>
    public void Detach();
}

/// <summary>以集合與排序鍵實作的 WinUI 表頭排序目標，委派純排序控制至 <see cref="CollectionSortController{T}"/></summary>
public sealed partial class TableSortTarget<T>(Func<ObservableCollection<T>> items, SortKeyMap<T> keys, Func<Action, bool>? enqueueLow = null) : ITableSortTarget
{
    private readonly CollectionSortController<T> _controller = new(items, keys, enqueueLow ?? EnqueueLowOnUiThread);

    public void Sort(string column, ListSortDirection direction) => _controller.Sort(column, direction);

    public void Attach() => _controller.Attach();

    public void Detach() => _controller.Detach();

    public void AutoFit(SortableTableHeader header) => header.AutoFit(items(), keys);

    private static bool EnqueueLowOnUiThread(Action action) =>
        DispatcherQueue.GetForCurrentThread()?.TryEnqueue(DispatcherQueuePriority.Low, () => action()) == true;
}
